//! `DocsStore` — local persistence for doc snapshots and the processed-command
//! ledger (ARCHITECTURE §2 command plane: entries are marked processed BEFORE
//! execution so a crash can never double-execute a command).
//!
//! Storage is SWAPPABLE (owner decision 2026-11-30: postgres — iotadb's PG wire
//! — / sqlite / iotadb-embedded; nothing is ever bundled). This file owns the
//! public API — unchanged since PR #91, so peregrine-client's `LiveBackend`,
//! the engine's `DocHost`, the doc registry and the examples compile unchanged
//! — and delegates every operation through the [`StoreBackend`] seam:
//!
//! * `storage-pg` (DEFAULT feature): [`crate::backend_pg::PgBackend`] —
//!   Postgres-wire SQL through `tokio-postgres`, pointed at a real Postgres or
//!   (once its extended-query protocol and transactions land) iotadb's
//!   `pg_serve`. The connection URL comes from `PEREGRINE_STORE_URL` (default
//!   `postgres://peregrine:peregrine@127.0.0.1:5432/peregrine`).
//! * `storage-sqlite` (opt-in): [`crate::backend_sqlite::SqliteBackend`] — the
//!   original rusqlite implementation against the SYSTEM libsqlite3; the
//!   bundled amalgamation is gone for good. This feature takes precedence when
//!   both are enabled.
//!
//! Both backends implement exactly the same semantics; see each module's doc
//! for the mapping from the original `docs.sqlite3` schema.

#[cfg(feature = "storage-sqlite")]
use std::sync::MutexGuard;
use std::{
	collections::HashSet,
	path::Path,
	sync::{Arc, Mutex, PoisonError},
};

#[cfg(not(any(feature = "storage-pg", feature = "storage-sqlite")))]
compile_error!(
	"peregrine-sync: no storage backend feature enabled — enable `storage-pg` \
     (default; Postgres wire) or `storage-sqlite` (system libsqlite3)"
);

/// Errors surfaced by [`DocsStore`].
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
	#[cfg(feature = "storage-sqlite")]
	#[error("sqlite: {0}")]
	Sqlite(#[from] rusqlite::Error),
	#[cfg(feature = "storage-pg")]
	#[error("postgres: {0}")]
	Pg(#[from] tokio_postgres::Error),
	#[error("io: {0}")]
	Io(#[from] std::io::Error),
	#[error("store: {0}")]
	Other(String),
}

/// Synchronous command/doc callbacks still need commit-before-send semantics.
/// Relinquish a multithread runtime's core BEFORE either the store or its mutex
/// can block; moving only the snapshot writer leaves these contenders fatal.
pub(crate) fn store_blocking<T>(f: impl FnOnce() -> T) -> T {
	if tokio::runtime::Handle::try_current()
		.is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
	{
		tokio::task::block_in_place(f)
	} else {
		f()
	}
}

/// The swappable-storage seam. Sized exactly to `DocsStore`'s public API (each
/// method maps one public call; the transaction/unit-of-work cut of the
/// original SQLite implementation is noted per method). A new backend —
/// postgres-embedded iotadb, say — lands as another impl of this trait and a
/// new arm in [`DocsStore::open`]; no caller changes.
pub(crate) trait StoreBackend: Send + Sync {
	/// Typed downcast for the sqlite-only failure-injection test accessors.
	#[cfg(feature = "storage-sqlite")]
	// Only the cfg(test) accessors call it; a plain `cargo check` of the
	// lib sees no caller.
	#[cfg_attr(not(test), allow(dead_code))]
	fn as_any(&self) -> &dyn std::any::Any;

	// ── chat outbox (the doc IS the outbox) ──
	/// Stable-ID insert; a crash-after-ACK replay is idempotent.
	fn enqueue_chat_update(
		&self,
		doc_id: &str,
		batch_id: &str,
		bytes: &[u8],
	) -> Result<(), StoreError>;
	/// Ordered by arrival; may copy payloads.
	fn pending_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError>;
	/// Admission/lifetime check without materializing payloads.
	fn has_pending_chat_updates(&self, doc_id: &str) -> Result<bool, StoreError>;
	fn reject_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError>;
	fn rejected_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError>;
	fn acknowledge_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError>;
	fn chat_outbox_initialized(&self, doc_id: &str) -> Result<bool, StoreError>;
	/// The initialize-once marker and the complete replay obligation commit
	/// together (one transaction in the SQLite backend).
	fn initialize_chat_outbox(&self, doc_id: &str, updates: &[Vec<u8>]) -> Result<(), StoreError>;
	/// Durable replay obligation after an outbox write failed: the marker is
	/// cleared atomically with those operations becoming durable in a snapshot.
	fn clear_outbox_initialized(&self, doc_id: &str) -> Result<(), StoreError>;

	// ── snapshots (bytes + chat2 cursor + epoch ride ONE row, one commit) ──
	fn load_snapshot(&self, doc_id: &str) -> Result<Option<Vec<u8>>, StoreError>;
	/// Upsert; `verified` distinguishes [`DocsStore::save_snapshot_with_cursor`]
	/// from [`DocsStore::save_verified_snapshot_with_cursor`].
	fn save_snapshot(&self, doc_id: &str, bytes: &[u8]) -> Result<(), StoreError>;
	fn save_snapshot_with_cursor(
		&self,
		doc_id: &str,
		bytes: &[u8],
		cursor: u64,
		epoch: u32,
		verified: bool,
	) -> Result<(), StoreError>;
	fn snapshot_cursor(&self, doc_id: &str) -> Result<u64, StoreError>;
	fn snapshot_cursor_verified(&self, doc_id: &str) -> Result<bool, StoreError>;
	/// Snapshot + cursor + epoch in one read; pre-chat2 rows read as `(b, 0,
	/// 0)`.
	fn load_snapshot_with_cursor(
		&self,
		doc_id: &str,
	) -> Result<Option<(Vec<u8>, u64, u32)>, StoreError>;
	fn snapshot_epoch(&self, doc_id: &str) -> Result<u32, StoreError>;
	/// Destructive schema breaks: the doc's snapshot, outbox, jobs and
	/// initialize marker all go, in one transaction.
	fn delete_snapshot(&self, doc_id: &str) -> Result<(), StoreError>;
	/// Presence only, no blob read.
	fn has_snapshot(&self, doc_id: &str) -> Result<bool, StoreError>;

	// ── processed-command ledger (mark BEFORE execute) ──
	fn processed_commands(&self) -> Result<Vec<(String, i64)>, StoreError>;
	/// Merge foreign claims; existing claims win; returns newly inserted count.
	fn import_processed_commands(&self, rows: &[(String, i64)]) -> Result<usize, StoreError>;
	fn is_processed(&self, command_id: &str) -> Result<bool, StoreError>;
	/// Claim once: `true` only for the caller that inserted the claim.
	fn mark_processed(&self, command_id: &str) -> Result<bool, StoreError>;

	// ── durable sync-work discovery (sync_jobs.rs) ──
	fn sync_work_counts(&self) -> Result<(u64, u64), StoreError>;
	/// Bump the clock and stamp the job with the new version; cursor resets.
	fn schedule_sync_job(&self, doc: &str, kind: &str) -> Result<(), StoreError>;
	fn reconciliation_progress(&self) -> Result<Option<(i64, String)>, StoreError>;
	/// Fenced page accept: only the current reconcile version may advance the
	/// durable scan cursor; conditional completion cannot erase a newer wakeup.
	fn reconcile_page(&self, version: i64, ids: &[String]) -> Result<(), StoreError>;
	fn sync_job_version(&self, doc: &str, kind: &str) -> Result<Option<i64>, StoreError>;
	/// Version-fenced completion.
	fn complete_sync_job(&self, doc: &str, kind: &str, version: i64) -> Result<(), StoreError>;
	fn pending_sync_jobs(
		&self,
		kind: &str,
		after: &str,
		limit: usize,
	) -> Result<Vec<String>, StoreError>;
	fn pending_sync_docs(&self, after: &str, limit: usize) -> Result<Vec<String>, StoreError>;
}

/// The local doc-snapshot / outbox / command-ledger store. Holds warm-open doc
/// snapshots (the DO room is authoritative; these make cold starts instant and
/// offline restarts possible) and the command ledger that gives command
/// execution mark-BEFORE-execute idempotence. The backend behind it is chosen
/// at compile time; see the module docs.
pub struct DocsStore {
	backend:             Box<dyn StoreBackend>,
	/// Docs whose outbox INSERT failed since the last successful snapshot:
	/// the next snapshot write must clear the initialize marker so the doc
	/// keeps a durable replay obligation.
	failed_publications: Arc<Mutex<HashSet<String>>>,
	/// Snapshot jobs wait here asynchronously before entering the blocking pool.
	pub snapshot_writer: Arc<tokio::sync::Mutex<()>>,
}

impl DocsStore {
	/// Open (creating the data directory and the backend's schema as needed).
	/// With `storage-sqlite` enabled this is `{data_dir}/docs.sqlite3`; the
	/// default PG backend keeps per-store namespacing derived from the data
	/// directory path so tests and multi-profile use stay isolated.
	pub fn open(data_dir: impl AsRef<Path>) -> Result<Self, StoreError> {
		let data_dir = data_dir.as_ref();
		std::fs::create_dir_all(data_dir)?;
		let backend: Box<dyn StoreBackend> = if cfg!(feature = "storage-sqlite") {
			#[cfg(feature = "storage-sqlite")]
			{
				Box::new(crate::backend_sqlite::SqliteBackend::open(data_dir)?)
			}
			#[cfg(not(feature = "storage-sqlite"))]
			unreachable!("storage-sqlite selected by cfg! but not compiled")
		} else {
			#[cfg(feature = "storage-pg")]
			{
				Box::new(crate::backend_pg::PgBackend::open(data_dir)?)
			}
			#[cfg(not(feature = "storage-pg"))]
			panic!(
				"storage-pg is the default backend but was not compiled — \
                 rebuild with default features or enable storage-sqlite"
			)
		};
		Ok(Self {
			backend,
			failed_publications: Arc::new(Mutex::new(HashSet::new())),
			snapshot_writer: Arc::new(tokio::sync::Mutex::new(())),
		})
	}

	/// Insert before sending. Stable IDs make crash-after-ACK replay idempotent.
	pub fn enqueue_chat_update(
		&self,
		doc_id: &str,
		batch_id: &str,
		bytes: &[u8],
	) -> Result<(), StoreError> {
		store_blocking(|| {
			let result = self.backend.enqueue_chat_update(doc_id, batch_id, bytes);
			if result.is_err() {
				self
					.failed_publications
					.lock()
					.unwrap_or_else(PoisonError::into_inner)
					.insert(doc_id.to_string());
			}
			result
		})
	}

	pub fn pending_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
		store_blocking(|| self.backend.pending_chat_updates(doc_id))
	}

	/// Admission/lifetime checks must not copy the pending payloads.
	pub fn has_pending_chat_updates(&self, doc_id: &str) -> Result<bool, StoreError> {
		store_blocking(|| self.backend.has_pending_chat_updates(doc_id))
	}

	pub fn reject_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError> {
		store_blocking(|| self.backend.reject_chat_update(doc_id, batch_id))
	}

	pub fn rejected_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
		store_blocking(|| self.backend.rejected_chat_updates(doc_id))
	}

	pub fn acknowledge_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError> {
		store_blocking(|| self.backend.acknowledge_chat_update(doc_id, batch_id))
	}

	pub fn chat_outbox_initialized(&self, doc_id: &str) -> Result<bool, StoreError> {
		store_blocking(|| self.backend.chat_outbox_initialized(doc_id))
	}

	/// Upgrade legacy snapshots (including orphaned local history) once. The
	/// marker and complete replay obligation commit together; never reset
	/// cursors.
	pub fn initialize_chat_outbox(
		&self,
		doc_id: &str,
		updates: &[Vec<u8>],
	) -> Result<(), StoreError> {
		store_blocking(|| self.backend.initialize_chat_outbox(doc_id, updates))
	}

	/// Latest saved snapshot for `doc_id`, if any.
	pub fn load_snapshot(&self, doc_id: &str) -> Result<Option<Vec<u8>>, StoreError> {
		store_blocking(|| self.backend.load_snapshot(doc_id))
	}

	/// Save (upsert) the snapshot for `doc_id`.
	pub fn save_snapshot(&self, doc_id: &str, bytes: &[u8]) -> Result<(), StoreError> {
		store_blocking(|| {
			let out = self.backend.save_snapshot(doc_id, bytes);
			self.invalidate_failed_publication(doc_id, out)
		})
	}

	/// Save the snapshot together with its chat2 room cursor and doc epoch —
	/// ONE commit, so bytes and cursor can never disagree (the C2 rule;
	/// a divergent pair is exactly the restored-backup redownload bug).
	pub fn save_snapshot_with_cursor(
		&self,
		doc_id: &str,
		bytes: &[u8],
		cursor: u64,
		epoch: u32,
	) -> Result<(), StoreError> {
		store_blocking(|| {
			let out = self
				.backend
				.save_snapshot_with_cursor(doc_id, bytes, cursor, epoch, false);
			self.invalidate_failed_publication(doc_id, out)
		})
	}

	pub fn save_verified_snapshot_with_cursor(
		&self,
		doc_id: &str,
		bytes: &[u8],
		cursor: u64,
		epoch: u32,
	) -> Result<(), StoreError> {
		store_blocking(|| {
			let out = self
				.backend
				.save_snapshot_with_cursor(doc_id, bytes, cursor, epoch, true);
			self.invalidate_failed_publication(doc_id, out)
		})
	}

	pub fn snapshot_cursor(&self, doc_id: &str) -> Result<u64, StoreError> {
		store_blocking(|| self.backend.snapshot_cursor(doc_id))
	}

	pub fn snapshot_cursor_verified(&self, doc_id: &str) -> Result<bool, StoreError> {
		store_blocking(|| self.backend.snapshot_cursor_verified(doc_id))
	}

	/// Snapshot + chat2 cursor + epoch. Pre-migration rows (or rows written
	/// by [`Self::save_snapshot`]) read back as `(bytes, 0, 0)`.
	pub fn load_snapshot_with_cursor(
		&self,
		doc_id: &str,
	) -> Result<Option<(Vec<u8>, u64, u32)>, StoreError> {
		store_blocking(|| self.backend.load_snapshot_with_cursor(doc_id))
	}

	/// Read admission metadata without fetching or decoding the snapshot blob.
	pub fn snapshot_epoch(&self, doc_id: &str) -> Result<u32, StoreError> {
		store_blocking(|| self.backend.snapshot_epoch(doc_id))
	}

	/// Delete the doc's rows (destructive schema breaks: the legacy
	/// `workspace` row is dropped on open). Missing rows are a no-op.
	pub fn delete_snapshot(&self, doc_id: &str) -> Result<(), StoreError> {
		store_blocking(|| self.backend.delete_snapshot(doc_id))
	}

	/// Whether a snapshot row exists for `doc_id` — presence only, no blob read.
	pub fn has_snapshot(&self, doc_id: &str) -> Result<bool, StoreError> {
		store_blocking(|| self.backend.has_snapshot(doc_id))
	}

	/// The full command ledger — profile-import reads the source's claims so
	/// imported pending commands can never re-execute under the new profile.
	pub fn processed_commands(&self) -> Result<Vec<(String, i64)>, StoreError> {
		store_blocking(|| self.backend.processed_commands())
	}

	/// Merge foreign ledger claims (profile import). Existing claims win;
	/// returns how many rows were newly inserted.
	pub fn import_processed_commands(&self, rows: &[(String, i64)]) -> Result<usize, StoreError> {
		store_blocking(|| self.backend.import_processed_commands(rows))
	}

	/// Whether `command_id` has already been claimed for execution.
	pub fn is_processed(&self, command_id: &str) -> Result<bool, StoreError> {
		store_blocking(|| self.backend.is_processed(command_id))
	}

	/// Claim `command_id` for execution — call BEFORE executing (ledger rule:
	/// a crash mid-execution must never re-run the command). Returns `true`
	/// if this call claimed it, `false` if it was already processed.
	pub fn mark_processed(&self, command_id: &str) -> Result<bool, StoreError> {
		store_blocking(|| self.backend.mark_processed(command_id))
	}

	// Every snapshot path, including ACK/cursor persistence, must retain a
	// replay obligation for operations whose outbox write failed. Clear the
	// initialize marker after those operations become durable in a snapshot.
	fn invalidate_failed_publication(
		&self,
		doc_id: &str,
		out: Result<(), StoreError>,
	) -> Result<(), StoreError> {
		out?;
		if self
			.failed_publications
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.remove(doc_id)
		{
			self.backend.clear_outbox_initialized(doc_id)?;
		}
		Ok(())
	}

	pub(crate) fn backend(&self) -> &dyn StoreBackend {
		self.backend.as_ref()
	}

	#[cfg(feature = "storage-sqlite")]
	// Test-only accessor (see the failure-injection tests and
	// doc_host.rs); unused in a plain lib build.
	#[cfg_attr(not(test), allow(dead_code))]
	pub(crate) fn conn(&self) -> MutexGuard<'_, rusqlite::Connection> {
		// Downcast is safe: with `storage-sqlite` the backend is always the
		// sqlite one and it owns exactly one connection.
		let any = self.backend.as_any();
		any.downcast_ref::<crate::backend_sqlite::SqliteBackend>()
			.expect("storage-sqlite backend type")
			.conn()
	}
}

pub(crate) fn now_ms() -> i64 {
	std::time::SystemTime::now()
		.duration_since(std::time::UNIX_EPOCH)
		.map(|d| d.as_millis() as i64)
		// A clock before the epoch is broken but the ledger ordering still is;
		// clamp like the original `unwrap_or(0)` did.
		.unwrap_or(0)
}

/// Test support shared by this crate's unit tests and the `sync_jobs` tests.
#[cfg(test)]
pub(crate) mod test_support {
	use std::sync::LazyLock;

	use super::*;

	/// One cached, honest probe: can a real store be opened with the compiled
	/// backend? The sqlite backend always answers yes (a temp file). The
	/// default PG backend needs a live server (`PEREGRINE_STORE_URL`, else the
	/// development URL) — when none is running, tests that need a store SKIP
	/// with a message. No test ever fakes a database.
	static BACKEND_AVAILABLE: LazyLock<bool> = LazyLock::new(|| {
		let dir = tempfile::tempdir().expect("tempdir for the backend probe");
		match DocsStore::open(dir.path()) {
			Ok(_) => true,
			#[cfg(feature = "storage-pg")]
			Err(StoreError::Pg(e)) => {
				eprintln!(
					"peregrine-sync tests: no postgres server reachable \
                     (PEREGRINE_STORE_URL or the default dev URL): {e} — \
                     live-backend tests SKIPPED"
				);
				false
			},
			Err(e) => panic!("test backend failed to open: {e}"),
		}
	});

	pub(crate) fn backend_available() -> bool {
		*BACKEND_AVAILABLE
	}
}

#[cfg(test)]
mod tests {
	use test_support::backend_available;

	use super::*;

	#[test]
	fn verified_cursor_marker_tracks_atomic_snapshot_writes() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		let store = DocsStore::open(dir.path()).unwrap();
		store
			.save_snapshot_with_cursor("chat", b"old", 69000, 2)
			.unwrap();
		assert!(!store.snapshot_cursor_verified("chat").unwrap());
		store
			.save_verified_snapshot_with_cursor("chat", b"safe", 69001, 2)
			.unwrap();
		assert!(store.snapshot_cursor_verified("chat").unwrap());
		drop(store);
		let store = DocsStore::open(dir.path()).unwrap();
		assert!(store.snapshot_cursor_verified("chat").unwrap());
		assert_eq!(
			store.load_snapshot_with_cursor("chat").unwrap(),
			Some((b"safe".to_vec(), 69001, 2))
		);
		store
			.save_snapshot_with_cursor("chat", b"replacement", 0, 2)
			.unwrap();
		assert!(
			!store.snapshot_cursor_verified("chat").unwrap(),
			"unverified replacement invalidates trust"
		);
	}

	#[test]
	fn snapshot_roundtrip_and_overwrite() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		let store = DocsStore::open(dir.path()).unwrap();

		assert_eq!(store.load_snapshot("chat-1").unwrap(), None);
		store.save_snapshot("chat-1", b"v1").unwrap();
		assert_eq!(store.load_snapshot("chat-1").unwrap().as_deref(), Some(&b"v1"[..]));
		store.save_snapshot("chat-1", b"v2-longer-bytes").unwrap();
		assert_eq!(store.load_snapshot("chat-1").unwrap().as_deref(), Some(&b"v2-longer-bytes"[..]));
		// Distinct docs do not collide.
		store.save_snapshot("chat-2", b"other").unwrap();
		assert_eq!(store.load_snapshot("chat-1").unwrap().as_deref(), Some(&b"v2-longer-bytes"[..]));
	}

	#[test]
	fn cursor_rides_the_snapshot_row() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		let store = DocsStore::open(dir.path()).unwrap();

		// Plain saves (pre-chat2 path) read back with cursor/epoch 0.
		store.save_snapshot("chat-1", b"v1").unwrap();
		assert_eq!(store.load_snapshot_with_cursor("chat-1").unwrap(), Some((b"v1".to_vec(), 0, 0)));
		// Cursor and bytes land together; a re-save moves both.
		store
			.save_snapshot_with_cursor("chat-1", b"v2", 41, 2)
			.unwrap();
		assert_eq!(store.load_snapshot_with_cursor("chat-1").unwrap(), Some((b"v2".to_vec(), 41, 2)));
		// Plain load still works for cursor-written rows.
		assert_eq!(store.load_snapshot("chat-1").unwrap().as_deref(), Some(&b"v2"[..]));
		// A plain save (legacy caller) clears nothing — cursor persists…
		store.save_snapshot("chat-1", b"v3").unwrap();
		let (bytes, cursor, epoch) = store.load_snapshot_with_cursor("chat-1").unwrap().unwrap();
		assert_eq!((bytes.as_slice(), cursor, epoch), (&b"v3"[..], 41, 2));
	}

	#[test]
	fn processed_ledger_claims_exactly_once() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		let store = DocsStore::open(dir.path()).unwrap();

		assert!(!store.is_processed("cmd-1").unwrap());
		assert!(store.mark_processed("cmd-1").unwrap(), "first mark claims");
		assert!(store.is_processed("cmd-1").unwrap());
		assert!(!store.mark_processed("cmd-1").unwrap(), "second mark must not re-claim");
	}

	#[test]
	fn reopen_preserves_data_and_migrations_are_idempotent() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		{
			let store = DocsStore::open(dir.path()).unwrap();
			store.save_snapshot("chat-1", b"persisted").unwrap();
			store.mark_processed("cmd-1").unwrap();
		}
		let store = DocsStore::open(dir.path()).unwrap(); // re-runs migrate()
		assert_eq!(store.load_snapshot("chat-1").unwrap().as_deref(), Some(&b"persisted"[..]));
		assert!(store.is_processed("cmd-1").unwrap());
		assert!(!store.mark_processed("cmd-1").unwrap());
	}
}

#[cfg(test)]
mod publication_tests {
	use test_support::backend_available;

	use super::*;
	#[test]
	fn outbox_survives_restart_initializes_once_and_preserves_cursor() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		let original;
		{
			let store = DocsStore::open(dir.path()).unwrap();
			store
				.save_snapshot_with_cursor("chat", b"snapshot", 40229, 2)
				.unwrap();
			store
				.initialize_chat_outbox("chat", &[b"legacy-tail".to_vec()])
				.unwrap();
			original = store.pending_chat_updates("chat").unwrap();
			store
				.enqueue_chat_update("chat", "stable-id", b"new-turn")
				.unwrap();
			store
				.enqueue_chat_update("chat", "stable-id", b"new-turn")
				.unwrap();
		}
		let store = DocsStore::open(dir.path()).unwrap();
		store
			.initialize_chat_outbox("chat", &[b"must-not-reseed".to_vec()])
			.unwrap();
		let pending = store.pending_chat_updates("chat").unwrap();
		assert_eq!(pending.len(), 2);
		assert_eq!(pending[0], original[0]);
		assert_eq!(pending[1], ("stable-id".into(), b"new-turn".to_vec()));
		assert_eq!(
			store.load_snapshot_with_cursor("chat").unwrap().unwrap(),
			(b"snapshot".to_vec(), 40229, 2)
		);
		store
			.acknowledge_chat_update("other-chat", "stable-id")
			.unwrap();
		assert_eq!(store.pending_chat_updates("chat").unwrap().len(), 2);
		store.acknowledge_chat_update("chat", "stable-id").unwrap();
		assert_eq!(store.pending_chat_updates("chat").unwrap(), original);
		store.delete_snapshot("chat").unwrap();
		assert!(store.pending_chat_updates("chat").unwrap().is_empty());
		assert!(!store.chat_outbox_initialized("chat").unwrap());
	}
}

// The failure-injection tests below talk to the SQLite backend directly (a raw
// connection + RAISE(FAIL) triggers — the only way to make a write fail below
// the public API), so they only run under the `storage-sqlite` feature.
#[cfg(all(test, feature = "storage-sqlite"))]
mod publication_failure_tests {
	use test_support::backend_available;

	use super::*;
	#[test]
	fn cursor_save_after_failed_outbox_write_keeps_a_durable_replay_obligation() {
		for cursor_save in [false, true] {
			if !backend_available() {
				return;
			}
			let dir = tempfile::tempdir().unwrap();
			let store = DocsStore::open(dir.path()).unwrap();
			store
				.save_snapshot_with_cursor("chat", b"before", 42, 2)
				.unwrap();
			store.initialize_chat_outbox("chat", &[]).unwrap();
			store.conn().execute_batch("CREATE TRIGGER fail_publication BEFORE INSERT ON chat_outbox BEGIN SELECT RAISE(FAIL, 'injected disk failure'); END;").unwrap();
			assert!(
				store
					.enqueue_chat_update("chat", "batch", b"cleanup")
					.is_err()
			);
			if cursor_save {
				store
					.save_snapshot_with_cursor("chat", b"after", 43, 2)
					.unwrap();
			} else {
				store.save_snapshot("chat", b"after").unwrap();
			}
			drop(store);
			let reopened = DocsStore::open(dir.path()).unwrap();
			assert!(!reopened.chat_outbox_initialized("chat").unwrap());
			assert_eq!(
				reopened.load_snapshot_with_cursor("chat").unwrap().unwrap(),
				(b"after".to_vec(), if cursor_save { 43 } else { 42 }, 2)
			);
		}
	}

	#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
	async fn contended_connection_does_not_starve_a_two_worker_runtime() {
		use std::sync::Arc;
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		let store = Arc::new(DocsStore::open(dir.path()).unwrap());
		let holder = store.clone();
		let (locked_tx, locked_rx) = std::sync::mpsc::channel();
		let holding = std::thread::spawn(move || {
			let _connection = holder.conn();
			locked_tx.send(()).unwrap();
			std::thread::sleep(std::time::Duration::from_millis(600));
		});
		locked_rx.recv().unwrap();
		let started = std::time::Instant::now();
		let write = store.clone();
		let a = tokio::spawn(async move {
			write.save_snapshot("whale", &[0; 1024]).unwrap();
		});
		let read = store.clone();
		let b = tokio::spawn(async move {
			read.load_snapshot("registry1").unwrap();
		});
		// Both contenders have a chance to enter the shared connection wait.
		tokio::time::sleep(std::time::Duration::from_millis(30)).await;
		assert!(
			started.elapsed() < std::time::Duration::from_millis(300),
			"SQLite contenders monopolized both runtime workers"
		);
		let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
		let socket = tokio::net::TcpStream::connect(listener.local_addr().unwrap())
			.await
			.unwrap();
		let _accepted = listener.accept().await.unwrap();
		assert!(
			started.elapsed() < std::time::Duration::from_millis(300),
			"network progress waited for SQLite"
		);
		drop(socket);
		a.await.unwrap();
		b.await.unwrap();
		holding.join().unwrap();
	}
}
