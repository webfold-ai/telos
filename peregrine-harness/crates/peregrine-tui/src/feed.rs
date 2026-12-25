//! Following the gate's receipt log without ever writing to it.
//!
//! The file is append-only (`FileReceiptLog` opens it `append`, never
//! truncates, and `sync_data`s each line), so following is a byte offset, not a
//! watcher: on every [`Feed::poll`] we compare the file's length with the bytes
//! already consumed and read forward from the offset. Three cases matter and
//! all three are tested:
//!
//! - **the gate has not started yet** — the path does not exist. Polls return
//!   zero and the view says it is waiting, instead of exiting.
//! - **the writer is mid-append** — a trailing line without its newline. It is
//!   left unread until the newline lands, because half a decision shown as a
//!   decision is worse than one poll's delay.
//! - **the stream on disk changed identity** — the file shrank, so the bytes we
//!   were reading are not the bytes there now. The view reloads from zero
//!   rather than continuing an offset into a stream that no longer exists.
//!
//! Known limit, stated rather than hidden: a *rotation that leaves a file of
//! the same or greater length at the path* is not detected, because the offset
//! is the only identity we carry. `telos-gate` holds its `File` open, so after
//! a rename the new path starts empty (length 0 < offset) and the reload fires.

use std::{
	collections::VecDeque,
	fs::{self, File},
	io::{self, BufRead, BufReader, Seek, SeekFrom},
	path::{Path, PathBuf},
};

use crate::receipt::{self, Entry};

/// How many receipts the view keeps. A gate that has run for a week has more
/// than fits in a terminal's scrollback, and the oldest ones are the least
/// interesting; the count of what fell off is reported so the window is never
/// mistaken for the whole stream.
pub const DEFAULT_LIMIT: usize = 10_000;

pub struct Feed {
	path:    PathBuf,
	limit:   usize,
	/// Bytes of the file already turned into entries. Everything before this is
	/// either in `entries` or has fallen off the ring.
	offset:  u64,
	line_no: u64,
	entries: VecDeque<Entry>,
	/// Entries evicted from the front of the ring.
	dropped: u64,
	waiting: bool,
}

impl Feed {
	pub fn new(path: impl Into<PathBuf>, limit: usize) -> Self {
		Feed {
			path:    path.into(),
			limit:   limit.max(1),
			offset:  0,
			line_no: 0,
			entries: VecDeque::new(),
			dropped: 0,
			waiting: false,
		}
	}

	pub fn path(&self) -> &Path {
		&self.path
	}

	/// The retained window, oldest first.
	pub fn entries(&self) -> &VecDeque<Entry> {
		&self.entries
	}

	/// How many entries fell off the front of the retained window.
	pub fn dropped(&self) -> u64 {
		self.dropped
	}

	/// True while the log file does not exist yet.
	pub fn is_waiting(&self) -> bool {
		self.waiting
	}

	/// Read whatever the writer appended since the last call, and return how
	/// many lines became entries.
	pub fn poll(&mut self) -> io::Result<usize> {
		let len = match fs::metadata(&self.path) {
			Ok(meta) => meta.len(),
			Err(e) if e.kind() == io::ErrorKind::NotFound => {
				self.waiting = true;
				return Ok(0);
			},
			Err(e) => return Err(e),
		};
		self.waiting = false;
		if len < self.offset {
			self.reset();
		}
		let mut file = File::open(&self.path)?;
		if self.offset > 0 {
			file.seek(SeekFrom::Start(self.offset))?;
		}
		let mut reader = BufReader::new(file);
		let mut appended = 0;
		let mut buf = Vec::new();
		loop {
			buf.clear();
			let read = reader.read_until(b'\n', &mut buf)?;
			if read == 0 {
				break;
			}
			if buf.last() != Some(&b'\n') {
				// A partial trailing line: the writer has not finished this
				// append. `offset` is not advanced, so the next poll re-reads the
				// whole line once its newline lands.
				break;
			}
			self.offset += read as u64;
			self.line_no += 1;
			let text = String::from_utf8_lossy(&buf);
			let entry = receipt::read_line(self.line_no, text.trim_end());
			self.push(entry);
			appended += 1;
		}
		Ok(appended)
	}

	fn push(&mut self, entry: Entry) {
		self.entries.push_back(entry);
		while self.entries.len() > self.limit {
			let Some(_) = self.entries.pop_front() else {
				break;
			};
			self.dropped += 1;
		}
	}

	fn reset(&mut self) {
		self.offset = 0;
		self.line_no = 0;
		self.entries.clear();
		self.dropped = 0;
	}
}

#[cfg(test)]
mod tests {
	use std::io::Write;

	use super::*;

	fn receipt_line(decision: &str, tool: &str) -> String {
		serde_json::json!({
			"receipt_id": "6f1b0c9e-3a4d-4f7a-9b71-2c8f0d5e1a10",
			"action_id": "9a7e1d44-5b02-4c8f-8d3e-1f6a2b9c7d55",
			"tenant_id": "3c9f7a12-8e45-4b6d-a0c3-5d1e8f2b4a77",
			"cycle_id": "telos_a1b2c3d4",
			"emitted_at": "2026-11-27T15:09:22.418Z",
			"state_observed": {"tool": tool, "side_effect": "destructive"},
			"alternatives_considered": [],
			"forecast": {"mean": "0", "lower_bound": "0", "upper_bound": "0"},
			"rule_versions": {},
			"cedar_decision": {"decision": decision, "request_digest": "d", "determining_policies": []},
			"wallet_contract_checks": [],
			"tools_invoked": [],
			"outputs": {"reason": "because", "layer": "cedar"},
			"external_verification": [],
			"accounting_entries": [],
			"next_action": "halt",
			"canonical_hash": "0xabc"
		})
		.to_string()
	}

	fn write_line(path: &Path, line: &str) {
		let mut f = fs::OpenOptions::new()
			.create(true)
			.append(true)
			.open(path)
			.expect("open for append");
		writeln!(f, "{line}").expect("append line");
	}

	/// The steady state: what is already on disk is read at the first poll, and
	/// only what is added afterwards is read at the next one.
	#[test]
	fn reads_the_existing_file_then_only_what_is_appended() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("receipts.jsonl");
		write_line(&path, &receipt_line("ALLOW", "kubectl_get"));
		write_line(&path, &receipt_line("DENY", "argocd_sync"));

		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		assert_eq!(feed.poll().unwrap(), 2);

		// Polling again with no writer progress must not duplicate the stream.
		assert_eq!(feed.poll().unwrap(), 0);
		assert_eq!(feed.entries().len(), 2);

		write_line(&path, &receipt_line("DENY", "helm_rollback"));
		assert_eq!(feed.poll().unwrap(), 1);
		let tools: Vec<&str> = feed
			.entries()
			.iter()
			.map(|e| e.row().map(|r| r.tool.as_str()).unwrap_or(""))
			.collect();
		assert_eq!(tools, ["kubectl_get", "argocd_sync", "helm_rollback"]);
		assert_eq!(feed.entries()[2].line_no, 3);
	}

	/// A half-written line is not a decision: it stays unread until the writer's
	/// newline arrives, then it is read exactly once.
	#[test]
	fn a_partial_trailing_line_waits_for_its_newline() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("receipts.jsonl");
		let full = receipt_line("DENY", "argocd_sync");
		let (head, tail) = full.split_at(full.len() / 2);
		fs::write(&path, head).unwrap();

		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		assert_eq!(feed.poll().unwrap(), 0, "half a line is not a receipt");
		assert!(feed.entries().is_empty());

		let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
		writeln!(f, "{tail}").unwrap();
		assert_eq!(feed.poll().unwrap(), 1);
		let row = feed.entries()[0].row().expect("complete line parses");
		assert_eq!(row.tool, "argocd_sync");
		assert_eq!(feed.entries()[0].line_no, 1, "the line keeps its position");
	}

	/// Opening the view before the gate is a normal workflow: the shell starts
	/// the gate, then the view. A missing file must not be an error and must not
	/// poison the offset for when it appears.
	#[test]
	fn a_missing_file_waits_instead_of_failing() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("not-yet.jsonl");
		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		assert_eq!(feed.poll().unwrap(), 0);
		assert!(feed.is_waiting());

		write_line(&path, &receipt_line("ALLOW", "kubectl_get"));
		assert_eq!(feed.poll().unwrap(), 1);
		assert!(!feed.is_waiting());
		assert_eq!(feed.entries()[0].row().unwrap().tool, "kubectl_get");
	}

	/// A shrunken file is a different stream: the view reloads rather than
	/// continuing an offset past the new end (`len < offset`).
	#[test]
	fn a_truncated_file_reloads_instead_of_reading_past_the_end() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("receipts.jsonl");
		for tool in ["a_one", "a_two", "a_three"] {
			write_line(&path, &receipt_line("ALLOW", tool));
		}
		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		assert_eq!(feed.poll().unwrap(), 3);

		// The operator rotated the log: the writer's inode is elsewhere and a
		// fresh file starts at the path.
		fs::write(&path, format!("{}\n", receipt_line("DENY", "b_one"))).unwrap();
		assert_eq!(feed.poll().unwrap(), 1);
		let tools: Vec<&str> = feed
			.entries()
			.iter()
			.map(|e| e.row().map(|r| r.tool.as_str()).unwrap_or(""))
			.collect();
		assert_eq!(tools, ["b_one"], "the view is the stream on disk, not a mix");
		assert_eq!(feed.entries()[0].line_no, 1);
	}

	/// The retained window is bounded and says how much fell off.
	#[test]
	fn the_window_is_bounded_and_reports_what_it_dropped() {
		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join("receipts.jsonl");
		for i in 0..5 {
			write_line(&path, &receipt_line("ALLOW", &format!("tool_{i}")));
		}
		let mut feed = Feed::new(&path, 2);
		assert_eq!(feed.poll().unwrap(), 5);
		assert_eq!(feed.entries().len(), 2);
		assert_eq!(feed.dropped(), 3);
		let tools: Vec<&str> = feed
			.entries()
			.iter()
			.map(|e| e.row().map(|r| r.tool.as_str()).unwrap_or(""))
			.collect();
		assert_eq!(tools, ["tool_3", "tool_4"], "the newest survive");
	}
}
