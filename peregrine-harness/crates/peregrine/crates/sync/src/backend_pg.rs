//! `storage-pg` (DEFAULT) backend — `DocsStore` semantics over the Postgres
//! wire protocol through `tokio-postgres`, aimed at iotadb's PG face
//! (`iotadb::resp::pg_serve`) or any Postgres server.
//!
//! Semantics mapping from the original `docs.sqlite3` schema (see
//! [`super::backend_sqlite`]):
//!
//! * `snapshots` → `{p}_snapshots` — `doc_id` PK; `cursor`/`epoch` NULLable
//!   (`COALESCE` at read time, so pre-chat2 rows read as `(bytes, 0, 0)`);
//!   `cursor_verified` BOOLEAN NOT NULL. The snapshot bytes + cursor + epoch +
//!   verified flag commit in ONE transaction (the C2 rule).
//! * `processed_commands` → `{p}_processed_commands` — `command_id` PK;
//!   `mark_processed` claims exactly once via `ON CONFLICT DO NOTHING`.
//! * `chat_outbox` → `{p}_chat_outbox` — `ordinal BIGSERIAL` (the arrival order
//!   AUTOINCREMENT), `batch_id UNIQUE` (the stable-ID idempotence), and
//!   `needs_checkpoint`. Ordinal allocation is `MAX(ordinal)+1` per doc inside
//!   the write transaction.
//! * `chat_outbox_initialized` → `{p}_chat_outbox_initialized` — the
//!   initialize-once marker, committed with the full replay obligation.
//! * `chat_sync_jobs` / `sync_job_clock` → `{p}_chat_sync_jobs` /
//!   `{p}_sync_job_clock` — version-fenced durable work discovery, same
//!   transactions as the SQLite backend.
//!
//! Stores are namespaced by a hash of the data-directory path (`{p}` = the
//! `peregrine_docs_<hex>` prefix), so multiple profiles/tests on one server
//! stay isolated, mirroring one `docs.sqlite3` per directory.
//!
//! The connection runs on a dedicated worker thread (its own current-thread
//! tokio runtime), so the synchronous `DocsStore` API never depends on — or
//! contends with — the caller's async runtime. [`store_blocking`] still
//! relinquishes multithread workers around every call.

use std::{
	path::Path,
	sync::{Arc, mpsc::Sender},
};

use tokio_postgres::{Client, NoTls};

use crate::store::{StoreBackend, StoreError, now_ms};

/// Default when `PEREGRINE_STORE_URL` is unset: a local iotadb/postgres on the
/// standard port with the development credentials.
const DEFAULT_STORE_URL: &str = "postgres://peregrine:peregrine@127.0.0.1:5432/peregrine";

type JobFuture = std::pin::Pin<Box<dyn Future<Output = ()> + Send>>;
/// Jobs receive a shared handle to the worker's client; the worker serializes
/// them by awaiting one job at a time, so the async mutex is never contended.
type SharedClient = Arc<tokio::sync::Mutex<Client>>;
type Job = Box<dyn FnOnce(SharedClient) -> JobFuture + Send>;

pub(crate) struct PgBackend {
	tx:     tokio::sync::mpsc::UnboundedSender<Option<Job>>,
	prefix: String,
}

impl PgBackend {
	pub(crate) fn open(data_dir: &Path) -> Result<Self, StoreError> {
		let url =
			std::env::var("PEREGRINE_STORE_URL").unwrap_or_else(|_| DEFAULT_STORE_URL.to_string());
		let prefix = store_prefix(data_dir);
		let (job_tx, job_rx) = tokio::sync::mpsc::unbounded_channel::<Option<Job>>();
		let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), StoreError>>();

		let prefix_for_worker = prefix.clone();
		std::thread::Builder::new()
			.name("peregrine-docs-store-pg".into())
			.spawn(move || worker(url, prefix_for_worker, job_rx, ready_tx))?;
		ready_rx.recv().map_err(|_| {
			StoreError::Other("docs store worker died before opening the connection".into())
		})??;
		Ok(Self { tx: job_tx, prefix })
	}

	/// Run one operation on the worker's connection and block for the result.
	fn call<T, F>(&self, f: F) -> Result<T, StoreError>
	where
		T: Send + 'static,
		F: FnOnce(SharedClient) -> JobReply<T> + Send + 'static,
	{
		let (reply_tx, reply_rx) = std::sync::mpsc::channel::<Result<T, StoreError>>();
		let job: Job = Box::new(move |client: SharedClient| {
			Box::pin(async move {
				let _ = reply_tx.send(f(client).await);
			})
		});
		self
			.tx
			.send(Some(job))
			.map_err(|_| StoreError::Other("docs store worker is gone".into()))?;
		reply_rx
			.recv()
			.map_err(|_| StoreError::Other("docs store worker dropped the reply".into()))?
	}
}

/// The future a `call` closure returns once it has the client handle.
type JobReply<T> = std::pin::Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send>>;

impl Drop for PgBackend {
	fn drop(&mut self) {
		// Best-effort shutdown: a `None` job ends the worker loop; the
		// connection close is handled by the client being dropped there.
		let _ = self.tx.send(None);
	}
}

fn worker(
	url: String,
	prefix: String,
	mut job_rx: tokio::sync::mpsc::UnboundedReceiver<Option<Job>>,
	ready_tx: Sender<Result<(), StoreError>>,
) {
	let runtime = match tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
	{
		Ok(rt) => rt,
		Err(e) => {
			let _ = ready_tx.send(Err(StoreError::Io(e)));
			return;
		},
	};
	runtime.block_on(async move {
		let (client, connection) = match tokio_postgres::connect(&url, NoTls).await {
			Ok(pair) => pair,
			Err(e) => {
				let _ = ready_tx.send(Err(StoreError::Pg(e)));
				return;
			},
		};
		// The connection must be driven for every query to make progress.
		tokio::spawn(async move {
			if let Err(e) = connection.await {
				tracing::warn!(error = %e, "docs store postgres connection closed");
			}
		});
		let mut client = client;
		if let Err(e) = ensure_schema(&mut client, &prefix).await {
			let _ = ready_tx.send(Err(e));
			return;
		}
		let _ = ready_tx.send(Ok(()));
		let client: SharedClient = Arc::new(tokio::sync::Mutex::new(client));
		while let Some(Some(job)) = job_rx.recv().await {
			job(client.clone()).await;
		}
	});
}

/// FNV-1a over the data-directory path — a stable, cross-process table prefix
/// (std's DefaultHasher keys are unspecified across releases).
fn store_prefix(data_dir: &Path) -> String {
	let mut hash: u64 = 0xcbf29ce484222325;
	for byte in data_dir.to_string_lossy().as_bytes() {
		hash ^= u64::from(*byte);
		hash = hash.wrapping_mul(0x100000001b3);
	}
	format!("peregrine_docs_{hash:016x}")
}

async fn ensure_schema(client: &mut Client, p: &str) -> Result<(), StoreError> {
	// Fresh PG stores start on the final schema; the ordered-migration history
	// is a SQLite-backend artifact (`schema_migrations`). `batch_execute` uses
	// the simple protocol, so the whole DDL batch is one wire round trip.
	client
		.batch_execute(&format!(
			"CREATE TABLE IF NOT EXISTS {p}_snapshots (
                doc_id TEXT PRIMARY KEY,
                bytes BYTEA NOT NULL,
                saved_at BIGINT NOT NULL,
                cursor BIGINT,
                epoch BIGINT,
                cursor_verified BOOLEAN NOT NULL DEFAULT FALSE
            );
            CREATE TABLE IF NOT EXISTS {p}_processed_commands (
                command_id TEXT PRIMARY KEY,
                processed_at BIGINT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS {p}_chat_outbox (
                ordinal BIGSERIAL PRIMARY KEY,
                doc_id TEXT NOT NULL,
                batch_id TEXT NOT NULL UNIQUE,
                bytes BYTEA NOT NULL,
                needs_checkpoint BOOLEAN NOT NULL DEFAULT FALSE
            );
            CREATE INDEX IF NOT EXISTS {p}_chat_outbox_doc ON {p}_chat_outbox (doc_id, ordinal);
            CREATE TABLE IF NOT EXISTS {p}_chat_outbox_initialized (
                doc_id TEXT PRIMARY KEY
            );
            CREATE TABLE IF NOT EXISTS {p}_chat_sync_jobs (
                doc_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                version BIGINT NOT NULL DEFAULT 1,
                cursor TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (doc_id, kind)
            );
            CREATE TABLE IF NOT EXISTS {p}_sync_job_clock (
                id INT PRIMARY KEY CHECK (id = 1),
                value BIGINT NOT NULL
            );
            INSERT INTO {p}_sync_job_clock VALUES (1, 0) ON CONFLICT DO NOTHING;"
		))
		.await?;
	Ok(())
}

// Small helpers so every backend method reads like its SQLite counterpart.

async fn exec(
	client: &mut Client,
	sql: &str,
	params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
) -> Result<u64, StoreError> {
	Ok(client.execute(sql, params).await?)
}

async fn one<T, F>(
	client: &mut Client,
	sql: &str,
	params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
	map: F,
) -> Result<Option<T>, StoreError>
where
	F: Fn(&tokio_postgres::Row) -> T,
{
	match client.query_opt(sql, params).await? {
		Some(row) => Ok(Some(map(&row))),
		None => Ok(None),
	}
}

async fn rows<T, F>(
	client: &mut Client,
	sql: &str,
	params: &[&(dyn tokio_postgres::types::ToSql + Sync)],
	map: F,
) -> Result<Vec<T>, StoreError>
where
	F: Fn(&tokio_postgres::Row) -> T,
{
	let out = client.query(sql, params).await?;
	Ok(out.iter().map(map).collect())
}

impl StoreBackend for PgBackend {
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
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		let batch_id = batch_id.to_string();
		let bytes = bytes.to_vec();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"INSERT INTO {p}_chat_outbox (doc_id, batch_id, bytes) VALUES ($1, $2, $3)
                     ON CONFLICT (batch_id) DO NOTHING"
				);
				exec(c, &sql, &[&doc_id, &batch_id, &bytes]).await?;
				Ok(())
			})
		})
	}

	fn pending_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"SELECT batch_id, bytes FROM {p}_chat_outbox WHERE doc_id = $1 ORDER BY ordinal"
				);
				rows(c, &sql, &[&doc_id], |r| (r.get(0), r.get(1))).await
			})
		})
	}

	fn has_pending_chat_updates(&self, doc_id: &str) -> Result<bool, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("SELECT EXISTS(SELECT 1 FROM {p}_chat_outbox WHERE doc_id = $1)");
				one(c, &sql, &[&doc_id], |r| r.get::<_, bool>(0))
					.await?
					.ok_or_else(|| StoreError::Other("EXISTS must return one row".into()))
			})
		})
	}

	fn reject_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let (doc_id, batch_id) = (doc_id.to_string(), batch_id.to_string());
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"UPDATE {p}_chat_outbox SET needs_checkpoint = TRUE WHERE doc_id = $1 AND batch_id = $2"
				);
				exec(c, &sql, &[&doc_id, &batch_id]).await?;
				Ok(())
			})
		})
	}

	fn rejected_chat_updates(&self, doc_id: &str) -> Result<Vec<(String, Vec<u8>)>, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
            Box::pin(async move {
                let c = &mut *client.lock().await;
                let sql = format!(
                    "SELECT batch_id, bytes FROM {p}_chat_outbox WHERE doc_id = $1 AND needs_checkpoint ORDER BY ordinal"
                );
                rows(c, &sql, &[&doc_id], |r| (r.get(0), r.get(1))).await
            })
        })
	}

	fn acknowledge_chat_update(&self, doc_id: &str, batch_id: &str) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let (doc_id, batch_id) = (doc_id.to_string(), batch_id.to_string());
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("DELETE FROM {p}_chat_outbox WHERE doc_id = $1 AND batch_id = $2");
				exec(c, &sql, &[&doc_id, &batch_id]).await?;
				Ok(())
			})
		})
	}

	fn chat_outbox_initialized(&self, doc_id: &str) -> Result<bool, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"SELECT EXISTS(SELECT 1 FROM {p}_chat_outbox_initialized WHERE doc_id = $1)"
				);
				one(c, &sql, &[&doc_id], |r| r.get::<_, bool>(0))
					.await?
					.ok_or_else(|| StoreError::Other("EXISTS must return one row".into()))
			})
		})
	}

	fn initialize_chat_outbox(&self, doc_id: &str, updates: &[Vec<u8>]) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		let updates = updates.to_vec();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let tx = (*c).transaction().await?;
				let marker_sql = format!(
					"INSERT INTO {p}_chat_outbox_initialized (doc_id) VALUES ($1) ON CONFLICT DO NOTHING"
				);
				let inserted = tx.execute(&marker_sql, &[&doc_id]).await?;
				if inserted != 0 {
					let insert_sql = format!(
						"INSERT INTO {p}_chat_outbox (doc_id, batch_id, bytes) VALUES ($1, $2, $3)"
					);
					for bytes in &updates {
						let batch_id = uuid::Uuid::new_v4().to_string();
						tx.execute(&insert_sql, &[&doc_id, &batch_id, bytes])
							.await?;
					}
				}
				tx.commit().await?;
				Ok(())
			})
		})
	}

	fn clear_outbox_initialized(&self, doc_id: &str) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("DELETE FROM {p}_chat_outbox_initialized WHERE doc_id = $1");
				exec(c, &sql, &[&doc_id]).await?;
				Ok(())
			})
		})
	}

	fn load_snapshot(&self, doc_id: &str) -> Result<Option<Vec<u8>>, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("SELECT bytes FROM {p}_snapshots WHERE doc_id = $1");
				one(c, &sql, &[&doc_id], |r| r.get::<_, Vec<u8>>(0)).await
			})
		})
	}

	fn save_snapshot(&self, doc_id: &str, bytes: &[u8]) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		let bytes = bytes.to_vec();
		self.call(move |client| {
            Box::pin(async move {
                let c = &mut *client.lock().await;
                let saved_at = now_ms();
                let sql = format!(
                    "INSERT INTO {p}_snapshots (doc_id, bytes, saved_at) VALUES ($1, $2, $3)
                     ON CONFLICT (doc_id) DO UPDATE SET bytes = EXCLUDED.bytes, saved_at = EXCLUDED.saved_at"
                );
                exec(c, &sql, &[&doc_id, &bytes, &saved_at]).await?;
                Ok(())
            })
        })
	}

	fn save_snapshot_with_cursor(
		&self,
		doc_id: &str,
		bytes: &[u8],
		cursor: u64,
		epoch: u32,
		verified: bool,
	) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		let bytes = bytes.to_vec();
		let (cursor, epoch) = (cursor as i64, epoch as i64);
		self.call(move |client| {
            Box::pin(async move {
                let c = &mut *client.lock().await;
                let saved_at = now_ms();
                // ONE statement: bytes, cursor, epoch and the verified flag
                // cannot diverge (the C2 rule).
                let sql = format!(
                    "INSERT INTO {p}_snapshots (doc_id, bytes, saved_at, cursor, epoch, cursor_verified)
                     VALUES ($1, $2, $3, $4, $5, $6)
                     ON CONFLICT (doc_id) DO UPDATE SET bytes = EXCLUDED.bytes, saved_at = EXCLUDED.saved_at,
                         cursor = EXCLUDED.cursor, epoch = EXCLUDED.epoch, cursor_verified = EXCLUDED.cursor_verified"
                );
                exec(c, &sql, &[&doc_id, &bytes, &saved_at, &cursor, &epoch, &verified]).await?;
                Ok(())
            })
        })
	}

	fn snapshot_cursor(&self, doc_id: &str) -> Result<u64, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("SELECT COALESCE(cursor, 0) FROM {p}_snapshots WHERE doc_id = $1");
				Ok(one(c, &sql, &[&doc_id], |r| r.get::<_, i64>(0))
					.await?
					.unwrap_or(0) as u64)
			})
		})
	}

	fn snapshot_cursor_verified(&self, doc_id: &str) -> Result<bool, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("SELECT cursor_verified FROM {p}_snapshots WHERE doc_id = $1");
				Ok(one(c, &sql, &[&doc_id], |r| r.get::<_, bool>(0))
					.await?
					.unwrap_or(false))
			})
		})
	}

	fn load_snapshot_with_cursor(
		&self,
		doc_id: &str,
	) -> Result<Option<(Vec<u8>, u64, u32)>, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"SELECT bytes, COALESCE(cursor, 0), COALESCE(epoch, 0) FROM {p}_snapshots WHERE doc_id = $1"
				);
				one(c, &sql, &[&doc_id], |r| {
					(r.get::<_, Vec<u8>>(0), r.get::<_, i64>(1) as u64, r.get::<_, i64>(2) as u32)
				})
				.await
			})
		})
	}

	fn snapshot_epoch(&self, doc_id: &str) -> Result<u32, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("SELECT COALESCE(epoch, 0) FROM {p}_snapshots WHERE doc_id = $1");
				Ok(one(c, &sql, &[&doc_id], |r| r.get::<_, i64>(0))
					.await?
					.unwrap_or(0) as u32)
			})
		})
	}

	fn delete_snapshot(&self, doc_id: &str) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let tx = (*c).transaction().await?;
				for table in
					["_snapshots", "_chat_outbox", "_chat_sync_jobs", "_chat_outbox_initialized"]
				{
					let sql = format!("DELETE FROM {p}{table} WHERE doc_id = $1");
					tx.execute(&sql, &[&doc_id]).await?;
				}
				tx.commit().await?;
				Ok(())
			})
		})
	}

	fn has_snapshot(&self, doc_id: &str) -> Result<bool, StoreError> {
		let p = self.prefix.clone();
		let doc_id = doc_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("SELECT EXISTS(SELECT 1 FROM {p}_snapshots WHERE doc_id = $1)");
				one(c, &sql, &[&doc_id], |r| r.get::<_, bool>(0))
					.await?
					.ok_or_else(|| StoreError::Other("EXISTS must return one row".into()))
			})
		})
	}

	fn processed_commands(&self) -> Result<Vec<(String, i64)>, StoreError> {
		let p = self.prefix.clone();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!("SELECT command_id, processed_at FROM {p}_processed_commands");
				rows(c, &sql, &[], |r| (r.get(0), r.get(1))).await
			})
		})
	}

	fn import_processed_commands(&self, rows_in: &[(String, i64)]) -> Result<usize, StoreError> {
		let p = self.prefix.clone();
		let rows_in = rows_in.to_vec();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"INSERT INTO {p}_processed_commands (command_id, processed_at) VALUES ($1, $2)
                     ON CONFLICT (command_id) DO NOTHING"
				);
				let mut inserted = 0u64;
				for (command_id, processed_at) in &rows_in {
					inserted += exec(c, &sql, &[command_id, processed_at]).await?;
				}
				Ok(inserted as usize)
			})
		})
	}

	fn is_processed(&self, command_id: &str) -> Result<bool, StoreError> {
		let p = self.prefix.clone();
		let command_id = command_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql =
					format!("SELECT EXISTS(SELECT 1 FROM {p}_processed_commands WHERE command_id = $1)");
				one(c, &sql, &[&command_id], |r| r.get::<_, bool>(0))
					.await?
					.ok_or_else(|| StoreError::Other("EXISTS must return one row".into()))
			})
		})
	}

	fn mark_processed(&self, command_id: &str) -> Result<bool, StoreError> {
		let p = self.prefix.clone();
		let command_id = command_id.to_string();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let processed_at = now_ms();
				let sql = format!(
					"INSERT INTO {p}_processed_commands (command_id, processed_at) VALUES ($1, $2)
                     ON CONFLICT (command_id) DO NOTHING"
				);
				Ok(exec(c, &sql, &[&command_id, &processed_at]).await? > 0)
			})
		})
	}

	fn sync_work_counts(&self) -> Result<(u64, u64), StoreError> {
		let p = self.prefix.clone();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"SELECT (SELECT count(*) FROM {p}_chat_outbox), (SELECT count(*) FROM {p}_chat_sync_jobs)"
				);
				one(c, &sql, &[], |r| (r.get::<_, i64>(0), r.get::<_, i64>(1)))
					.await?
					.map(|(outbox, jobs)| (outbox.max(0) as u64, jobs.max(0) as u64))
					.ok_or_else(|| StoreError::Other("count row missing".into()))
			})
		})
	}

	fn schedule_sync_job(&self, doc: &str, kind: &str) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let (doc, kind) = (doc.to_string(), kind.to_string());
		self.call(move |client| {
            Box::pin(async move {
                let c = &mut *client.lock().await;
                let tx = (*c).transaction().await?;
                let bump = format!("UPDATE {p}_sync_job_clock SET value = value + 1 WHERE id = 1");
                tx.execute(&bump, &[]).await?;
                let upsert = format!(
                    "INSERT INTO {p}_chat_sync_jobs (doc_id, kind, version, cursor)
                     SELECT $1, $2, value, '' FROM {p}_sync_job_clock WHERE id = 1
                     ON CONFLICT (doc_id, kind) DO UPDATE SET version = EXCLUDED.version, cursor = ''"
                );
                tx.execute(&upsert, &[&doc, &kind]).await?;
                tx.commit().await?;
                Ok(())
            })
        })
	}

	fn reconciliation_progress(&self) -> Result<Option<(i64, String)>, StoreError> {
		let p = self.prefix.clone();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"SELECT version, cursor FROM {p}_chat_sync_jobs WHERE doc_id = '*' AND kind = 'reconcile'"
				);
				one(c, &sql, &[], |r| (r.get::<_, i64>(0), r.get::<_, String>(1))).await
			})
		})
	}

	fn reconcile_page(&self, version: i64, ids: &[String]) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let ids = ids.to_vec();
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let tx = (*c).transaction().await?;
				let current_sql = format!(
					"SELECT version FROM {p}_chat_sync_jobs WHERE doc_id = '*' AND kind = 'reconcile'"
				);
				let current: Option<i64> = tx.query_opt(&current_sql, &[]).await?.map(|row| row.get(0));
				if current != Some(version) {
					tx.commit().await?;
					return Ok(());
				}
				if let Some(last) = ids.last() {
					let bump = format!("UPDATE {p}_sync_job_clock SET value = value + 1 WHERE id = 1");
					tx.execute(&bump, &[]).await?;
					// Preserves an existing job's cursor, like the SQLite
					// `ON CONFLICT DO UPDATE SET version = excluded.version`.
					let wake = format!(
						"INSERT INTO {p}_chat_sync_jobs (doc_id, kind, version, cursor)
                         SELECT $1, 'wake', value, '' FROM {p}_sync_job_clock WHERE id = 1
                         ON CONFLICT (doc_id, kind) DO UPDATE SET version = EXCLUDED.version"
					);
					for id in &ids {
						tx.execute(&wake, &[id]).await?;
					}
					let advance = format!(
						"UPDATE {p}_chat_sync_jobs SET cursor = $1 WHERE doc_id = '*' AND kind = 'reconcile'"
					);
					tx.execute(&advance, &[last]).await?;
				} else {
					let drop_sql = format!(
						"DELETE FROM {p}_chat_sync_jobs WHERE doc_id = '*' AND kind = 'reconcile'"
					);
					tx.execute(&drop_sql, &[]).await?;
				}
				tx.commit().await?;
				Ok(())
			})
		})
	}

	fn sync_job_version(&self, doc: &str, kind: &str) -> Result<Option<i64>, StoreError> {
		let p = self.prefix.clone();
		let (doc, kind) = (doc.to_string(), kind.to_string());
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql =
					format!("SELECT version FROM {p}_chat_sync_jobs WHERE doc_id = $1 AND kind = $2");
				one(c, &sql, &[&doc, &kind], |r| r.get::<_, i64>(0)).await
			})
		})
	}

	fn complete_sync_job(&self, doc: &str, kind: &str, version: i64) -> Result<(), StoreError> {
		let p = self.prefix.clone();
		let (doc, kind) = (doc.to_string(), kind.to_string());
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"DELETE FROM {p}_chat_sync_jobs WHERE doc_id = $1 AND kind = $2 AND version = $3"
				);
				exec(c, &sql, &[&doc, &kind, &version]).await?;
				Ok(())
			})
		})
	}

	fn pending_sync_jobs(
		&self,
		kind: &str,
		after: &str,
		limit: usize,
	) -> Result<Vec<String>, StoreError> {
		let p = self.prefix.clone();
		let (kind, after) = (kind.to_string(), after.to_string());
		let limit = limit.min(64) as i64;
		self.call(move |client| {
            Box::pin(async move {
                let c = &mut *client.lock().await;
                let sql = format!(
                    "SELECT doc_id FROM {p}_chat_sync_jobs WHERE kind = $1 AND doc_id > $2 ORDER BY doc_id LIMIT $3"
                );
                rows(c, &sql, &[&kind, &after, &limit], |r| r.get::<_, String>(0)).await
            })
        })
	}

	fn pending_sync_docs(&self, after: &str, limit: usize) -> Result<Vec<String>, StoreError> {
		let p = self.prefix.clone();
		let after = after.to_string();
		let limit = limit.min(64) as i64;
		self.call(move |client| {
			Box::pin(async move {
				let c = &mut *client.lock().await;
				let sql = format!(
					"SELECT doc_id FROM (
                        SELECT doc_id FROM {p}_chat_outbox
                        UNION SELECT doc_id FROM {p}_chat_sync_jobs WHERE kind = 'wake'
                     ) docs WHERE doc_id > $1 ORDER BY doc_id LIMIT $2"
				);
				rows(c, &sql, &[&after, &limit], |r| r.get::<_, String>(0)).await
			})
		})
	}
}
