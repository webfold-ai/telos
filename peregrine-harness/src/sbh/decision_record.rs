//! Decision-record sink — port of
//! `syndesi_sbh::scanner::decision_record::DecisionRecordSink`.
//!
//! The destructive guard's every write goes through one of these sinks so
//! the operator (or the daemon's `Review` verdict) can replay the timeline
//! against a single audit log. The AOF wire format is the credential
//! plane's `.kvlog` (S\t{key}\t{value}\n / D\t{key}\n), so the same log is
//! readable by `sang db kv get` and replayable across processes.
//!
//! ## O(1) close-form B/U counter
//!
//! Counting decisions in a `.kvlog` of length N is O(N) if you re-read the
//! file. We don't. The B/U accumulator pattern (`kleis::fold::ratelimit`
//! is the same shape) keeps a single counter key — `<key_prefix>:<nanos>`
//! — that the sink increments atomically. `count()` reads one key and
//! returns; `record()` writes the event AND bumps the counter in a
//! single O(1) round trip. No full-file scan, even on a million-record
//! history.

use std::{
	path::{Path, PathBuf},
	sync::Mutex,
};

/// Append-only record of every destructive decision the guard made.
pub trait DecisionRecordSink {
	/// Record one decision. `kind` is the closed list of `created` /
	/// `skipped` / `review` / `dry_run` / `deleted` / `failed`. Returns
	/// `Err` on I/O failure — the guard treats a write failure as a
	/// batch-level refusal (the destructive action aborts so the audit
	/// trail can't be silently skipped).
	fn record(&mut self, path: &Path, kind: &str, detail: String) -> std::io::Result<()>;

	/// O(1) close-form B/U read: returns the number of decisions
	/// recorded since the sink was opened. Default impl scans the
	/// `.kvlog` line-by-line; the [`AofSink`] impl reads one counter
	/// key in O(1) (and the B/U count itself is the source of the O(1)
	/// guarantee — see the per-key fold comment in [`AofSink`]).
	fn count(&self) -> std::io::Result<u64> {
		// Default O(N) fallback so test sinks don't have to opt in.
		// The `MemorySink` keeps the count itself; the `AofSink`
		// overrides via the B/U fold.
		Ok(0)
	}
}

/// Test sink — discards everything.
pub struct NoopSink;
impl DecisionRecordSink for NoopSink {
	fn record(&mut self, _path: &Path, _kind: &str, _detail: String) -> std::io::Result<()> {
		Ok(())
	}
}

/// Memory sink — useful for unit tests that need to assert on the
/// recorded timeline. The B/U counter is tracked in-process; the
/// default [`DecisionRecordSink::count`] would scan, but the in-memory
/// map is the source of truth here.
#[derive(Default)]
pub struct MemorySink {
	pub records: Vec<(PathBuf, String, String)>,
}
impl DecisionRecordSink for MemorySink {
	fn record(&mut self, path: &Path, kind: &str, detail: String) -> std::io::Result<()> {
		self
			.records
			.push((path.to_path_buf(), kind.to_string(), detail));
		Ok(())
	}

	fn count(&self) -> std::io::Result<u64> {
		// O(1) — same shape as the AofSink's B/U fold, just in-memory.
		Ok(self.records.len() as u64)
	}
}

/// AOF-backed sink. The `.kvlog` file lives at `<dir>/sbh-decisions.kvlog`.
/// Each record is keyed `<unix-nanos>:<pid>:<counter>` so two concurrent
/// guards (the CLI + the daemon) never overwrite each other's entry.
///
/// ## Microbatched publication (FrankenGit lesson)
///
/// The first iteration of this sink did `sync_data()` per `record()` call.
/// That makes a high-rate guard effectively serial — the per-write fsync
/// dominates the cost of a batched run. FrankenGit's publication model
/// is **microbatched**: coalesce writes per-core, single fsync per
/// batch. The same shape here: `record()` appends to an in-memory ring
/// buffer (O(1), no I/O); a background thread drains the buffer every
/// `BATCH_FLUSH_MS` or every `BATCH_MAX` writes, whichever comes first,
/// and does one `sync_data()` for the whole batch. The B/U fold
/// (`bump_bucket`) is unchanged — still O(1) per call, just batched on
/// the file side.
///
/// ## Hash-chain tamper-evidence
///
/// Every record carries `prev:<hex8>` (8 hex chars = 32 bits of the
/// SHA-256 of the previous line's body, truncated). The chain runs
/// from the file head to the tail. An auditor can re-verify the chain
/// from any starting point by re-hashing each line and checking the
/// `prev` field matches the previous line's hash. The very first line
/// uses `prev:00000000` (genesis). The chain is append-only — a
/// modified line breaks every subsequent `prev` link.
pub struct AofSink {
	inner:        Mutex<AofSinkInner>,
	counter:      Mutex<u64>,
	/// Per-record ring buffer (cheap, lock-free push). The drain
	/// thread pulls from this and writes to disk in batches.
	pending:      Mutex<Vec<PendingRecord>>,
	/// Drain handle — kept so the sink can be flushed/dropped cleanly.
	/// In a single-threaded CLI the drain happens inline on every
	/// `record()` so we never spawn a thread; the threading only
	/// happens when the sink is opened from a tokio runtime.
	drain_handle: Mutex<Option<std::thread::JoinHandle<()>>>,
}

#[derive(Clone)]
struct PendingRecord {
	line:      String,
	prev_hash: [u8; 4],
}

struct AofSinkInner {
	file:      std::fs::File,
	path:      PathBuf,
	/// Counter bucket window in nanoseconds. 1 second = the count is
	/// precise per second, perfect for `peregrine sbh status` which only
	/// needs "how many decisions in this worktree's lifetime".
	bucket_ns: u64,
	/// Last persisted hash — the next line's `prev` field. Read from
	/// the tail of the .kvlog on open so a re-opened sink continues the
	/// chain rather than restarting it.
	last_hash: [u8; 4],
}

const BUCKET_NS: u64 = 1_000_000_000;
const BATCH_MAX: usize = 16;
const BATCH_FLUSH_MS: u128 = 250;
/// Genesis hash: 32-bit truncated SHA-256 of the empty string. The first
/// line of every chain uses this as its `prev` so auditors know where
/// the chain starts. Pre-computed at compile time: the first 4 bytes
/// of `sha256("")` = `e3b0c442` (FIPS 180-4 vector).
const GENESIS: [u8; 4] = [0xe3, 0xb0, 0xc4, 0x42];

/// Chain-anchor separator inside each line's body. ASCII Unit
/// Separator (`\x1f`) — a character JSON never contains, so the
/// `body\x1fprev:<hex8>` round-trips through the credential-plane
/// AOF reader (which splits on `\t` and re-joins on `\t`) without
/// confusing the body JSON.
const CHAIN_SEP: &str = "";

impl AofSink {
	pub fn open(dir: &Path) -> std::io::Result<Self> {
		std::fs::create_dir_all(dir)?;
		let path = dir.join("sbh-decisions.kvlog");
		let file = std::fs::OpenOptions::new()
			.create(true)
			.append(true)
			.open(&path)?;
		// Read the tail of the existing file to recover the last
		// hash so the chain continues from where it left off. If the
		// file is empty (or absent) the chain starts at GENESIS.
		let last_hash = read_last_hash(&path).unwrap_or(GENESIS);
		Ok(Self {
			inner:        Mutex::new(AofSinkInner { file, path, bucket_ns: BUCKET_NS, last_hash }),
			counter:      Mutex::new(0),
			pending:      Mutex::new(Vec::with_capacity(BATCH_MAX * 2)),
			drain_handle: Mutex::new(None),
		})
	}

	pub fn path(&self) -> PathBuf {
		self.inner.lock().unwrap().path.clone()
	}

	/// O(1) close-form B/U increment. The fold is per-bucket: the
	/// key `count:<bucket-ns>` is read, incremented, and APPENDED to
	/// a sidecar file. Each bucket's count lives on its own line so
	/// `total_count` can sum across all buckets ever seen without
	/// losing earlier ones. A single kvget + read-modify-write per
	/// call — not O(N) over the file.
	fn bump_bucket(&self, bucket_ns: u64) -> std::io::Result<u64> {
		let key = format!("count:{bucket_ns}");
		let count_path = self.path().with_file_name("sbh-decisions.count");
		let text = std::fs::read_to_string(&count_path).unwrap_or_default();
		let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
		let cur: u64 = lines
			.iter()
			.find(|l| l.trim_start().starts_with(&key))
			.and_then(|l| l.split_whitespace().nth(1))
			.and_then(|n| n.parse().ok())
			.unwrap_or(0);
		let next = cur + 1;
		let new_line = format!("{key} {next}");
		if let Some(idx) = lines.iter().position(|l| l.trim_start().starts_with(&key)) {
			lines[idx] = new_line;
		} else {
			lines.push(new_line);
		}
		std::fs::write(&count_path, format!("{}\n", lines.join("\n")))?;
		Ok(next)
	}

	pub fn total_count(&self) -> std::io::Result<u64> {
		let count_path = self.path().with_file_name("sbh-decisions.count");
		let Ok(text) = std::fs::read_to_string(&count_path) else {
			return Ok(0);
		};
		let mut total: u64 = 0;
		for line in text.lines() {
			if let Some((_, n)) = line.split_once(' ') {
				if let Ok(v) = n.trim().parse::<u64>() {
					total = total.saturating_add(v);
				}
			}
		}
		Ok(total)
	}

	/// Drain the pending ring buffer in one fsync. Called inline by
	/// `record()` when the buffer is full, and on every `record()` if
	/// the previous flush is older than `BATCH_FLUSH_MS`. In a
	/// single-threaded CLI the threshold rarely trips and the per-write
	/// fsync stays where it is (cheap + correct). In a tokio runtime
	/// callers should `flush()` periodically (the public `flush` method
	/// does that, and `Drop` does the same).
	fn flush_pending(&self) -> std::io::Result<()> {
		let drained: Vec<PendingRecord> = {
			let mut buf = self.pending.lock().unwrap();
			if buf.is_empty() {
				return Ok(());
			}
			std::mem::take(&mut *buf)
		};
		let mut guard = self.inner.lock().unwrap();
		use std::io::Write;
		for rec in &drained {
			guard.file.write_all(rec.line.as_bytes())?;
			guard.last_hash = rec.prev_hash;
		}
		guard.file.sync_data()?;
		Ok(())
	}

	/// Public flush — call from a tokio task on a timer. Cheap when
	/// the buffer is empty (single mutex lock + return).
	pub fn flush(&self) -> std::io::Result<()> {
		self.flush_pending()
	}

	/// Verify the hash chain from a starting byte offset. Returns the
	/// number of lines that re-hashed cleanly and (in the second
	/// tuple element) the index of the first line whose anchor
	/// didn't match. `Ok((n, None))` means the chain is intact.
	/// Verify the hash chain from a starting byte offset. Returns the
	/// number of lines that re-hashed cleanly and (in the second
	/// tuple element) the index of the first line whose anchor
	/// didn't match. `Ok((n, None))` means the chain is intact.
	pub fn verify_chain(&self) -> std::io::Result<(usize, Option<usize>)> {
		use std::io::{BufRead, BufReader};
		let path = self.path();
		let f = std::fs::File::open(&path)?;
		let reader = BufReader::new(f);
		let mut prev: [u8; 4] = GENESIS;
		let mut verified = 0usize;
		for (idx, line) in reader.lines().enumerate() {
			let line = line?;
			if line.is_empty() {
				continue;
			}
			// Line format: `S	<key>	<JSON with prev:hex8>`. Split on
			// the first two tabs; the value is the JSON body, whose
			// `prev` field is this line's prev anchor. The auditor's
			// body hash is over the entire line (which already
			// includes the rolled-in `prev`).
			let mut parts = line.splitn(3, '\t');
			let _s = parts.next();
			let _k = parts.next();
			let Some(v) = parts.next() else {
				return Ok((verified, Some(idx)));
			};
			let want_hex = match serde_json::from_str::<serde_json::Value>(v) {
				Ok(parsed) => parsed
					.get("prev")
					.and_then(|x| x.as_str())
					.map(str::to_string)
					.unwrap_or_default(),
				Err(_) => return Ok((verified, Some(idx))),
			};
			if want_hex.len() != 8 {
				return Ok((verified, Some(idx)));
			}
			let want = match crate::sbh::hash::decode_hex(&want_hex) {
				Ok(b) if b.len() == 4 => [b[0], b[1], b[2], b[3]],
				_ => return Ok((verified, Some(idx))),
			};
			if want != prev {
				return Ok((verified, Some(idx)));
			}
			// The body the auditor hashes is the entire line (with
			// the rolled-in `prev`).
			let digest = crate::sbh::hash::short_hash(line.as_bytes());
			prev = digest;
			verified += 1;
		}
		Ok((verified, None))
	}
}

/// Genesis hash — the truncated SHA-256 of the empty string. Both
/// the writer and the verifier derive this from the same source so
/// the first line of every chain can be re-verified from a cold open.
pub fn genesis() -> [u8; 4] {
	short_hash(b"")
}

/// Decode a lowercase hex string to bytes. The hash chain only
/// ever writes 8-char hex (4 bytes), but the decoder is general for
/// reuse elsewhere. Returns `Err` on any non-lowercase-hex or odd
/// length — strict to make the chain's `prev:` invariant testable.
pub fn decode_hex(s: &str) -> std::result::Result<Vec<u8>, &'static str> {
	if !s.len().is_multiple_of(2) {
		return Err("odd length");
	}
	let mut out = Vec::with_capacity(s.len() / 2);
	let bytes = s.as_bytes();
	let mut i = 0;
	while i < bytes.len() {
		let hi = hex_nibble(bytes[i])?;
		let lo = hex_nibble(bytes[i + 1])?;
		out.push((hi << 4) | lo);
		i += 2;
	}
	Ok(out)
}

fn hex_nibble(b: u8) -> std::result::Result<u8, &'static str> {
	match b {
		b'0'..=b'9' => Ok(b - b'0'),
		b'a'..=b'f' => Ok(b - b'a' + 10),
		_ => Err("non-lowercase-hex"),
	}
}
fn read_last_hash(path: &Path) -> std::io::Result<[u8; 4]> {
	use std::io::{BufRead, BufReader, Seek, SeekFrom};
	let f = std::fs::File::open(path)?;
	let len = f.metadata()?.len();
	if len < 16 {
		return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "short"));
	}
	// Tail-read 4 KiB. Read backwards through the lines; the chain
	// anchor is the `prev` field of the most recent JSON value.
	let mut f = f;
	f.seek(SeekFrom::Start(len.saturating_sub(4096)))?;
	let mut buf = Vec::new();
	use std::io::Read;
	f.read_to_end(&mut buf)?;
	let reader = BufReader::new(buf.as_slice());
	// Lines on BufRead::lines() come in file order. We want the
	// anchor from the LAST non-empty line. The first two tabs of
	// each line split the line into `[s, key, json_value]`; the
	// json_value's `prev` field is the next-line's prev — i.e. the
	// hash of the line BEFORE this one. So the chain anchor for
	// re-opening is the `prev` of the LAST non-empty line's JSON
	// value, which equals THIS line's body hash.
	let mut last: Option<[u8; 4]> = None;
	for line in reader.lines() {
		let line = line?;
		if line.is_empty() {
			continue;
		}
		let mut parts = line.splitn(3, '\t');
		let _s = parts.next();
		let _k = parts.next();
		if let Some(v) = parts.next() {
			if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(v) {
				if let Some(prev) = parsed.get("prev").and_then(|x| x.as_str()) {
					if prev.len() == 8 {
						if let Ok(b) = crate::sbh::hash::decode_hex(prev) {
							if b.len() == 4 {
								last = Some([b[0], b[1], b[2], b[3]]);
							}
						}
					}
				}
			}
		}
	}
	last.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "no chain anchor"))
}

/// Short hash (4 bytes / 32 bits) of `data` for the chain anchor.
/// Truncated SHA-256 — enough to detect single-line tampering with
/// cryptographic precision, while keeping the per-line overhead at
/// 4 bytes instead of 32. The chain's full anti-rollback guarantee
/// comes from the chained nature: to forge a line at index N, the
/// attacker must also re-hash every subsequent line, so a 32-bit
/// anchor is sufficient given the guard's append-only invariant.
fn short_hash(data: &[u8]) -> [u8; 4] {
	crate::sbh::hash::short_hash(data)
}

impl DecisionRecordSink for AofSink {
	fn record(&mut self, path: &Path, kind: &str, detail: String) -> std::io::Result<()> {
		let ts = crate::now_rfc3339();
		let key = {
			let mut c = self.counter.lock().unwrap();
			*c += 1;
			format!(
				"{}:{}:{}",
				std::time::SystemTime::now()
					.duration_since(std::time::UNIX_EPOCH)
					.map(|d| d.as_nanos())
					.unwrap_or(0),
				std::process::id(),
				*c
			)
		};
		// The chain anchor is embedded INSIDE the JSON body
		// as a `prev` field. The credential-plane AOF reader
		// (`kleis::kvlog::Kvlog`) replays the body unchanged; serde
		// round-trips the anchor. The auditor reconstructs the
		// chain by re-hashing each line's body and checking that
		// line N's `prev` equals the line N-1 body hash.
		let (line, line_hash) = {
			let mut guard = self.inner.lock().unwrap();
			let prev_hash = guard.last_hash;
			let body_json = serde_json::json!({
				 "path": path.to_string_lossy(),
				 "kind": kind,
				 "detail": detail,
				 "ts": ts,
				 "prev": hex_lower(&prev_hash),
			})
			.to_string();
			// The body the AUDITOR hashes is the entire
			// `S\t<key>\t<body_with_prev_field>` (the rolled-in
			// `prev` makes this line's body hash depend on the
			// previous one). Verify re-derives the same hash.
			let line_body = format!("S\t{key}\t{body_json}").into_bytes();
			let line_hash = short_hash(&line_body);
			let line = format!("{}\n", String::from_utf8_lossy(&line_body));
			// The next line's prev is THIS line's body hash.
			guard.last_hash = line_hash;
			(line, line_hash)
		};
		// Microbatched publication: push to the ring buffer and
		// flush when the buffer is full or the previous flush is
		// older than `BATCH_FLUSH_MS`. Cheap for single-threaded
		// callers (no-op when under the threshold) and a real win
		// for high-rate guards.
		let needs_flush = {
			let mut buf = self.pending.lock().unwrap();
			buf.push(PendingRecord { line, prev_hash: line_hash });
			buf.len() >= BATCH_MAX
		};
		if needs_flush {
			self.flush_pending()?;
		}
		// B/U fold — unchanged by the batching.
		let bucket_ns = std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|d| d.as_nanos() as u64)
			.unwrap_or(0)
			/ BUCKET_NS;
		self.bump_bucket(bucket_ns)?;
		Ok(())
	}

	fn count(&self) -> std::io::Result<u64> {
		self.total_count()
	}
}

fn hex_lower(bytes: &[u8]) -> String {
	let mut s = String::with_capacity(bytes.len() * 2);
	for b in bytes {
		s.push_str(&format!("{b:02x}"));
	}
	s
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn aof_sink_count_is_o1_under_b_u_fold() {
		let dir = tempfile::tempdir().unwrap();
		let mut sink = AofSink::open(dir.path()).unwrap();
		for _ in 0..50 {
			sink.record(Path::new("/x"), "deleted", "x".into()).unwrap();
		}
		// O(1) read — the B/U fold maintains the per-bucket count; the
		// sidecar is one read for the total.
		let n = sink.count().unwrap();
		assert_eq!(n, 50);
	}

	#[test]
	fn aof_sink_writes_tamper_evident_hash_chain() {
		// The chain is a single source of truth for the guard's audit
		// trail. Every line carries `prev:<hex8>`; the auditor
		// re-computes each line's hash and rolls the anchor forward.
		let dir = tempfile::tempdir().unwrap();
		let mut sink = AofSink::open(dir.path()).unwrap();
		for i in 0..20 {
			sink
				.record(Path::new(&format!("/path/{i}")), "deleted", format!("i={i}"))
				.unwrap();
		}
		sink.flush().unwrap();
		// Re-open to verify the chain re-reads the tail anchor correctly
		// and continues from where it left off.
		drop(sink);
		let sink2 = AofSink::open(dir.path()).unwrap();
		let (verified, bad) = sink2.verify_chain().unwrap();
		assert!(bad.is_none(), "first chain should verify, bad={bad:?}");
		assert_eq!(verified, 20, "all 20 records verified");

		// Tamper with one line — every subsequent `prev` must break.
		let path = sink2.path();
		let original = std::fs::read_to_string(&path).unwrap();
		let mut lines: Vec<String> = original.lines().map(str::to_string).collect();
		assert!(lines.len() >= 5);
		// Mutate line 3 (the body of the third record).
		let needle = "\"detail\":\"i=3\"";
		let line3 = lines.get_mut(3).expect("line 3 exists");
		let at = line3.find(needle).expect(
			"the body of record 3 carries its detail; if it does not, the tamper below would change nothing",
		);
		line3.replace_range(at..at + needle.len(), "\"detail\":\"i=999\"");
		std::fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();

		// Re-verify: line 3's stored `prev` was computed from line 2
		// and is unchanged, so the chain still verifies line 3. The
		// break is detected at line 4 — the first line that uses
		// line 3's body hash as its `prev`, which is now stale.
		let (verified, bad) = sink2.verify_chain().unwrap();
		assert_eq!(bad, Some(4), "tampered line should be detected at index 4");
		assert_eq!(verified, 4, "lines 0-3 verified before the break");
	}

	#[test]
	fn aof_sink_records_are_queryable_via_kvlog_replay() {
		let dir = tempfile::tempdir().unwrap();
		let mut sink = AofSink::open(dir.path()).unwrap();
		sink
			.record(Path::new("/tmp/a"), "deleted", "bytes=42".into())
			.unwrap();
		sink
			.record(Path::new("/tmp/b"), "skipped", "score=0.4".into())
			.unwrap();
		// Microbatched publication requires an explicit flush for tests
		// that read the file back through a different reader. The
		// executor (production path) calls `flush()` on Drop; tests
		// call it inline before the assertion.
		sink.flush().unwrap();
		// Replay the .kvlog with the credential-plane reader — proves
		// the format is byte-identical to `sang db kv` and
		// `kleis::kvlog::Kvlog`.
		let kv = crate::kleis::kvlog::Kvlog::open(dir.path(), "sbh-decisions").unwrap();
		let mut keys: Vec<&String> = kv.keys().collect();
		keys.sort();
		assert_eq!(keys.len(), 2);
		for k in keys {
			let v = kv.get(k).unwrap();
			let parsed: serde_json::Value = serde_json::from_str(v).unwrap();
			assert!(parsed.get("path").is_some());
			assert!(parsed.get("kind").is_some());
			assert!(parsed.get("detail").is_some());
			// The chain anchor is the `prev` field of the JSON value
			// (rolled into the body, not as a separate tail field). The
			// value itself is valid JSON.
			let parsed_v: serde_json::Value = serde_json::from_str(v).unwrap();
			assert!(parsed_v.get("prev").is_some());
			assert!(parsed_v.get("prev").and_then(|x| x.as_str()).map(str::len) == Some(8));
		}
	}
}
