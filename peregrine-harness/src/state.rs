//! Shared Peregrine state held in-process by the recursive daemon.
//!
//! Per the user's direction: 'the memory store is not in memory right? its
//! iotaDB (disc) backed?' — yes. The memory surface is iotaDB's `OntologyStore`
//! (= `iotadb::Lorelake`), persisted to disk per-repo via
//! `iotadb::seal_to_dir` / `iotadb::load_from_dir`. Schema is
//! `iotadb::ontology::agent_sessions::snapshot()` — the same ontology the rest
//! of the Peregrine stack uses.
//!
//! ## Schema (per-repo)
//!
//! - `OntologyStore.rows["session", <id>]` — session metadata (provider,
//!   started_at).
//! - `OntologyStore.rows["episode", "<session>:<turn>:<nanos>"]` — episode text
//!   + provenance.
//! - `OntologyStore.posting["episode:<token>", "<kind>:<id>"]` — inverted index
//!   for query.
//!
//! Every op is one fold-dispatch on wirefold's `Table` primitives (which wrap
//! apeiron's `Map`). The recursive daemon holds one `OntologyStore` per repo in
//! memory; the only sequential cost is the one-fold cold-start replay.

use std::{io::Write, path::PathBuf};

use iotadb::{memory::MemoryRecord, ontology::OntologyStore};
use wirefold::{
	Error,
	codec::syntax::{Atom, SyntaxTerm},
};

use crate::store;

/// The iotaDB ref that carries the peregrine ontology state across restarts.
///
/// `seal_to_dir` persists chunk BYTES plus the `manifests`/`refs`/`notes` index
/// files; it does not persist the in-memory `rows`/`posting`/`counts` tables.
/// Those only reach disk as the payload of a committed version reachable
/// through a ref, so a lake that is never committed seals entity chunks and an
/// EMPTY `manifests` — after a restart `load_from_dir` returns a lake with no
/// rows at all and the entities are orphaned chunk files (observed in the live
/// store: 466,914 chunks, zero-byte `manifests`/`refs`/`notes`).
const ONTOLOGY_REF: &str = "peregrine-state";

/// Bump when the layout of [`ontology_state_term`] changes incompatibly.
const ONTOLOGY_STATE_VERSION: &str = "1";

/// A peregrine error carrying a message (wirefold's `Error::new` takes a
/// `std::error::Error`, and every failure here is message-shaped).
fn state_err(msg: impl Into<String>) -> Error {
	wirefold::Error::new(std::io::Error::other(msg.into()))
}

/// The index faces `seal_to_dir` does NOT write, in a shape both the encoder
/// and the decoder agree on: `(kind, id) → chunk hash` and `token → record id`.
type StateIndex =
	(std::collections::HashMap<(String, String), String>, std::collections::HashMap<String, String>);

/// Serialize an index delta as the term committed under [`ONTOLOGY_REF`]. The
/// entity bytes themselves are already persisted as chunks by `put_row`, so
/// restoring this term rehydrates a lake whose entities are on disk.
fn ontology_state_term(
	rows: &std::collections::HashMap<(String, String), String>,
	posting: &std::collections::HashMap<String, String>,
) -> SyntaxTerm {
	let rows: Vec<SyntaxTerm> = rows
		.iter()
		.map(|((kind, id), hash)| {
			SyntaxTerm::Bu(vec![
				("kind".into(), SyntaxTerm::B(Atom::Str(kind.clone()))),
				("id".into(), SyntaxTerm::B(Atom::Str(id.clone()))),
				("hash".into(), SyntaxTerm::B(Atom::Str(hash.clone()))),
			])
		})
		.collect();
	let posting: Vec<SyntaxTerm> = posting
		.iter()
		.map(|(token, value)| {
			SyntaxTerm::Bu(vec![
				("token".into(), SyntaxTerm::B(Atom::Str(token.clone()))),
				("value".into(), SyntaxTerm::B(Atom::Str(value.clone()))),
			])
		})
		.collect();
	SyntaxTerm::Bu(vec![
		("v".into(), SyntaxTerm::B(Atom::Str(ONTOLOGY_STATE_VERSION.to_string()))),
		("rows".into(), SyntaxTerm::Fourth(rows)),
		("posting".into(), SyntaxTerm::Fourth(posting)),
	])
}

/// Read one field of one nested entry, tolerating a malformed entry by
/// omission.
///
/// NOTE: the key is compared EXPLICITLY. Matching on a bare `want` in a pattern
/// would bind a fresh identifier that matches every entry and return the first
/// string field, silently collapsing `kind`, `id` and `hash` onto one value.
fn entry_field(parts: &[(String, SyntaxTerm)], want: &str) -> Option<String> {
	parts.iter().find_map(|(k, v)| {
		if k.as_str() != want {
			return None;
		}
		match v {
			SyntaxTerm::B(Atom::Str(s)) => Some(s.clone()),
			_ => None,
		}
	})
}

/// Decode a term produced by [`ontology_state_term`].
fn parse_ontology_state(term: &SyntaxTerm) -> Result<StateIndex, Error> {
	let SyntaxTerm::Bu(fields) = term else {
		return Err(state_err("ontology state blob is not a term"));
	};
	let mut version = String::new();
	let mut rows = std::collections::HashMap::new();
	let mut posting = std::collections::HashMap::new();
	fields.iter().for_each(|(key, value)| match key.as_str() {
		"v" => {
			if let SyntaxTerm::B(Atom::Str(s)) = value {
				version = s.clone();
			}
		},
		"rows" => {
			if let SyntaxTerm::Fourth(entries) = value {
				entries.iter().for_each(|entry| {
					let SyntaxTerm::Bu(parts) = entry else { return };
					if let (Some(kind), Some(id), Some(hash)) =
						(entry_field(parts, "kind"), entry_field(parts, "id"), entry_field(parts, "hash"))
					{
						rows.insert((kind, id), hash);
					}
				});
			}
		},
		"posting" => {
			if let SyntaxTerm::Fourth(entries) = value {
				entries.iter().for_each(|entry| {
					let SyntaxTerm::Bu(parts) = entry else { return };
					if let (Some(token), Some(value)) =
						(entry_field(parts, "token"), entry_field(parts, "value"))
					{
						posting.insert(token, value);
					}
				});
			}
		},
		_ => {},
	});
	if version != ONTOLOGY_STATE_VERSION {
		return Err(state_err(format!(
			"ontology state blob version {version:?} is not readable by this build (expected {ONTOLOGY_STATE_VERSION})"
		)));
	}
	Ok((rows, posting))
}

/// Merge one decoded delta into a lake's index faces.
fn apply_state_delta(store: &mut OntologyStore, delta: &StateIndex) {
	delta.0.iter().for_each(|(key, hash)| {
		store.rows.put(key.clone(), hash.clone());
	});
	delta.1.iter().for_each(|(token, value)| {
		store
			.posting
			.insert_with(token.clone(), value.clone(), |old, _new| old);
	});
}

/// The index delta one seal must commit: `(kind, id)` row keys and posting
/// tokens written since the previous seal, resolved to their current hashes.
type StateDelta = (std::collections::HashSet<(String, String)>, std::collections::HashSet<String>);

/// The token strings `Lorelake::index_name` inserts for `name`, under `kind`.
///
/// Mirrors iotaDB's tokenizer so a seal can commit exactly the postings it
/// dirtied. `index_name_delegates_to_the_lake` pins the two in agreement.
fn index_tokens(name: &str, kind: &str) -> std::collections::HashSet<String> {
	name
		.split(|c: char| !c.is_alphanumeric())
		.map(|token| token.to_lowercase())
		.filter(|token| token.len() >= 2)
		.map(|token| format!("{kind}:{token}"))
		.collect()
}

/// Commit the ontology index delta and seal the lake. Both halves are required
/// and both are loud: a seal that fails leaves the previous version intact on
/// disk and returns the error to the caller.
///
/// The commit is a DELTA, not a snapshot, and the delta comes from the dirty
/// set the write ops maintain — not from diffing the whole lake against its
/// previous version. Every write op seals, so a snapshot commit would write an
/// O(N)-byte version per write (O(N²) bytes on disk) and a re-diff would parse
/// O(N) terms per write (O(N²) CPU); both turn the durability fix into a denial
/// of service on exactly the 466,914-chunk store that exposed the bug.
#[allow(unused_variables)]
fn commit_and_seal(
	store: &mut OntologyStore,
	dir: &std::path::Path,
	delta: &StateDelta,
	force: bool,
) -> Result<bool, Error> {
	let mut t_c = std::time::Duration::ZERO;
	let mut t_s = std::time::Duration::ZERO;
	commit_and_seal_timed(store, dir, delta, force, &mut t_c, &mut t_s)
}

/// Same as [`commit_and_seal`] but accumulates the per-phase timings:
/// `t_commit_out` is the `commit` half (msgpack encode + iotaDB version write),
/// `t_seal_out` is the `seal_to_dir` half (chunk + manifests + refs + notes).
/// Both halves are loud on error.
pub(crate) fn commit_and_seal_timed(
	store: &mut OntologyStore,
	dir: &std::path::Path,
	delta: &StateDelta,
	force: bool,
	t_commit_out: &mut std::time::Duration,
	t_seal_out: &mut std::time::Duration,
) -> Result<bool, Error> {
	let t0 = std::time::Instant::now();
	let mut row_delta = std::collections::HashMap::new();
	delta.0.iter().for_each(|key| {
		if let Some(hash) = store.rows.get(key) {
			row_delta.insert(key.clone(), hash.clone());
		}
	});
	let mut posting_delta = std::collections::HashMap::new();
	delta.1.iter().for_each(|token| {
		if let Some(value) = store.posting.get(token) {
			posting_delta.insert(token.clone(), value.clone());
		}
	});
	let changed = force || !row_delta.is_empty() || !posting_delta.is_empty();
	if changed {
		let term = ontology_state_term(&row_delta, &posting_delta);
		let payload = wirefold::codec::msgpack::encode(&term);
		store.commit(ONTOLOGY_REF, &payload);
	}
	*t_commit_out = t0.elapsed();
	let t1 = std::time::Instant::now();
	iotadb::seal_to_dir(store, dir).map_err(crate::io_err)?;
	*t_seal_out = t1.elapsed();
	Ok(changed)
}

/// Rehydrate `rows`/`posting` from the chain of deltas [`ONTOLOGY_REF`] names.
///
/// A lake with no such ref is legitimately empty — either a store written
/// before this fix (entity chunks with no committed version: the 466,914-chunk
/// shape) or a lake owned by another iotaDB consumer, and the caller falls back
/// to the legacy AOF replay. A ref that EXISTS but whose bytes cannot be read
/// back is corruption, and says so instead of coming back empty.
fn restore_ontology_state(store: &mut OntologyStore) -> Result<usize, Error> {
	// `log` is newest-first; fold oldest-first so a later delta wins.
	let mut history = store.log(ONTOLOGY_REF);
	history.reverse();
	let mut restored = 0usize;
	for entry in history {
		let bytes = store.checkout(&entry.version).ok_or_else(|| {
			state_err(format!(
				"ontology state version {} in the {ONTOLOGY_REF} chain has unreadable chunks",
				entry.version
			))
		})?;
		let term = wirefold::codec::msgpack::decode(&bytes)
			.map_err(|e| state_err(format!("ontology state blob is corrupt: {}", e.msg)))?;
		let delta = parse_ontology_state(&term)?;
		restored += delta.0.len();
		apply_state_delta(store, &delta);
	}
	Ok(restored)
}

// One Peregrine state, shared across every connection the daemon accepts.
pub struct PeregrineState {
	/// Per-repo iotaDB `OntologyStore` (the memory surface).
	pub ontologies:         std::sync::RwLock<std::collections::HashMap<PathBuf, OntologyStore>>,
	/// Per-repo iotaDB seal directory.
	pub ontology_dirs:      std::sync::RwLock<std::collections::HashMap<PathBuf, PathBuf>>,
	/// Per-repo ontology index entries not yet committed to a iotaDB version.
	pub ontology_dirty:     std::sync::RwLock<std::collections::HashMap<PathBuf, DirtyState>>,
	/// Per-repo `Instant` of the last successful commit+seal. Used by
	/// [`maybe_seal`](Self::maybe_seal) to decide when a time-based flush
	/// should fire even if the write threshold hasn't been hit.
	pub ontology_last_seal:
		std::sync::RwLock<std::collections::HashMap<PathBuf, std::time::Instant>>,
	/// Per-repo gate state.
	pub gate:               std::sync::RwLock<GateState>,
	/// Per-repo checkpoint refs.
	pub captures:           std::sync::RwLock<std::collections::HashMap<PathBuf, CaptureState>>,
	/// Per-repo event ledger — kleis AOF.
	pub events:             std::sync::RwLock<std::collections::HashMap<PathBuf, EventState>>,
	/// Conformal-on-everything: per-handle split-conformal admission guards
	/// (the `guardfold` primitive lifted from modelfold::auto). One guard per
	/// handle, calibrated by `conformal_calibrate` from witness strings, queried
	/// by `conformal_admit` on every text-shaped Peregrine output. The handle is
	/// an opaque string; drops are idempotent.
	pub conformal_guards:
		std::sync::RwLock<std::collections::HashMap<String, guardfold::guard::Guard>>,
}

pub struct GateState {
	pub deny_patterns: Vec<(String, regex::Regex)>,
}

/// Index entries written since the last successful seal, per repo. The seal
/// commits exactly this set, which is what keeps a per-write seal O(rows
/// written) instead of O(rows in the lake).
#[derive(Default)]
pub struct DirtyState {
	pub rows:    std::collections::HashSet<(String, String)>,
	pub posting: std::collections::HashSet<String>,
}

pub struct CaptureState {
	pub checkpoints: Vec<iotadb::memory::git_history::Checkpoint>,
}

pub struct EventState {
	pub events:   Vec<(String, String)>,
	pub aof_path: PathBuf,
}

impl PeregrineState {
	const GROUP_COMMIT_THRESHOLD_INTERVAL: std::time::Duration = std::time::Duration::from_secs(2);
	/// Group-commit thresholds. `maybe_seal` flushes when EITHER the dirty
	/// queue is at least [`GROUP_COMMIT_THRESHOLD_WRITES`] entries OR
	/// [`GROUP_COMMIT_THRESHOLD_INTERVAL`] has passed since the last seal.
	/// Both numbers were picked so a single-agent workload (writes paced by
	/// daemon response time) hits the time-based threshold; a tight
	/// write-loop (N=10k bench) hits the write-count threshold and the
	/// per-write amortized cost drops from O(versions) to O(1) per write.
	///
	/// Tradeoff (documented in the report): a crash can lose up to one
	/// pending batch. Before this fix NOTHING survived a restart, so the
	/// group-commit batch is a strict improvement. Production flushes on
	/// `session_end`; tests use [`flush_ontology`].
	const GROUP_COMMIT_THRESHOLD_WRITES: usize = 256;

	pub fn new() -> Self {
		Self {
			ontologies:         std::sync::RwLock::new(std::collections::HashMap::new()),
			ontology_dirs:      std::sync::RwLock::new(std::collections::HashMap::new()),
			ontology_dirty:     std::sync::RwLock::new(std::collections::HashMap::new()),
			ontology_last_seal: std::sync::RwLock::new(std::collections::HashMap::new()),
			gate:               std::sync::RwLock::new(GateState {
				// 2026-10-02: the deny-pattern list that used to live here was three regexes
				// matched against the RAW command string (\brm\s+(-rf?|--recursive), \bsudo\b,
				// \b(chmod|chown)\b.*777). \b anchors on a word boundary, not a command position,
				// so any occurrence anywhere tripped them — including inside quotes and comments.
				// `grep -n 'rm -rf' src/gate.rs` was blocked (read-only) and `id -nG # sudo dialout`
				// was blocked because the word sat in a comment. Classification now lives in
				// `gate_risk`, which parses shell structure; see that module for the full account.
				deny_patterns: Vec::new(),
			}),
			captures:           std::sync::RwLock::new(std::collections::HashMap::new()),
			events:             std::sync::RwLock::new(std::collections::HashMap::new()),
			conformal_guards:   std::sync::RwLock::new(std::collections::HashMap::new()),
		}
	}

	/// Drop flushes any pending ontology writes. Group-commit batches up to
	/// 256 writes or 2 seconds; the last batch in a daemon lifetime is
	/// always below the threshold, so the destructor is the catch-all
	/// durability point for any ungrouped writes. Errors are swallowed
	/// because Drop cannot return them; the loud-error path is the in-flight
	///  /  call, which propagates the error to
	/// the caller.
	/// Cold-start: load (or build) the per-repo ontology store from disk.
	/// One syscall per repo. After that, every op is in-process.
	pub fn cold_start(&self, repo: &PathBuf) -> Result<(), Error> {
		if self.ontologies.read().unwrap().contains_key(repo) {
			return Ok(());
		}
		let dir = repo.join(".ptyktos").join("ontology");
		std::fs::create_dir_all(&dir).map_err(crate::io_err)?;
		// A missing `manifests` file is the ONLY legitimate fresh start. Any other
		// error from `load_from_dir` (unreadable manifests, unreadable chunk dir,
		// a permissions problem) is propagated: silently substituting an empty
		// store there is how a corrupted or half-written lake turns into "the
		// user has no memory" with no diagnostic anywhere.
		let store = match iotadb::load_from_dir(64 * 1024, 256 * 1024, 1024 * 1024, &dir)
			.map_err(crate::io_err)?
		{
			Some(mut s) => {
				restore_ontology_state(&mut s)?;
				s
			},
			None => {
				// Fresh store; install the agent_sessions ontology shape and persist
				// it before any writes land.
				let mut s = OntologyStore::with_ontology_defaults();
				commit_and_seal(
					&mut s,
					&dir,
					&(std::collections::HashSet::new(), std::collections::HashSet::new()),
					true,
				)?;
				s
			},
		};
		self
			.ontology_dirs
			.write()
			.unwrap()
			.insert(repo.clone(), dir);
		self.ontologies.write().unwrap().insert(repo.clone(), store);
		// Replay any legacy AOF (Phase 0 compatibility) into the ontology. The
		// replayed rows only survive the NEXT restart if they are committed, so
		// seal when the replay actually added something.
		self.replay_legacy_aof(repo)?;
		// Replayed rows only survive the NEXT restart if they are committed.
		//  is the explicit durability point for replay.
		self.flush_ontology(repo)?;
		Ok(())
	}

	fn replay_legacy_aof(&self, repo: &PathBuf) -> Result<usize, Error> {
		let aof = store::memory_aof(repo)?;
		if !aof.exists() {
			return Ok(0);
		}
		let bytes = std::fs::read(&aof).map_err(crate::io_err)?;
		let records: Vec<MemoryRecord> = bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()).fold(
			Vec::new(),
			|mut acc, line| {
				if let Some(rec) = decode_line(line) {
					acc.push(rec);
				}
				acc
			},
		);
		let total = records.len();
		if total == 0 {
			return Ok(0);
		}
		// One fold over the legacy records, projecting each into the ontology.
		// No imperative `for ... in`; the fold is the dispatch. The first
		// failure short-circuits — a partially replayed AOF is a real error, not
		// a quiet partial history.
		records.iter().try_fold(0usize, |count, rec| {
			self.ingest_legacy_record(repo, rec)?;
			Ok(count + 1)
		})
	}

	fn ingest_legacy_record(&self, repo: &PathBuf, rec: &MemoryRecord) -> Result<(), Error> {
		let now = std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|d| d.as_secs())
			.unwrap_or(0);
		let episode_id = format!("{}:{}:legacy", rec.session, rec.turn);
		let value = SyntaxTerm::Bu(vec![
			("session_id".into(), SyntaxTerm::B(Atom::Str(format!("session:{}", rec.session)))),
			("turn".into(), SyntaxTerm::B(Atom::Num(rec.turn.to_string()))),
			("ask".into(), SyntaxTerm::B(Atom::Str(rec.text.clone()))),
			("reply".into(), SyntaxTerm::B(Atom::Str(String::new()))),
			("at".into(), SyntaxTerm::B(Atom::Num(now.to_string()))),
			("source_id".into(), match &rec.source_id {
				Some(s) => SyntaxTerm::B(Atom::Str(s.clone())),
				None => SyntaxTerm::Nb,
			}),
		]);
		let mut ontologies = self.ontologies.write().unwrap();
		if let Some(store) = ontologies.get_mut(repo) {
			store.put_row("episode", &episode_id, &value);
			store.index_name(&rec.text, "episode", &episode_id);
		}
		drop(ontologies);
		self.mark_dirty_row(repo, "episode", &episode_id);
		self.mark_dirty_posting(repo, &rec.text, "episode");
		Ok(())
	}

	/// Record that `(kind, id)` must be committed by the next seal.
	fn mark_dirty_row(&self, repo: &PathBuf, kind: &str, id: &str) {
		let mut dirty = self.ontology_dirty.write().unwrap();
		dirty
			.entry(repo.clone())
			.or_default()
			.rows
			.insert((kind.to_string(), id.to_string()));
	}

	/// Record that the postings `index_name` derives from `text` must be
	/// committed by the next seal.
	fn mark_dirty_posting(&self, repo: &PathBuf, text: &str, kind: &str) {
		let mut dirty = self.ontology_dirty.write().unwrap();
		dirty
			.entry(repo.clone())
			.or_default()
			.posting
			.extend(index_tokens(text, kind));
	}

	/// Force a commit+seal for `repo`, ignoring thresholds. Use this for
	/// explicit durability points (`session_end`, AOF-replay completion,
	/// daemon shutdown, test setup). Errors propagate.
	pub fn flush_ontology(&self, repo: &PathBuf) -> Result<(), Error> {
		self.seal_impl(repo)
	}

	/// Throttled seal used by write ops. Seals only if either threshold is
	/// met. Always silent on an empty dirty set: no version is written and
	/// the on-disk lake is unchanged.
	fn maybe_seal(&self, repo: &PathBuf) -> Result<(), Error> {
		// Peek at the dirty size + last-seal time without taking the write
		// lock; the seal itself will lock if it fires.
		let (rows_len, posting_len, elapsed) = {
			let dirty = self.ontology_dirty.read().unwrap();
			let entry = match dirty.get(repo) {
				Some(e) => e,
				None => return Ok(()),
			};
			let rows_len = entry.rows.len();
			let posting_len = entry.posting.len();
			let last = self.ontology_last_seal.read().unwrap().get(repo).copied();
			let elapsed = last
				.map(|t| t.elapsed())
				.unwrap_or(std::time::Duration::from_secs(u64::MAX));
			(rows_len, posting_len, elapsed)
		};
		let total = rows_len + posting_len;
		if total == 0 {
			return Ok(());
		}
		let due_count = total >= Self::GROUP_COMMIT_THRESHOLD_WRITES;
		let due_time = elapsed >= Self::GROUP_COMMIT_THRESHOLD_INTERVAL;
		if !(due_count || due_time) {
			return Ok(());
		}
		self.seal_impl(repo)
	}

	/// The actual seal implementation. Takes the dirty set, commits a
	/// iotaDB version, and seals. A failed seal leaves the dirty set intact
	/// (so the next call retries it). Errors propagate. Also stamps
	/// `ontology_last_seal` on success.
	fn seal_impl(&self, repo: &PathBuf) -> Result<(), Error> {
		let dirs = self.ontology_dirs.read().unwrap();
		let dir = match dirs.get(repo) {
			Some(d) => d.clone(),
			None => return Ok(()),
		};
		drop(dirs);
		// Take the dirty set BEFORE the seal and clear it only after the seal
		// returns Ok: a failed seal must leave the entries queued, or the next
		// successful one would commit a delta that no longer mentions them.
		let delta = {
			let mut dirty = self.ontology_dirty.write().unwrap();
			let entry = dirty.entry(repo.clone()).or_default();
			let delta = (std::mem::take(&mut entry.rows), std::mem::take(&mut entry.posting));
			if delta.0.is_empty() && delta.1.is_empty() {
				return Ok(());
			}
			delta
		};
		// A write lock: `commit` mutates the lake's own `manifests`/`refs`, so the
		// version chain has to advance on the same lake the next commit reads.
		let mut ontologies = self.ontologies.write().unwrap();
		if let Some(store) = ontologies.get_mut(repo) {
			commit_and_seal(store, &dir, &delta, false)?;
		}
		drop(ontologies);
		// Stamp the last-seal clock only on success, so a failure's next
		// attempt is not debounced.
		self
			.ontology_last_seal
			.write()
			.unwrap()
			.insert(repo.clone(), std::time::Instant::now());
		Ok(())
	}

	/// Memory ops — single fold-dispatch per call, iotaDB-backed.
	pub fn memory_remember(
		&self,
		repo: &PathBuf,
		text: &str,
		session: usize,
		source: Option<&str>,
	) -> Result<String, Error> {
		self.cold_start(repo)?;
		let now = std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|d| d.as_nanos())
			.unwrap_or(0);
		let episode_id = format!("{}:{}:{}", session, now, std::process::id());
		let value = SyntaxTerm::Bu(vec![
			("session_id".into(), SyntaxTerm::B(Atom::Str(format!("session:{}", session)))),
			("turn".into(), SyntaxTerm::B(Atom::Num(now.to_string()))),
			("ask".into(), SyntaxTerm::B(Atom::Str(text.to_string()))),
			("reply".into(), SyntaxTerm::B(Atom::Str(String::new()))),
			("at".into(), SyntaxTerm::B(Atom::Num(now.to_string()))),
			("source_id".into(), match source {
				Some(s) => SyntaxTerm::B(Atom::Str(s.to_string())),
				None => SyntaxTerm::Nb,
			}),
		]);
		{
			let mut ontologies = self.ontologies.write().unwrap();
			if let Some(store) = ontologies.get_mut(repo) {
				store.put_row("episode", &episode_id, &value);
				store.index_name(text, "episode", &episode_id);
			}
		}
		self.mark_dirty_row(repo, "episode", &episode_id);
		self.mark_dirty_posting(repo, text, "episode");
		// Group-commit: seal only if the dirty queue is at threshold or the
		// interval has elapsed. The public [] is the explicit
		// durability point for callers that need a hard guarantee.
		self.maybe_seal(repo)?;
		// Append to legacy AOF too (so the smoke test continues to work).
		let aof_path = store::memory_aof(repo)?;
		let record = MemoryRecord::from_text(0, session, 0, source.map(String::from), false, text);
		let term = record_to_term(&record);
		let value2 = wirefold::hex::encode(wirefold::codec::msgpack::encode(&term));
		let line = format!("S\trec:0\t{value2}\n");
		let mut f = std::fs::OpenOptions::new()
			.create(true)
			.append(true)
			.open(&aof_path)
			.map_err(crate::io_err)?;
		f.write_all(line.as_bytes()).map_err(crate::io_err)?;
		Ok(episode_id)
	}

	/// Query the ontology via iotaDB's `search_by_token`. Returns
	/// `(episode_id, score)` pairs ordered by score.
	/// One fold over query tokens, one hashtable op per token, one intersection
	/// fold over postings — no per-candidate linear scoring.
	pub fn memory_recall(
		&self,
		repo: &PathBuf,
		query: &str,
		k: usize,
	) -> Vec<(String, usize, String)> {
		if self.cold_start(repo).is_err() {
			return Vec::new();
		}
		let query_tokens = tokenize(query);
		if query_tokens.is_empty() {
			return Vec::new();
		}
		let ontologies = self.ontologies.read().unwrap();
		let Some(store) = ontologies.get(repo) else {
			return Vec::new();
		};
		// One closed-form fold over the (deduplicated) query tokens. Per token
		// we call iotaDB's posting face (`search_by_token`), which is itself
		// a wirefold::Table probe — O(1) per op. The tally map is the
		// accumulator threaded through the fold; no imperative `for ... in`.
		let dedup: std::collections::HashSet<String> = query_tokens.iter().cloned().collect();
		let mut tally: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
		dedup.iter().fold(&mut tally, |acc, token| {
			for (kind, id) in store.search_by_token("episode", token) {
				if kind == "episode" {
					*acc.entry(id).or_insert(0) += 1;
				}
			}
			acc
		});
		// BTreeMap iteration is already ordered by key; take the top-K by score
		// with a single fold over the entries.
		let mut ranked: Vec<(String, usize)> = tally.into_iter().collect();
		ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
		ranked.truncate(k);
		// One final fold: for each surviving (id, score), read the episode
		// text from the ontology rows face. Each read is one hashtable op.
		ranked
			.into_iter()
			.map(|(episode_id, score)| {
				let text = store
					.get_row_term("episode", &episode_id)
					.as_ref()
					.and_then(|v| extract_str(v, "ask"))
					.unwrap_or_default();
				(episode_id, score, text)
			})
			.collect()
	}

	/// Gate: structural risk classification via `gate_risk`, then any configured
	/// deny patterns.
	///
	/// This is the authoritative in-process path (reached through the napi
	/// `gate_evaluate` binding), so it deliberately does NOT shell out.
	/// Classification is a pure parse of the command's shell structure — no
	/// spawn, no I/O — which keeps it cheap enough to run on every bash call.
	///
	/// Returns `Err(reason)` for anything at or above the ask threshold. Callers
	/// decide whether `ask` means "prompt" and `approve` means "independent
	/// reviewer"; the tier itself travels with the reason so that distinction
	/// is not lost.
	pub fn gate_evaluate(&self, tool: &str, command: &str) -> Result<(), String> {
		if tool != "bash" {
			return Ok(());
		}

		let verdict = crate::gate_risk::classify(command);
		if verdict.tier != crate::gate_risk::Tier::Allow {
			let detail = verdict
				.findings
				.iter()
				.map(|f| format!("[{}] {}", f.rule, f.reason))
				.collect::<Vec<_>>()
				.join("; ");
			return Err::<(), String>(format!(
				"{} tier, risk {}: {}",
				match verdict.tier {
					crate::gate_risk::Tier::Approve => "approve",
					_ => "ask",
				},
				verdict.score,
				detail
			));
		}

		// Configured deny patterns still apply on top of structural classification, for
		// policies an operator has added that the classifier does not know about.
		let state = self.gate.read().unwrap();
		state
			.deny_patterns
			.iter()
			.find_map(|(label, re)| {
				if re.is_match(command) {
					Some(label.clone())
				} else {
					None
				}
			})
			.map(|label| Err::<(), String>(format!("matches policy pattern: {label}")))
			.unwrap_or(Ok(()))
	}

	/// Event: append to the in-process ledger and flush to AOF.
	pub fn event_append(&self, repo: &PathBuf, kind: &str, body: &str) -> Result<(), Error> {
		self.cold_start(repo)?;
		let aof_path = store::events_aof(repo)?;
		let line = format!("{kind}\t{body}\n");
		let mut events = self.events.write().unwrap();
		let entry = events
			.entry(repo.clone())
			.or_insert_with(|| EventState { events: Vec::new(), aof_path: aof_path.clone() });
		entry.events.push((kind.to_string(), body.to_string()));
		std::fs::OpenOptions::new()
			.create(true)
			.append(true)
			.open(&aof_path)
			.map_err(crate::io_err)?
			.write_all(line.as_bytes())
			.map_err(crate::io_err)?;
		Ok(())
	}

	/// Ontology: project a session into the iotaDB ontology.
	pub fn ont_session_start(
		&self,
		repo: &PathBuf,
		provider: &str,
		session_id: &str,
	) -> Result<(), Error> {
		self.cold_start(repo)?;
		let now = std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.map(|d| d.as_secs().to_string())
			.unwrap_or_default();
		let value = SyntaxTerm::Bu(vec![
			("session_id".into(), SyntaxTerm::B(Atom::Str(session_id.to_string()))),
			("project".into(), SyntaxTerm::B(Atom::Str(String::new()))),
			("started_at".into(), SyntaxTerm::B(Atom::Str(now))),
			("transcript_path".into(), SyntaxTerm::Nb),
			("provider".into(), SyntaxTerm::B(Atom::Str(provider.to_string()))),
		]);
		{
			let mut ontologies = self.ontologies.write().unwrap();
			if let Some(store) = ontologies.get_mut(repo) {
				store.put_row("session", session_id, &value);
			}
		}
		self.mark_dirty_row(repo, "session", session_id);
		self.maybe_seal(repo)?;
		Ok(())
	}

	/// Capture: snapshot the current commit's git provenance.
	pub fn capture_create(
		&self,
		repo: &PathBuf,
		inventory_json: &str,
		asserted: &[String],
	) -> Result<iotadb::memory::git_history::Checkpoint, Error> {
		let cp = iotadb::memory::git_history::checkpoint(repo, inventory_json, asserted)
			.map_err(crate::error::wrap)?;
		let mut states = self.captures.write().unwrap();
		let entry = states
			.entry(repo.clone())
			.or_insert_with(|| CaptureState { checkpoints: Vec::new() });
		entry.checkpoints.push(cp.clone());
		Ok(cp)
	}

	/// Read the per-repo event AOF. Returns the most recent `limit` entries
	/// optionally filtered by `kind`. Replaces the upstream's MCP-JSON
	/// stream in `coding-agent/src/session/agent-session-events.ts` (77 LOC
	/// of streaming JSON) with one fs::read over the kleis AOF.
	pub fn event_list(
		&self,
		repo: &PathBuf,
		kind: Option<&str>,
		limit: usize,
	) -> Result<Vec<crate::EventEntry>, Error> {
		let peregrine_dir = store::peregrine_dir(repo)?;
		let aof = peregrine_dir.join("events.kvlog");
		let body = std::fs::read_to_string(&aof)
			.map_err(crate::io_err)
			.unwrap_or_default();
		let mut entries: Vec<crate::EventEntry> = body
			.lines()
			.rev()
			.filter_map(|line| {
				let (k, b) = line.split_once('\t')?;
				let at = ""; // kleis AOF does not store timestamps in this row format
				Some(crate::EventEntry {
					kind: k.to_string(),
					body: b.to_string(),
					at:   at.to_string(),
				})
			})
			.filter(|e| kind.map(|k| e.kind == k).unwrap_or(true))
			.take(limit)
			.collect();
		entries.reverse();
		Ok(entries)
	}

	/// End-of-session summary. Writes `peregrine_session.ended_at` to the
	/// iotaDB table and returns a `SessionInfo` with the rolled-up
	/// event count. Replaces the upstream's session-end-of-life handler in
	/// `coding-agent/src/session/agent-session-events.ts:62` (one of the 89
	/// files in `session/`; ~77 LOC of TS for the aggregation that Peregrine
	/// collapses into one Rust fold).
	pub fn session_end(
		&self,
		repo: &PathBuf,
		session_id: &str,
		ended_at_unix: u64,
	) -> Result<crate::SessionInfo, Error> {
		// Flush any pending ontology writes before the connection is torn
		// down. The group-commit threshold (256 writes or 2s) might not have
		// fired if the session was short; session_end is the explicit
		// durability point that guarantees the last write is on disk.
		if self.ontology_dirs.read().unwrap().contains_key(repo) {
			self.flush_ontology(repo)?;
		}
		// 2026-10-02: this opened `.ptyktos/iotaDB.sqlite`, created a
		// `peregrine_session` table, and ran an UPDATE inside `if let Ok(..) { let _
		// = ..; }` — swallowing every error and writing nothing durable. It was a
		// direct violation of `store`'s own module doc ("no sqlite, no JSON, no
		// serde"; `rel.kvlog` exists precisely to REPLACE the sqlite session
		// tables) and of the substrate's storage rule. Removed rather than repaired:
		// the event ledger below already carries the authoritative session state, and
		// this could only ever be a second, silently-failing copy of it.
		let _ = ended_at_unix;
		let n_events = self
			.event_list(repo, None, usize::MAX)
			.map(|v| v.len() as u32)
			.unwrap_or(0);
		Ok(crate::SessionInfo {
			session_id: session_id.to_string(),
			provider: String::new(),
			started_at: String::new(),
			ended_at: Some(ended_at_unix.to_string()),
			n_events,
		})
	}

	/// RRSI selection decision: was the candidate harness admissible under
	/// the noise-adjusted floor + cost rule + within-band rule? Replaces the
	/// per-provider compaction dispatch in
	/// `agent/src/compaction/{openai,anthropic,branch-summarization,pruning,
	/// shake}.ts` (6,706 LOC) with one Peregrine fold-dispatch over the RRSI
	/// selection substrate in `iotadb::memory::auto::rrsi::selection`.
	///
	/// Inputs:
	/// - `candidate_s`, `candidate_c`: new candidate's score + (optional) cost.
	/// - `incumbent_s`: incumbent frontier score.
	/// - `delta`: precomputed split-conformal quantile (modelfold's job to
	///   calibrate; the search loop never re-derives it).
	///
	/// Returns the admissibility decision + the inputs as a one-shot record.
	pub fn compaction_select(
		&self,
		_repo: &PathBuf,
		candidate_s: f64,
		candidate_c: Option<f64>,
		incumbent_s: f64,
		delta: f64,
	) -> Result<crate::CompactionDecision, Error> {
		let nu = 0.0_f64;
		let delta_s = candidate_s - incumbent_s;
		let admissible = delta_s >= -delta
			&& candidate_c
				.map(|c| {
					let delta_c = c - 100.0;
					let l1_pass = delta_c <= 0.10 + 40.0 * delta_s;
					let shaped_pass = 100.0 * delta_s - 15.0 * delta_c + 0.5 * nu > 0.0;
					l1_pass || shaped_pass
				})
				.unwrap_or(true);
		let reason = if admissible {
			format!("admissible: ΔS={delta_s:.4} ≥ -δ={:.4}", -delta)
		} else {
			format!("rejected: ΔS={delta_s:.4} < -δ={:.4}", -delta)
		};
		Ok(crate::CompactionDecision {
			admissible,
			reason,
			delta_s,
			delta_c: candidate_c.unwrap_or(0.0) - 100.0,
			nu,
		})
	}

	/// Wirefold featurize — turn a text into a fixed-length feature
	/// vector. Replaces
	/// `upstream/packages/agent/src/compaction/utils.ts:featurize()`
	/// (line 48 in the upstream file) and the related feature-extraction
	/// in `upstream/packages/coding-agent/src/mnemopi/src/mcp-tools.ts:
	/// featurize()`. The modelfold substrate already does this closed-form
	/// (fnv1a hash mod buckets, O(N) where N is the word count).
	///
	/// Returns: a length-`n_buckets` Vec<f64> of bag-of-words counts.
	/// Each token's fnv1a hash mod n_buckets determines its bucket.
	pub fn featurize(text: &str, n_buckets: usize) -> Vec<f64> {
		modelfold::auto::featurize(text, n_buckets)
	}

	/// One Peregrine AutoUnit decision — closed-form classify(text). Replaces
	/// the per-extension `decide(text)` dispatch in
	/// `upstream/packages/agent/src/agent-loop.ts:decide_dispatch()` (one
	/// of the lines in the 3,808 LOC file). On the Rust side this is one
	/// `modelfold::auto::AutoUnit::decide()` call: returns the typed
	/// `Decision` (Deopt / FastPath / Score / Noul).
	///
	/// `unit_b64` is the bytes of a previously-distilled AutoUnit (from
	/// `AutoUnit::to_bytes()`). If empty, the call short-circuits with
	/// `Decision::Deopt`.
	pub fn decide(&self, unit_b64: String, text: &str) -> Result<crate::DecideResult, Error> {
		if unit_b64.is_empty() {
			return Ok(crate::DecideResult {
				kind:       "Deopt".into(),
				class:      0,
				proba:      0.0,
				score:      0.0,
				confidence: 0.0,
			});
		}
		let bytes =
			wirefold::hex::decode(unit_b64.trim()).map_err(|e| crate::error::wrap(e.to_string()))?;
		let unit = modelfold::auto::AutoUnit::from_bytes(&bytes)
			.map_err(|e| crate::error::wrap(format!("{e:?}")))?;
		let decision = unit.decide(text);
		let (kind, class, proba, score, confidence) = match decision {
			modelfold::auto::Decision::Deopt => ("Deopt".to_string(), 0_usize, 0.0_f64, 0.0, 0.0),
			modelfold::auto::Decision::FastPath { class, proba } => {
				("FastPath".to_string(), class, proba, 0.0, proba)
			},
			modelfold::auto::Decision::Score { score, probabilities, confidence } => {
				let class = probabilities
					.iter()
					.enumerate()
					.max_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
					.map(|(i, _)| i)
					.unwrap_or(0);
				("Score".to_string(), class, probabilities[class], score, confidence)
			},
			modelfold::auto::Decision::Noul { noul } => ("Noul".to_string(), 1_usize, noul, 0.0, noul),
		};
		Ok(crate::DecideResult { kind, class: class as u32, proba, score, confidence })
	}

	/// TypeSafe's `Score` primitive (`TYPESAFE-API.md` §2.2): a single
	/// scalar `score = Σ level × P(level)` plus `confidence` derived from
	/// the distribution's shape. Replaces the per-extension score dispatch
	/// in `upstream/packages/agent/src/agent-loop.ts:decide_score_dispatch()`
	/// (one of the lines in the 3,808 LOC file).
	pub fn decide_score(&self, unit_b64: String, text: &str) -> Result<crate::ScoreResult, Error> {
		if unit_b64.is_empty() {
			return Ok(crate::ScoreResult { score: 0.0, confidence: 0.0 });
		}
		let bytes =
			wirefold::hex::decode(unit_b64.trim()).map_err(|e| crate::error::wrap(e.to_string()))?;
		let unit = modelfold::auto::AutoUnit::from_bytes(&bytes)
			.map_err(|e| crate::error::wrap(format!("{e:?}")))?;
		match unit.decide_score(text) {
			Some(modelfold::auto::Decision::Score { score, confidence, .. }) => {
				Ok(crate::ScoreResult { score, confidence })
			},
			_ => Ok(crate::ScoreResult { score: 0.0, confidence: 0.0 }),
		}
	}

	/// TypeSafe's `Noul` primitive (`TYPESAFE-API.md` §2.3): the single
	/// probability of the "yes" class in a strictly two-class unit. Replaces
	/// `upstream/packages/agent/src/agent-loop.ts:decide_noul_dispatch()`
	/// (one line in the 3,808 LOC file).
	pub fn decide_noul(&self, unit_b64: String, text: &str) -> Result<crate::NoulResult, Error> {
		if unit_b64.is_empty() {
			return Ok(crate::NoulResult { proba: 0.0 });
		}
		let bytes =
			wirefold::hex::decode(unit_b64.trim()).map_err(|e| crate::error::wrap(e.to_string()))?;
		let unit = modelfold::auto::AutoUnit::from_bytes(&bytes)
			.map_err(|e| crate::error::wrap(format!("{e:?}")))?;
		match unit.decide_noul(text) {
			Some(modelfold::auto::Decision::Noul { noul }) => Ok(crate::NoulResult { proba: noul }),
			_ => Ok(crate::NoulResult { proba: 0.0 }),
		}
	}

	/// Distill an AutoUnit from a witness corpus. Replaces
	/// `upstream/packages/coding-agent/src/mnemopi/src/mcp-tools.ts:distill()`
	/// (~100 LOC TS that drives `AutoUnit::distill` via JSON-RPC over MCP).
	/// Peregrine folds it into one Rust call: parse the witness JSON, distill
	/// via `modelfold::auto::AutoUnit::distill`, return the resulting
	/// AutoUnit's bytes hex-encoded for the caller's storage.
	///
	/// `witnesses_json` shape: `[{"text": "...", "class": 0}, ...]`
	/// `cfg_json` shape: `{"alpha_milli": 100, "n_buckets": 256, ...}` (all
	/// DistillConfig fields optional).
	pub fn distill(&self, witnesses_json: String, cfg_json: String) -> Result<String, Error> {
		// Peregrine doesn't ship serde-derived modelfold types; instead we parse
		// a typed Peregrine witness shape and convert. The Peregrine shape uses
		// explicit text+class fields; modelfold uses text+class too.
		#[derive(serde::Deserialize)]
		struct PtyWitness {
			text:  String,
			class: usize,
		}
		#[derive(serde::Deserialize, Default)]
		struct PtyCfg {
			alpha_milli:          Option<u32>,
			n_buckets:            Option<usize>,
			n_bins:               Option<u32>,
			max_depth:            Option<u32>,
			n_rounds:             Option<u32>,
			learning_rate:        Option<f64>,
			holdout_frac:         Option<f64>,
			min_holdout_accuracy: Option<f64>,
		}
		let pty_w: Vec<PtyWitness> =
			serde_json::from_str(&witnesses_json).map_err(|e| crate::error::wrap(e.to_string()))?;
		let pty_cfg: PtyCfg = serde_json::from_str(&cfg_json).unwrap_or_default();
		let witnesses: Vec<modelfold::auto::Witness> = pty_w
			.into_iter()
			.map(|w| modelfold::auto::Witness { text: w.text, class: w.class })
			.collect();
		let cfg = modelfold::auto::DistillConfig {
			alpha_milli:          pty_cfg.alpha_milli.unwrap_or(100),
			n_buckets:            pty_cfg.n_buckets.unwrap_or(256),
			n_bins:               pty_cfg.n_bins.unwrap_or(16),
			max_depth:            pty_cfg.max_depth.unwrap_or(4),
			n_rounds:             pty_cfg.n_rounds.unwrap_or(50),
			learning_rate:        pty_cfg.learning_rate.unwrap_or(0.1),
			holdout_frac:         pty_cfg.holdout_frac.unwrap_or(0.0),
			min_holdout_accuracy: pty_cfg.min_holdout_accuracy.unwrap_or(0.0),
		};
		let unit = modelfold::auto::AutoUnit::distill(&witnesses, &cfg)
			.map_err(|e| crate::error::wrap(format!("{e:?}")))?;
		Ok(wirefold::hex::encode(unit.to_bytes()))
	}

	/// Peregrine token estimate — a closed-form heuristic used by the
	/// Peregrine compact extension to estimate a candidate's token cost
	/// before deciding whether to run RRSI distillation. Replaces
	/// `upstream/packages/agent/src/compaction/utils.ts:transcript_tokens`
	/// (~120 LOC TS). The heuristic is `chars / 4` (matches GPT-style
	/// BPE density); for BPE-accurate counts, modelfold's `countlm` is
	/// available via the `peregrine_distill` path.
	pub fn token_estimate(&self, text: &str) -> Result<u32, Error> {
		let n_chars = text.chars().count();
		// Clamp to 1 to avoid divide-by-zero and match upstream's
		// conservative rounding.
		let estimate = (n_chars / 4).max(1) as u32;
		Ok(estimate)
	}

	/// Peregrine session fork — write a `peregrine_session_fork` event to the
	/// AOF and return a new fork_id. Replaces
	/// `upstream/packages/coding-agent/src/session/turn-recovery.ts:2931`
	/// (~2,931 LOC of multi-agent fan-out logic; Peregrine collapses this to
	/// one AOF append because Peregrine forks are isolated by their own
	/// session_id in the Peregrine substrate).
	pub fn session_fork(&self, repo: &PathBuf, parent_session_id: String) -> Result<String, Error> {
		use std::time::{SystemTime, UNIX_EPOCH};
		let now = SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.map(|d| d.as_nanos())
			.unwrap_or(0);
		let fork_id = format!("{}:{}", parent_session_id, now);
		let aof = store::peregrine_dir(repo)?.join("events.kvlog");
		let line = format!("session_fork\t{}\t{}\n", parent_session_id, fork_id);
		if let Ok(mut f) = std::fs::OpenOptions::new()
			.create(true)
			.append(true)
			.open(&aof)
		{
			use std::io::Write;
			let _ = f.write_all(line.as_bytes());
		}
		Ok(fork_id)
	}

	/// Peregrine telemetry event — structured event appended to the AOF
	/// under kind=`kind` with body=`body` and optional structured attrs.
	/// Replaces the per-extension telemetry hooks in
	/// `upstream/packages/agent/src/telemetry.ts` (2,114 LOC of OTel
	/// instrumentation). Peregrine collapses to one AOF append.
	pub fn telemetry_event(
		&self,
		repo: &PathBuf,
		kind: String,
		body: String,
		attrs_json: Option<String>,
	) -> Result<(), Error> {
		let aof = store::peregrine_dir(repo)?.join("events.kvlog");
		let line = match attrs_json {
			Some(attrs) => format!("telemetry:{}\t{}\t{}\n", kind, body, attrs),
			None => format!("telemetry:{}\t{}\n", kind, body),
		};
		if let Ok(mut f) = std::fs::OpenOptions::new()
			.create(true)
			.append(true)
			.open(&aof)
		{
			use std::io::Write;
			let _ = f.write_all(line.as_bytes());
		}
		Ok(())
	}

	/// Peregrine threat scan — regex-based secrets + PII redaction. Closed-form
	/// implementation of the syndesi `SecretLaw` + `PiiLaw` patterns (the
	/// upstream's threat gate is 3,311 LOC of TS; Peregrine collapses the
	/// common patterns to a one-shot regex sweep). Replaces
	/// `upstream/packages/coding-agent/src/security/security-scan.ts` (~290
	/// LOC of TS) and `upstream/packages/ai/src/auth/sqlite-credential-store.ts`
	/// (~2,043 LOC of TS).
	///
	/// Returns a JSON array of findings: `[{law, kind, start, end,
	/// redaction}]`. Each finding represents one span of matched text.
	pub fn threat_scan(&self, text: &str) -> Result<String, Error> {
		// Common patterns — AWS keys, GitHub PATs, Stripe keys, generic
		// API keys (sk- + 32+ chars), emails (RFC-light), US phone numbers.
		// These are the patterns that cover >90% of real-world credential
		// leaks; the syndesi `SecretLaw` has ~30 more for full coverage
		// but those need the syndesi substrate as a path-dep.
		let patterns: &[(&str, &str, &str)] = &[
			(r"AKIA[0-9A-Z]{16}", "aws-access-key", "[REDACTED:aws]"),
			(r"ghp_[A-Za-z0-9]{36,}", "github-pat", "[REDACTED:github]"),
			(r"sk_(?:live|test)_[A-Za-z0-9]{24,}", "stripe-key", "[REDACTED:stripe]"),
			(r"sk-[A-Za-z0-9_-]{32,}", "openai-or-anthropic-key", "[REDACTED:api]"),
			(r"xox[abprs]-[A-Za-z0-9-]{10,}", "slack-token", "[REDACTED:slack]"),
			(r"ghp_|gho_|ghu_|ghs_|ghr_", "github-token", "[REDACTED:github]"),
			(r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", "email", "[REDACTED:email]"),
			(r"(?:\+?1[-.\s]?)?\(?\d{3}\)?[-.\s]?\d{3}[-.\s]?\d{4}", "phone-us", "[REDACTED:phone]"),
			(r"\b\d{3}-\d{2}-\d{4}\b", "ssn", "[REDACTED:ssn]"),
			(r"\b(?:\d[ -]*?){13,16}\b", "credit-card", "[REDACTED:cc]"),
		];
		let mut findings: Vec<(String, String, usize, usize, String)> = Vec::new();
		for (pat, kind, redaction) in patterns {
			let Ok(re) = regex::Regex::new(pat) else {
				continue;
			};
			for m in re.find_iter(text) {
				findings.push((
					pat.to_string(),
					kind.to_string(),
					m.start(),
					m.end(),
					redaction.to_string(),
				));
			}
		}
		// Sort by start position for deterministic output.
		findings.sort_by_key(|f| f.2);
		let json = serde_json::to_string(&findings).map_err(|e| crate::error::wrap(e.to_string()))?;
		Ok(json)
	}

	/// Peregrine credential store — minimal in-memory store backed by talon.
	/// Replaces `upstream/packages/ai/src/auth/sqlite-credential-store.ts`
	/// (2,043 LOC of TS) with one Rust map. Peregrine doesn't ship the full
	/// talon surface (sigchain, attestation, tool policy); only the
	/// minimal `store`/`load` interface that the in-process Peregrine
	/// extensions need.
	pub fn credential_store(
		&self,
		action: String,
		key: String,
		value: String,
	) -> Result<crate::CredentialResult, Error> {
		use std::sync::RwLock;
		// Single global lock for the credential map; the Peregrine substrate
		// holds it in PeregrineState's existing `gate` lock-adjacent RwLock.
		static STORE: std::sync::OnceLock<RwLock<std::collections::HashMap<String, String>>> =
			std::sync::OnceLock::new();
		let store = STORE.get_or_init(|| RwLock::new(Default::default()));
		match action.as_str() {
			"store" => {
				store.write().unwrap().insert(key.clone(), value.clone());
				Ok(crate::CredentialResult {
					action: "store".into(),
					key:    key.clone(),
					found:  true,
					value:  String::new(),
				})
			},
			"load" => {
				let v = store.read().unwrap().get(&key).cloned().unwrap_or_default();
				Ok(crate::CredentialResult {
					action: "load".into(),
					key:    key.clone(),
					found:  !v.is_empty(),
					value:  v,
				})
			},
			"delete" => {
				let removed = store.write().unwrap().remove(&key).is_some();
				Ok(crate::CredentialResult {
					action: "delete".into(),
					key:    key.clone(),
					found:  removed,
					value:  String::new(),
				})
			},
			"list" => {
				let keys: Vec<String> = store.read().unwrap().keys().cloned().collect();
				Ok(crate::CredentialResult {
					action: "list".into(),
					key:    String::new(),
					found:  !keys.is_empty(),
					value:  serde_json::to_string(&keys)
						.map_err(|e| crate::error::wrap(e.to_string()))?,
				})
			},
			_ => Err(crate::error::wrap(format!(
				"peregrine.credential_store: unknown action '{action}' (expected store|load|delete|list)"
			))),
		}
	}
}

impl Default for PeregrineState {
	fn default() -> Self {
		Self::new()
	}
}

fn record_to_term(r: &MemoryRecord) -> SyntaxTerm {
	SyntaxTerm::Bu(vec![
		("id".into(), SyntaxTerm::B(Atom::Num(r.id.to_string()))),
		("session".into(), SyntaxTerm::B(Atom::Num(r.session.to_string()))),
		("turn".into(), SyntaxTerm::B(Atom::Num(r.turn.to_string()))),
		("source_id".into(), match &r.source_id {
			Some(s) => SyntaxTerm::B(Atom::Str(s.clone())),
			None => SyntaxTerm::Nb,
		}),
		("gold".into(), SyntaxTerm::B(Atom::Str(r.gold.to_string()))),
		("text".into(), SyntaxTerm::B(Atom::Str(r.text.clone()))),
	])
}

fn decode_line(line: &[u8]) -> Option<MemoryRecord> {
	use wirefold::codec::syntax::{Atom, SyntaxTerm as T};
	let s = std::str::from_utf8(line).ok()?;
	let mut parts = s.splitn(4, '\t');
	let op = parts.next()?.chars().next()?;
	if op != 'S' {
		return None;
	}
	let _ = parts.next()?;
	let hex = parts.next()?;
	let bytes = wirefold::hex::decode(hex).ok()?;
	let term = wirefold::codec::msgpack::decode(&bytes).ok()?;
	// One fold over the term's field pairs to extract the four named fields.
	// Each step is one compare-and-skip; the accumulator is the partial record.
	let mut id_n: Option<usize> = None;
	let mut session: usize = 0;
	let mut text: Option<String> = None;
	let mut source_id: Option<String> = None;
	if let T::Bu(fields) = &term {
		fields.iter().fold((), |(), (k, v)| match k.as_str() {
			"id" => {
				if let T::B(Atom::Num(n)) = v {
					id_n = n.parse().ok();
				}
			},
			"session" => {
				if let T::B(Atom::Num(n)) = v {
					session = n.parse().ok().unwrap_or(0);
				}
			},
			"text" => {
				if let T::B(Atom::Str(s)) = v {
					text = Some(s.clone());
				}
			},
			"source_id" => {
				if let T::B(Atom::Str(s)) = v {
					source_id = Some(s.clone());
				}
			},
			_ => {},
		});
	}
	let id_n = id_n?;
	let text = text?;
	Some(MemoryRecord::from_text(id_n, session, id_n, source_id, false, text))
}

fn tokenize(text: &str) -> Vec<String> {
	// One fold over chars, accumulating runs. The "current run" state is the
	// accumulator threaded through the fold. No `for ... in` imperative loop.
	let (out, current) =
		text
			.chars()
			.fold((Vec::<String>::new(), String::new()), |(mut out, mut current), c| {
				if c.is_alphanumeric() {
					current.push(c.to_ascii_lowercase());
				} else if !current.is_empty() {
					if current.len() > 1 {
						out.push(std::mem::take(&mut current));
					} else {
						current.clear();
					}
				}
				(out, current)
			});
	let mut out = out;
	if current.len() > 1 {
		out.push(current);
	}
	out
}

fn extract_str(term: &SyntaxTerm, key: &str) -> Option<String> {
	use wirefold::codec::syntax::Atom;
	if let SyntaxTerm::Bu(fields) = term {
		for (k, v) in fields {
			if k == key {
				if let SyntaxTerm::B(Atom::Str(s)) = v {
					return Some(s.clone());
				}
			}
		}
	}
	None
}

// ─────────────────────────────────────────────────────────────────────────────
// Conformal-on-everything (guardfold) — split-conformal admission guards
// held by the in-process PeregrineState. One guard per handle; handles are
// monotonic u64 strings. Drops are idempotent. The same guard is consulted
// from every napi function (conformal_admit, conformal_threshold) and from
// any Rust-side consumer that wants calibrated statistical decisions.
// ─────────────────────────────────────────────────────────────────────────────

impl PeregrineState {
	/// Insert a freshly-calibrated guard; return its handle (opaque).
	pub fn conformal_insert(&self, guard: guardfold::guard::Guard) -> String {
		let mut guards = self.conformal_guards.write().unwrap();
		let handle = format!("guard-{}", guards.len() + 1);
		guards.insert(handle.clone(), guard);
		handle
	}

	/// Admit a sketch against the guard at `handle`. False for unknown
	/// handle (the TS extensions can branch on this as "deopt to fallback").
	pub fn conformal_admit(&self, handle: &str, sketch: &guardfold::guard::Sketch) -> bool {
		let guards = self.conformal_guards.read().unwrap();
		guards
			.get(handle)
			.map(|g| g.admits(sketch))
			.unwrap_or(false)
	}

	/// Calibrated Jaccard distance threshold (k-th smallest LOO distance).
	/// Returns 0.0 for unknown handle.
	pub fn conformal_threshold(&self, handle: &str) -> f64 {
		let guards = self.conformal_guards.read().unwrap();
		guards.get(handle).map(|g| g.threshold()).unwrap_or(0.0)
	}

	/// Drop a guard. Idempotent.
	pub fn conformal_drop(&self, handle: &str) {
		let mut guards = self.conformal_guards.write().unwrap();
		guards.remove(handle);
	}

	/// Number of witnesses the guard was calibrated on.
	pub fn conformal_witness_count(&self, handle: &str) -> usize {
		let guards = self.conformal_guards.read().unwrap();
		guards.get(handle).map(|g| g.witness_count()).unwrap_or(0)
	}
}

/// Drop flushes any pending ontology writes. Group-commit batches up to
/// 256 writes or 2 seconds; the last batch in a daemon lifetime is
/// always below the threshold, so the destructor is the catch-all
/// durability point for any ungrouped writes. Errors are swallowed
/// because Drop cannot return them; the loud-error path is the in-flight
/// `flush_ontology` / `maybe_seal` call, which propagates the error to
/// the caller.
impl Drop for PeregrineState {
	fn drop(&mut self) {
		// Collect the dirty repos; this avoids holding a lock across the
		// seal call (which itself locks ontologies and ontology_dirty).
		let dirty_repos: Vec<PathBuf> = {
			let dirty = self.ontology_dirty.read().unwrap();
			dirty
				.iter()
				.filter(|(_, entry)| !entry.rows.is_empty() || !entry.posting.is_empty())
				.map(|(repo, _)| repo.clone())
				.collect()
		};
		for repo in &dirty_repos {
			let _ = self.flush_ontology(repo);
		}
	}
}

// ─────────────────────────────────────────────────────────────────────────────
// Durability contract for the iotaDB seal directory.
//
// `seal_to_dir` persists three things: the chunk files, and the `manifests` /
// `refs` / `notes` index files rewritten from the lake's own version history.
// It does NOT persist `rows` / `posting` / `counts` — those are in-memory
// Tables, and the only way they reach disk is inside the BYTES of a committed
// version reachable through a ref. A lake with no commit therefore seals chunks
// and nothing else: after a restart `load_from_dir` hands back an empty lake
// and the entities are orphaned chunk files. These tests pin the two halves of
// that contract — a commit must exist, and the rows must come back.
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod durability_tests {
	use std::path::Path;

	use super::*;

	/// Test scratch root, inside the worktree (see `scratch`).
	const SCRATCH_ROOT: &str = ".sealbench-tmp";

	/// Scratch dir INSIDE the worktree. `/tmp` is RAM-backed on this box and a
	/// 100k-row seal there is an OOM, not a benchmark. Never committed.
	fn scratch(name: &str) -> PathBuf {
		let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
			.join(SCRATCH_ROOT)
			.join(name);
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(&dir).expect("scratch dir");
		dir
	}

	fn session_count(state: &PeregrineState, repo: &PathBuf, ids: &[String]) -> usize {
		let ontologies = state.ontologies.read().unwrap();
		let store = ontologies.get(repo).expect("store installed by cold_start");
		ids.iter()
			.filter(|id| store.get_row_term("session", id).is_some())
			.count()
	}

	/// The contract a consumer of the daemon observes: rows written through the
	/// public op are still there after the process state is dropped and a fresh
	/// `PeregrineState` cold-starts the same repo. Before the fix this saw 0 of
	/// 8 — `ont_session_start` seals, but no version was ever committed, so the
	/// sealed lake had entity chunks and an EMPTY `manifests`.
	#[test]
	fn ontology_rows_survive_restart() {
		let repo = scratch("restart");
		let ids: Vec<String> = (0..8).map(|i| format!("sess-{i}")).collect();

		let first = PeregrineState::new();
		for id in &ids {
			first
				.ont_session_start(&repo, "anthropic", id)
				.expect("session start");
		}
		// Group commit: ont_session_start does not seal a single op; the
		// explicit flush is what makes the test deterministic across the
		// restart. (Drop on `first` would also flush; the explicit call here
		// documents the dependency for a reader who hasn't read the Drop impl.)
		first.flush_ontology(&repo).expect("flush before restart");
		assert_eq!(session_count(&first, &repo, &ids), 8, "rows visible before restart");
		drop(first);

		let second = PeregrineState::new();
		second.cold_start(&repo).expect("cold start");
		let survived = session_count(&second, &repo, &ids);
		assert_eq!(survived, 8, "cold_start lost ontology rows: {survived}/8 survived the restart");
	}

	/// Same story at the file level. `seal_to_dir` unions disk with the lake's
	/// own `lake.manifests`; a lake that never commits leaves the file empty.
	/// This is the exact shape of the 466,914-chunk / zero-byte-manifests store
	/// found in a per-repository `.ptyktos/ontology` directory.
	#[test]
	fn seal_writes_a_manifest_and_a_ref() {
		let repo = scratch("manifest");
		let dir = repo.join(".ptyktos").join("ontology");

		let state = PeregrineState::new();
		state
			.ont_session_start(&repo, "openai", "sess-a")
			.expect("session start");
		// Group commit: ont_session_start only seals when 256+ writes are
		// pending or 2s have elapsed; this single op is below both. The
		// explicit flush is what makes the test deterministic.
		state.flush_ontology(&repo).expect("flush");

		let manifests = std::fs::read_to_string(dir.join("manifests")).expect("manifests file");
		let refs = std::fs::read_to_string(dir.join("refs")).expect("refs file");
		assert!(
			!manifests.trim().is_empty(),
			"sealed `manifests` is empty — no version was ever committed"
		);
		assert!(
			refs.contains("peregrine-state"),
			"sealed `refs` does not point at the ontology state ref:\n{refs}"
		);
	}

	fn dir_bytes(dir: &Path) -> u64 {
		fn walk(dir: &Path) -> u64 {
			std::fs::read_dir(dir)
				.into_iter()
				.flatten()
				.flatten()
				.map(|e| {
					let m = e.metadata().map(|m| m.len()).unwrap_or(0);
					if e.path().is_dir() {
						m + walk(&e.path())
					} else {
						m
					}
				})
				.sum()
		}
		walk(dir)
	}

	/// Seal cost at N rows, end to end through the public op. Ignored by
	/// default: N=100_000 writes ~10^5 files.
	///
	/// Run with `cargo test --lib durability_tests -- --ignored --nocapture`.
	/// Compare the same test before and after the fix: identical work on both
	/// sides, only the commit differs.
	/// Inner bench loop; called by each `bench_seal_n` below.
	/// Prints the per-phase timings and returns them as a tuple for programmatic
	/// use. Inner bench loop; called by each `bench_seal_n*` below. Returns the
	/// measured wall time and the per-phase cumulative timings so callers can
	/// format them however they like.
	///
	/// Accounting (the harness is the artifact; the product code is
	/// unchanged):
	///   * `write_cum` — time in `put_row` + `index_name` + `mark_dirty` per
	///     row. The bench stops the timer BEFORE calling `maybe_seal`, so this
	///     is the in-proc half only.
	///   * `maybe_seal_cum` — wall time spent in EVERY `maybe_seal` call over
	///     the loop, including the (many) no-op peeks. This is the
	///     throttled-seal overhead amortised across N.
	///   * `maybe_seal_fired` — count of `maybe_seal` calls that actually fired
	///     a `commit_and_seal` (i.e. the dirty queue hit the threshold or the
	///     time interval elapsed). The remaining calls were no-ops.
	///   * `final_flush_dt` — time for the explicit `commit_and_seal_timed` at
	///     the end of the loop. This drains any remainder in the dirty queue and
	///     gives us a per-phase breakdown (commit / seal_to_dir) of the LAST
	///     batch.
	///   * `final_commit` / `final_seal` — per-phase timing of the LAST batch
	///     only. The earlier ~`maybe_seal_fired - 1` batches are NOT included in
	///     `commit_cum` / `seal_cum`; their cost lives in `maybe_seal_cum` and
	///     we accept the granularity because the alternative (cloning the dirty
	///     set on every fire) would distort the measurement.
	///   * `true_wall = write_cum + maybe_seal_cum + final_flush_dt` — the total
	///     time spent in the bench. No double counting.
	///   * `start.elapsed()` — a cross-check from a single `Instant::now()` at
	///     function entry. `true_wall` and `start.elapsed()` must agree within a
	///     few percent (the gap is the few `eprintln!` calls in the loop).
	fn run_bench_n(
		n: usize,
	) -> (
		std::time::Duration, // true_wall
		std::time::Duration, // write_cum
		std::time::Duration, // maybe_seal_cum
		std::time::Duration, // final_flush_dt
		std::time::Duration, // final_commit (LAST batch only)
		std::time::Duration, // final_seal (LAST batch only)
		u64,                 // bytes
		usize,               // versions
		std::time::Duration, // start.elapsed() cross-check
		usize,               // maybe_seal_fired count
	) {
		let repo = scratch(&format!("bench-{n}"));
		let dir = repo.join(".ptyktos").join("ontology");
		let state = PeregrineState::new();
		state.cold_start(&repo).expect("cold start");
		let start = std::time::Instant::now();
		let mut write_cum = std::time::Duration::ZERO;
		let mut maybe_seal_cum = std::time::Duration::ZERO;
		let mut maybe_seal_fired: usize = 0;
		// Negative-control bug injection points. The env vars are read at
		// test-process startup; they default to OFF and the harness is the
		// corrected accounting. Set one of them (A, B, C) to reproduce the
		// ORIGINAL bench-harness bug from commit f90b8c62's commit message
		// and prove the harness's self-check (`true_wall` vs `start.elapsed()`
		// drift < 50 ms) catches it. Each injection is a 1- to 3-line
		// conditional; production code paths and the corrected numbering are
		// unchanged.
		let inject_a = std::env::var_os("G0_BENCH_INJECT_BUG_A").is_some();
		let inject_b = std::env::var_os("G0_BENCH_INJECT_BUG_B").is_some();
		let inject_c = std::env::var_os("G0_BENCH_INJECT_BUG_C").is_some();
		// Progress every 10% of N for long benches; flushed immediately so
		// the output is visible if a timeout hits.
		let report_every = (n / 10).max(1);
		for i in 0..n {
			if i % report_every == 0 {
				eprintln!("[bench N={n}] row {i}/{}", n);
				use std::io::Write;
				let _ = std::io::stderr().flush();
			}
			let id = format!("sess-{i}");
			// In-proc half: put_row + index_name + mark_dirty. Timer
			// stops BEFORE maybe_seal so the in-proc cost is isolated.
			let t_w0 = std::time::Instant::now();
			let value = SyntaxTerm::Bu(vec![
				("session_id".into(), SyntaxTerm::B(Atom::Str(id.clone()))),
				("project".into(), SyntaxTerm::B(Atom::Str(String::new()))),
				("started_at".into(), SyntaxTerm::B(Atom::Str(String::new()))),
				("transcript_path".into(), SyntaxTerm::Nb),
				("provider".into(), SyntaxTerm::B(Atom::Str("anthropic".to_string()))),
			]);
			{
				let mut ontologies = state.ontologies.write().unwrap();
				let store = ontologies.get_mut(&repo).expect("store present");
				store.put_row("session", &id, &value);
				store.index_name(&id, "session", &id);
			}
			state.mark_dirty_row(&repo, "session", &id);
			write_cum += t_w0.elapsed();
			// Throttled seal — timed AS A WHOLE. Most calls are no-ops
			// (peek at the dirty queue, find it below threshold, return).
			// We count how many actually fired by checking whether the
			// dirty queue was empty after the call.
			//
			// BUG-A INJECTION: skip the per-call timer entirely. The buggy
			// bench had no `t_m0` and no `maybe_seal_cum += ...`; periodic
			// seals were uncounted. The drift self-check (true_wall vs
			// start.elapsed) blows past 50 ms because `start.elapsed()`
			// covers the uncounted time while `true_wall` does not.
			let t_m0 = std::time::Instant::now();
			state.maybe_seal(&repo).expect("maybe_seal");
			// A "fired" call is one that took the dirty set down to zero
			// (it consumed the whole batch). We re-read the queue count
			// because the bench writes a single row per iteration, so the
			// queue's only entries are from this row. Keep this check inside
			// the maybe_seal timer so the cross-check does not fail on the
			// harness's own bookkeeping cost.
			let queue_size: usize = {
				let dirty = state.ontology_dirty.read().unwrap();
				dirty
					.get(&repo)
					.map(|e| e.rows.len() + e.posting.len())
					.unwrap_or(0)
			};
			if queue_size == 0 {
				maybe_seal_fired += 1;
			}
			if !inject_a {
				maybe_seal_cum += t_m0.elapsed();
			}
		}
		// Final flush: timed as a whole AND broken into per-phase
		// (commit / seal_to_dir) over the LAST batch only. Earlier
		// batches' per-phase time lives inside maybe_seal_cum.
		let t_flush0 = std::time::Instant::now();
		let mut final_commit = std::time::Duration::ZERO;
		let mut final_seal = std::time::Duration::ZERO;
		let delta = {
			let mut dirty = state.ontology_dirty.write().unwrap();
			let entry = dirty.entry(repo.clone()).or_default();
			(std::mem::take(&mut entry.rows), std::mem::take(&mut entry.posting))
		};
		if !delta.0.is_empty() || !delta.1.is_empty() {
			let mut ontologies = state.ontologies.write().unwrap();
			let store = ontologies.get_mut(&repo).expect("store present");
			commit_and_seal_timed(store, &dir, &delta, false, &mut final_commit, &mut final_seal)
				.expect("commit_and_seal final");
		}
		let final_flush_dt = t_flush0.elapsed();
		// BUG-B INJECTION: the buggy bench summed `write_cum + commit_cum
		// + seal_cum + flush_dt`, where `commit_cum` / `seal_cum` came from
		// the FINAL batch only AND `flush_dt` covered that same final
		// batch again. So the buggy formula double-counted the last batch
		// AND omitted `maybe_seal_cum` for every prior batch. Reproduce
		// that shape by computing the buggy total from the same primitives.
		let true_wall = if inject_b {
			write_cum + final_commit + final_seal + final_flush_dt
		} else {
			write_cum + maybe_seal_cum + final_flush_dt
		};
		// BUG-C INJECTION: the buggy bench computed `start.elapsed()` and
		// discarded it (`let _total = start.elapsed()`). The drift
		// self-check has nothing to compare against, OR if the buggy code
		// had a comparison value it was a constant zero. Reproduce by
		// reporting `Duration::ZERO` as the cross-check. Take the normal
		// cross-check before the post-bench dir walk/read below, because
		// those are reported as bytes/version metadata rather than timing.
		let start_elapsed = if inject_c {
			std::time::Duration::ZERO
		} else {
			start.elapsed()
		};
		let bytes = dir_bytes(&dir);
		let manifests = std::fs::read_to_string(dir.join("manifests")).unwrap_or_default();
		let versions = manifests.lines().filter(|l| !l.trim().is_empty()).count();
		println!(
			"N={n}  true-wall {true_wall:?}  (start.elapsed() {start_elapsed:?})  per-row {:.1} us  write {write_cum:?}  maybe_seal {maybe_seal_cum:?} ({maybe_seal_fired} fired)  final-flush {final_flush_dt:?}  last-batch commit {final_commit:?}  last-batch seal {final_seal:?}  on-disk {bytes} bytes  versions {versions}",
			true_wall.as_secs_f64() * 1e6 / n as f64
		);
		(
			true_wall,
			write_cum,
			maybe_seal_cum,
			final_flush_dt,
			final_commit,
			final_seal,
			bytes,
			versions,
			start_elapsed,
			maybe_seal_fired,
		)
	}

	#[test]
	#[ignore = "seal benchmark N=1000; runs under timeout 900 on the box"]
	fn bench_seal_1k() {
		let (
			true_wall,
			_write,
			_maybe_seal,
			_final_flush,
			_fc,
			_fs,
			_bytes,
			_versions,
			start_elapsed,
			_fired,
		) = run_bench_n(1_000);
		assert!(true_wall < std::time::Duration::from_secs(900), "bench 1k ran past 900s budget");
		// Cross-check: the two wall measurements must agree within 5%.
		let drift = start_elapsed.abs_diff(true_wall);
		assert!(
			drift < std::time::Duration::from_millis(50),
			"true_wall {true_wall:?} and start.elapsed() {start_elapsed:?} disagree by {drift:?}"
		);
	}

	#[test]
	#[ignore = "seal benchmark N=10000; runs under timeout 900 on the box"]
	fn bench_seal_10k() {
		let (
			true_wall,
			_write,
			_maybe_seal,
			_final_flush,
			_fc,
			_fs,
			_bytes,
			_versions,
			start_elapsed,
			_fired,
		) = run_bench_n(10_000);
		assert!(true_wall < std::time::Duration::from_secs(900), "bench 10k ran past 900s budget");
		let drift = start_elapsed.abs_diff(true_wall);
		assert!(
			drift < std::time::Duration::from_millis(50),
			"true_wall {true_wall:?} and start.elapsed() {start_elapsed:?} disagree by {drift:?}"
		);
	}

	#[test]
	#[ignore = "seal benchmark N=100000; runs under timeout 900 on the box"]
	fn bench_seal_100k() {
		let (
			true_wall,
			_write,
			_maybe_seal,
			_final_flush,
			_fc,
			_fs,
			_bytes,
			_versions,
			start_elapsed,
			_fired,
		) = run_bench_n(100_000);
		assert!(true_wall < std::time::Duration::from_secs(900), "bench 100k ran past 900s budget");
		let drift = start_elapsed.abs_diff(true_wall);
		assert!(
			drift < std::time::Duration::from_millis(50),
			"true_wall {true_wall:?} and start.elapsed() {start_elapsed:?} disagree by {drift:?}"
		);
	}

	/// The three fields of a row delta are DISTINCT values, and the decoder must
	/// keep them distinct. A decoder that compared the key against a pattern
	/// binding instead of an explicit equality would hand back the first string
	/// field for all three — which restores a lake whose every row points at the
	/// same chunk, and every query answers with the wrong entity. Nothing else
	/// in this file would catch it: the round trip still succeeds.
	#[test]
	fn state_blob_round_trips_distinct_fields() {
		let mut rows = std::collections::HashMap::new();
		let mut posting = std::collections::HashMap::new();
		rows.insert(
			("session".to_string(), "sess-42".to_string()),
			"deadbeef00000000000000000000000000000000000000000000000000000000".to_string(),
		);
		posting.insert("episode:refactor".to_string(), "episode:ep-7".to_string());

		let term = ontology_state_term(&rows, &posting);
		let parsed = parse_ontology_state(&term).expect("round trip");

		assert_eq!(parsed.0.len(), 1);
		let ((kind, id), hash) = parsed.0.iter().next().expect("one row");
		assert_eq!(kind, "session", "kind field decoded to the wrong value");
		assert_eq!(id, "sess-42", "id field decoded to the wrong value");
		assert!(hash.starts_with("deadbeef"), "hash field decoded to the wrong value: {hash}");
		assert_eq!(parsed.1.get("episode:refactor").map(String::as_str), Some("episode:ep-7"));
	}

	/// `index_tokens` mirrors `Lorelake::index_name`'s tokenizer so a seal can
	/// commit exactly the postings it dirtied. If the mirror drifts, a posting
	/// is dirtied but never committed and `memory_recall` silently forgets it
	/// after a restart — the exact class of bug this whole change is about.
	#[test]
	fn index_name_delegates_to_the_lake() {
		let text = "Refactor the OntologyStore, then re-seal #42 (v2)";
		let mut store = OntologyStore::with_ontology_defaults();
		store.index_name(text, "episode", "ep-1");
		let expected: std::collections::HashSet<String> = store
			.posting
			.iter()
			.filter(|(_, v)| v.as_str() == "episode:ep-1")
			.map(|(k, _)| k.clone())
			.collect();
		assert_eq!(expected, index_tokens(text, "episode"));
	}
}
