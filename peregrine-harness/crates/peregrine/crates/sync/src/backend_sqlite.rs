//! `storage-sqlite` backend — the original `DocsStore` implementation
//! (extracted verbatim from PR #91's `store.rs`), speaking to the SYSTEM
//! libsqlite3 through rusqlite (`bundled` removed at the workspace pin: the
//! SQLite C amalgamation must never be compiled into this workspace again).
//!
//! Semantics preserved exactly: WAL + synchronous NORMAL + 5s busy timeout,
//! the ordered migration list below, and one transaction per unit of work
//! (snapshot+cursor+verified flag; initialize-once marker + replay entries;
//! clock bump + job stamp; fenced page accept).

use std::{
	path::Path,
	sync::{Mutex, PoisonError},
};

use rusqlite::{Connection, OptionalExtension, params};

use crate::store::{StoreBackend, StoreError, now_ms};

/// Ordered, append-only migrations. Each entry runs once inside a transaction;
/// `schema_migrations` records what has been applied.
const MIGRATIONS: &[&str] = &[
	// v1 — snapshots + processed-command ledger
	"CREATE TABLE snapshots (
        doc_id   TEXT PRIMARY KEY,
        bytes    BLOB NOT NULL,
        saved_at INTEGER NOT NULL
     ) STRICT;
     CREATE TABLE processed_commands (
        command_id   TEXT PRIMARY KEY,
        processed_at INTEGER NOT NULL
     ) STRICT;",
	// v2 — chat2 room cursor + doc epoch (docs/chat2-sync.md C2). The cursor
	// is persisted in the SAME transaction as the snapshot bytes, so content
	// and cursor cannot diverge (restored backups / copied devices simply
	// redownload from their honest cursor). `epoch` marks rebuild lineage
	// (M1/M3): 2 = thin chat2 rebuild; NULL/0 = pre-migration s2 doc.
	"ALTER TABLE snapshots ADD COLUMN cursor INTEGER;
     ALTER TABLE snapshots ADD COLUMN epoch INTEGER;",
	// v3 — publication survives actor eviction and process restart.
	"CREATE TABLE chat_outbox (
        ordinal INTEGER PRIMARY KEY AUTOINCREMENT,
        doc_id TEXT NOT NULL,
        batch_id TEXT NOT NULL UNIQUE,
        bytes BLOB NOT NULL,
        needs_checkpoint INTEGER NOT NULL DEFAULT 0
     ) STRICT;
     CREATE INDEX chat_outbox_doc ON chat_outbox(doc_id,ordinal);
     CREATE TABLE chat_outbox_initialized (doc_id TEXT PRIMARY KEY) STRICT;",
	// Older cursors may have advanced over parked imports. Trust only writes
	// made by the causal-aware persister, not every legacy epoch-2 snapshot.
	"ALTER TABLE snapshots ADD COLUMN cursor_verified INTEGER NOT NULL DEFAULT 0;",
	// Durable wake/recovery receipts, independent of live document handles.
	"CREATE TABLE chat_sync_jobs (
        doc_id TEXT NOT NULL,
        kind TEXT NOT NULL,
        version INTEGER NOT NULL DEFAULT 1,
        PRIMARY KEY(doc_id, kind)
    ) STRICT;
    CREATE TABLE sync_job_clock (id INTEGER PRIMARY KEY CHECK(id=1), value INTEGER NOT NULL) STRICT;
    INSERT INTO sync_job_clock VALUES (1,0);",
	"ALTER TABLE chat_sync_jobs ADD COLUMN cursor TEXT NOT NULL DEFAULT '';",
];

pub(crate) struct SqliteBackend {
	conn: Mutex<Connection>,
}

impl SqliteBackend {
	pub(crate) fn open(data_dir: &Path) -> Result<Self, StoreError> {
		let mut conn = Connection::open(data_dir.join("docs.sqlite3"))?;
		conn.pragma_update(None, "journal_mode", "WAL")?;
		conn.pragma_update(None, "synchronous", "NORMAL")?;
		conn.busy_timeout(std::time::Duration::from_secs(5))?;
		migrate(&mut conn)?;
		Ok(Self { conn: Mutex::new(conn) })
	}

	pub(crate) fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
		// A poisoned lock only means another thread panicked mid-query; the
		// connection itself is still usable.
		self.conn.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

impl StoreBackend for SqliteBackend {
	#[cfg(feature = "storage-sqlite")]
	fn as_any(&self) -> &dyn std::any::Any {
		self
	}

	fn enqueue_chat_update(
		&self,
		doc_id: &str,
		batch_id: &str,
		bytes: &[u8],
	) -> Result<(), StoreError> {
		self.conn().execute(
			"INSERT OR IGNORE INTO chat_outbox(doc_id,batch_id,bytes) VALUES (?1,?2,?3)",
			params![doc_id, batch_id, bytes],
		)?;
		Ok(())
	}

	fn pending_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
		let conn = self.conn();
		let mut stmt =
			conn.prepare("SELECT batch_id,bytes FROM chat_outbox WHERE doc_id=?1 ORDER BY ordinal")?;
		Ok(stmt
			.query_map(params![doc_id], |r| Ok((r.get(0)?, r.get(1)?)))?
			.collect::<Result<_, _>>()?)
	}

	fn has_pending_chat_updates(&self, doc_id: &str) -> Result<bool, StoreError> {
		Ok(self.conn().query_row(
			"SELECT EXISTS(SELECT 1 FROM chat_outbox WHERE doc_id=?1)",
			params![doc_id],
			|row| row.get(0),
		)?)
	}

	fn reject_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError> {
		self.conn().execute(
			"UPDATE chat_outbox SET needs_checkpoint=1 WHERE doc_id=?1 AND batch_id=?2",
			params![doc_id, batch_id],
		)?;
		Ok(())
	}

	fn rejected_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
		let conn = self.conn();
		let mut stmt = conn.prepare(
			"SELECT batch_id,bytes FROM chat_outbox WHERE doc_id=?1 AND needs_checkpoint=1 ORDER BY ordinal",
		)?;
		Ok(stmt
			.query_map(params![doc_id], |r| Ok((r.get(0)?, r.get(1)?)))?
			.collect::<Result<_, _>>()?)
	}

	fn acknowledge_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError> {
		self
			.conn()
			.execute("DELETE FROM chat_outbox WHERE doc_id=?1 AND batch_id=?2", params![
				doc_id, batch_id
			])?;
		Ok(())
	}

	fn chat_outbox_initialized(&self, doc_id: &str) -> Result<bool, StoreError> {
		Ok(self
			.conn()
			.query_row(
				"SELECT 1 FROM chat_outbox_initialized WHERE doc_id=?1",
				params![doc_id],
				|_| Ok(()),
			)
			.optional()?
			.is_some())
	}

	fn initialize_chat_outbox(&self, doc_id: &str, updates: &[Vec<u8>]) -> Result<(), StoreError> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		if tx
			.execute("INSERT OR IGNORE INTO chat_outbox_initialized(doc_id) VALUES (?1)", params![
				doc_id
			])? != 0
		{
			for bytes in updates {
				tx.execute(
					"INSERT INTO chat_outbox(doc_id,batch_id,bytes) VALUES (?1,?2,?3)",
					params![doc_id, uuid::Uuid::new_v4().to_string(), bytes],
				)?;
			}
		}
		tx.commit()?;
		Ok(())
	}

	fn clear_outbox_initialized(&self, doc_id: &str) -> Result<(), StoreError> {
		self
			.conn()
			.execute("DELETE FROM chat_outbox_initialized WHERE doc_id=?1", params![doc_id])?;
		Ok(())
	}

	fn load_snapshot(&self, doc_id: &str) -> Result<Option<Vec<u8>>, StoreError> {
		let bytes = self
			.conn()
			.query_row("SELECT bytes FROM snapshots WHERE doc_id = ?1", params![doc_id], |row| {
				row.get(0)
			})
			.optional()?;
		Ok(bytes)
	}

	fn save_snapshot(&self, doc_id: &str, bytes: &[u8]) -> Result<(), StoreError> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		tx.execute(
            "INSERT INTO snapshots (doc_id, bytes, saved_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(doc_id) DO UPDATE SET bytes = excluded.bytes, saved_at = excluded.saved_at",
            params![doc_id, bytes, now_ms()],
        )?;
		tx.commit()?;
		Ok(())
	}

	fn save_snapshot_with_cursor(
		&self,
		doc_id: &str,
		bytes: &[u8],
		cursor: u64,
		epoch: u32,
		verified: bool,
	) -> Result<(), StoreError> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		tx.execute(
            "INSERT INTO snapshots (doc_id, bytes, saved_at, cursor, epoch, cursor_verified)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(doc_id) DO UPDATE SET bytes = excluded.bytes, saved_at = excluded.saved_at,
                 cursor = excluded.cursor, epoch = excluded.epoch, cursor_verified = excluded.cursor_verified",
            params![doc_id, bytes, now_ms(), cursor as i64, epoch as i64, verified],
        )?;
		tx.commit()?;
		Ok(())
	}

	fn snapshot_cursor(&self, doc_id: &str) -> Result<u64, StoreError> {
		Ok(self
			.conn()
			.query_row(
				"SELECT COALESCE(cursor, 0) FROM snapshots WHERE doc_id = ?1",
				params![doc_id],
				|row| row.get::<_, i64>(0),
			)
			.optional()?
			.unwrap_or(0) as u64)
	}

	fn snapshot_cursor_verified(&self, doc_id: &str) -> Result<bool, StoreError> {
		Ok(self
			.conn()
			.query_row(
				"SELECT cursor_verified FROM snapshots WHERE doc_id = ?1",
				params![doc_id],
				|row| row.get(0),
			)
			.optional()?
			.unwrap_or(false))
	}

	fn load_snapshot_with_cursor(
		&self,
		doc_id: &str,
	) -> Result<Option<(Vec<u8>, u64, u32)>, StoreError> {
		let row = self
			.conn()
			.query_row(
				"SELECT bytes, cursor, epoch FROM snapshots WHERE doc_id = ?1",
				params![doc_id],
				|row| {
					Ok((
						row.get::<_, Vec<u8>>(0)?,
						row.get::<_, Option<i64>>(1)?.unwrap_or(0) as u64,
						row.get::<_, Option<i64>>(2)?.unwrap_or(0) as u32,
					))
				},
			)
			.optional()?;
		Ok(row)
	}

	fn snapshot_epoch(&self, doc_id: &str) -> Result<u32, StoreError> {
		Ok(self
			.conn()
			.query_row(
				"SELECT COALESCE(epoch, 0) FROM snapshots WHERE doc_id = ?1",
				params![doc_id],
				|row| row.get::<_, u32>(0),
			)
			.optional()?
			.unwrap_or(0))
	}

	fn delete_snapshot(&self, doc_id: &str) -> Result<(), StoreError> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		tx.execute("DELETE FROM snapshots WHERE doc_id = ?1", params![doc_id])?;
		tx.execute("DELETE FROM chat_outbox WHERE doc_id = ?1", params![doc_id])?;
		tx.execute("DELETE FROM chat_sync_jobs WHERE doc_id = ?1", params![doc_id])?;
		tx.execute("DELETE FROM chat_outbox_initialized WHERE doc_id = ?1", params![doc_id])?;
		tx.commit()?;
		Ok(())
	}

	fn has_snapshot(&self, doc_id: &str) -> Result<bool, StoreError> {
		let hit = self
			.conn()
			.query_row("SELECT 1 FROM snapshots WHERE doc_id = ?1", params![doc_id], |_| Ok(()))
			.optional()?;
		Ok(hit.is_some())
	}

	fn processed_commands(&self) -> Result<Vec<(String, i64)>, StoreError> {
		let conn = self.conn();
		let mut stmt = conn.prepare("SELECT command_id, processed_at FROM processed_commands")?;
		let rows = stmt
			.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
			.collect::<Result<Vec<_>, _>>()?;
		Ok(rows)
	}

	fn import_processed_commands(&self, rows: &[(String, i64)]) -> Result<usize, StoreError> {
		let mut inserted = 0;
		let conn = self.conn();
		for (command_id, processed_at) in rows {
			inserted += conn.execute(
				"INSERT OR IGNORE INTO processed_commands (command_id, processed_at) VALUES (?1, ?2)",
				params![command_id, processed_at],
			)?;
		}
		Ok(inserted)
	}

	fn is_processed(&self, command_id: &str) -> Result<bool, StoreError> {
		let hit = self
			.conn()
			.query_row(
				"SELECT 1 FROM processed_commands WHERE command_id = ?1",
				params![command_id],
				|_| Ok(()),
			)
			.optional()?;
		Ok(hit.is_some())
	}

	fn mark_processed(&self, command_id: &str) -> Result<bool, StoreError> {
		let changed = self.conn().execute(
			"INSERT OR IGNORE INTO processed_commands (command_id, processed_at) VALUES (?1, ?2)",
			params![command_id, now_ms()],
		)?;
		Ok(changed > 0)
	}

	fn sync_work_counts(&self) -> Result<(u64, u64), StoreError> {
		let (outbox, jobs): (i64, i64) = self.conn().query_row(
			"SELECT (SELECT count(*) FROM chat_outbox), (SELECT count(*) FROM chat_sync_jobs)",
			[],
			|r| Ok((r.get(0)?, r.get(1)?)),
		)?;
		Ok((outbox.max(0) as u64, jobs.max(0) as u64))
	}

	fn schedule_sync_job(&self, doc: &str, kind: &str) -> Result<(), StoreError> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		tx.execute("UPDATE sync_job_clock SET value=value+1 WHERE id=1", [])?;
		tx.execute(
            "INSERT INTO chat_sync_jobs(doc_id,kind,version) SELECT ?1,?2,value FROM sync_job_clock WHERE id=1
             ON CONFLICT(doc_id,kind) DO UPDATE SET version=excluded.version,cursor=''",
            params![doc, kind],
        )?;
		tx.commit()?;
		Ok(())
	}

	fn reconciliation_progress(&self) -> Result<Option<(i64, String)>, StoreError> {
		Ok(self
			.conn()
			.query_row(
				"SELECT version,cursor FROM chat_sync_jobs WHERE doc_id='*' AND kind='reconcile'",
				[],
				|r| Ok((r.get(0)?, r.get(1)?)),
			)
			.optional()?)
	}

	fn reconcile_page(&self, version: i64, ids: &[String]) -> Result<(), StoreError> {
		let mut conn = self.conn();
		let tx = conn.transaction()?;
		let current: Option<i64> = tx
			.query_row(
				"SELECT version FROM chat_sync_jobs WHERE doc_id='*' AND kind='reconcile'",
				[],
				|r| r.get(0),
			)
			.optional()?;
		if current != Some(version) {
			return Ok(());
		}
		if let Some(last) = ids.last() {
			tx.execute("UPDATE sync_job_clock SET value=value+1 WHERE id=1", [])?;
			for id in ids {
				tx.execute("INSERT INTO chat_sync_jobs(doc_id,kind,version) SELECT ?1,'wake',value FROM sync_job_clock WHERE id=1 ON CONFLICT(doc_id,kind) DO UPDATE SET version=excluded.version", params![id])?;
			}
			tx.execute(
				"UPDATE chat_sync_jobs SET cursor=?1 WHERE doc_id='*' AND kind='reconcile'",
				params![last],
			)?;
		} else {
			tx.execute("DELETE FROM chat_sync_jobs WHERE doc_id='*' AND kind='reconcile'", [])?;
		}
		tx.commit()?;
		Ok(())
	}

	fn sync_job_version(&self, doc: &str, kind: &str) -> Result<Option<i64>, StoreError> {
		Ok(self
			.conn()
			.query_row(
				"SELECT version FROM chat_sync_jobs WHERE doc_id=?1 AND kind=?2",
				params![doc, kind],
				|r| r.get(0),
			)
			.optional()?)
	}

	fn complete_sync_job(&self, doc: &str, kind: &str, version: i64) -> Result<(), StoreError> {
		self.conn().execute(
			"DELETE FROM chat_sync_jobs WHERE doc_id=?1 AND kind=?2 AND version=?3",
			params![doc, kind, version],
		)?;
		Ok(())
	}

	fn pending_sync_jobs(
		&self,
		kind: &str,
		after: &str,
		limit: usize,
	) -> Result<Vec<String>, StoreError> {
		let conn = self.conn();
		let mut q = conn.prepare(
			"SELECT doc_id FROM chat_sync_jobs WHERE kind=?1 AND doc_id>?2 ORDER BY doc_id LIMIT ?3",
		)?;
		Ok(q
			.query_map(params![kind, after, limit.min(64) as i64], |r| r.get(0))?
			.collect::<Result<_, _>>()?)
	}

	fn pending_sync_docs(&self, after: &str, limit: usize) -> Result<Vec<String>, StoreError> {
		let conn = self.conn();
		let mut q = conn.prepare(
			"SELECT doc_id FROM (SELECT doc_id FROM chat_outbox
              UNION SELECT doc_id FROM chat_sync_jobs WHERE kind='wake')
             WHERE doc_id>?1 ORDER BY doc_id LIMIT ?2",
		)?;
		Ok(q
			.query_map(params![after, limit.min(64) as i64], |r| r.get(0))?
			.collect::<Result<_, _>>()?)
	}
}

fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
	conn.execute_batch(
		"CREATE TABLE IF NOT EXISTS schema_migrations (
            version    INTEGER PRIMARY KEY,
            applied_at INTEGER NOT NULL
         ) STRICT",
	)?;
	let current: i64 =
		conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_migrations", [], |row| {
			row.get(0)
		})?;
	for (index, sql) in MIGRATIONS.iter().enumerate() {
		let version = index as i64 + 1;
		if version <= current {
			continue;
		}
		let tx = conn.transaction()?;
		tx.execute_batch(sql)?;
		tx.execute("INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)", params![
			version,
			now_ms()
		])?;
		tx.commit()?;
	}
	Ok(())
}
