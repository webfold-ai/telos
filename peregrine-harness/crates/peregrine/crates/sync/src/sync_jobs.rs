//! Durable work discovery uses metadata only; no document/network is opened
//! until the engine admits a bounded page. Conditional completion cannot erase
//! a newer wakeup that arrived during a catch-up.
//!
//! Every query here runs through the swappable [`StoreBackend`]
//! (`backend_pg` by default, `backend_sqlite` opt-in); the semantics —
//! version fencing, the monotone sync-job clock, the ordered durable scan —
//! are documented on the trait in `store.rs`.
use crate::store::{DocsStore, StoreError, store_blocking};

impl DocsStore {
	/// Counts only; diagnostics must not materialize queued payloads.
	///
	/// Read as `i64` in the backends, not `u64`: rusqlite 0.41 dropped
	/// `FromSql for u64` on purpose, because SQLite integers are signed and the
	/// conversion is lossy. A `count(*)` is never negative, so clamping loses
	/// nothing and the signature stays `u64` for callers.
	pub fn sync_work_counts(&self) -> Result<(u64, u64), StoreError> {
		store_blocking(|| self.backend().sync_work_counts())
	}

	pub fn schedule_sync_job(&self, doc: &str, kind: &str) -> Result<(), StoreError> {
		store_blocking(|| self.backend().schedule_sync_job(doc, kind))
	}

	pub fn reconciliation_progress(&self) -> Result<Option<(i64, String)>, StoreError> {
		store_blocking(|| self.backend().reconciliation_progress())
	}

	/// Atomically accept one bounded page and advance the durable scan cursor.
	pub fn reconcile_page(&self, version: i64, ids: &[String]) -> Result<(), StoreError> {
		store_blocking(|| self.backend().reconcile_page(version, ids))
	}

	pub fn sync_job_version(&self, doc: &str, kind: &str) -> Result<Option<i64>, StoreError> {
		store_blocking(|| self.backend().sync_job_version(doc, kind))
	}

	pub fn complete_sync_job(&self, doc: &str, kind: &str, version: i64) -> Result<(), StoreError> {
		store_blocking(|| self.backend().complete_sync_job(doc, kind, version))
	}

	pub fn pending_sync_jobs(
		&self,
		kind: &str,
		after: &str,
		limit: usize,
	) -> Result<Vec<String>, StoreError> {
		store_blocking(|| self.backend().pending_sync_jobs(kind, after, limit))
	}

	pub fn pending_sync_docs(&self, after: &str, limit: usize) -> Result<Vec<String>, StoreError> {
		store_blocking(|| self.backend().pending_sync_docs(after, limit))
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::store::test_support::backend_available;

	#[test]
	fn reconciliation_resumes_and_new_requests_fence_old_completion() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		let store = DocsStore::open(dir.path()).unwrap();
		store.schedule_sync_job("*", "reconcile").unwrap();
		let (version, _) = store.reconciliation_progress().unwrap().unwrap();
		store
			.reconcile_page(version, &["a".into(), "b".into()])
			.unwrap();
		drop(store);
		let store = DocsStore::open(dir.path()).unwrap();
		assert_eq!(store.reconciliation_progress().unwrap(), Some((version, "b".into())));
		assert_eq!(store.pending_sync_docs("", 10).unwrap(), vec!["a", "b"]);
		store.schedule_sync_job("*", "reconcile").unwrap();
		store.reconcile_page(version, &[]).unwrap();
		let (newer, cursor) = store.reconciliation_progress().unwrap().unwrap();
		assert!(newer > version);
		assert!(cursor.is_empty());
		store.reconcile_page(newer, &[]).unwrap();
		assert!(store.reconciliation_progress().unwrap().is_none());
	}

	#[test]
	fn work_survives_restart_pages_without_payloads_and_preserves_new_wakes() {
		if !backend_available() {
			return;
		}
		let dir = tempfile::tempdir().unwrap();
		{
			let store = DocsStore::open(dir.path()).unwrap();
			for n in 0..300 {
				store
					.schedule_sync_job(&format!("chat-{n:04}"), "wake")
					.unwrap();
			}
			store
				.enqueue_chat_update("outgoing", "batch", b"durable")
				.unwrap();
			store.reject_chat_update("outgoing", "batch").unwrap();
		}
		let store = DocsStore::open(dir.path()).unwrap();
		let mut after = String::new();
		let mut total = 0;
		loop {
			let page = store.pending_sync_docs(&after, 17).unwrap();
			if page.is_empty() {
				break;
			}
			total += page.len();
			after = page.last().unwrap().clone();
		}
		assert_eq!(total, 301);
		let old = store
			.sync_job_version("chat-0000", "wake")
			.unwrap()
			.unwrap();
		store.schedule_sync_job("chat-0000", "wake").unwrap();
		store.complete_sync_job("chat-0000", "wake", old).unwrap();
		assert_eq!(store.sync_job_version("chat-0000", "wake").unwrap(), Some(301));
		store.complete_sync_job("chat-0000", "wake", 301).unwrap();
		assert_eq!(store.sync_job_version("chat-0000", "wake").unwrap(), None);
		store.schedule_sync_job("chat-0000", "wake").unwrap();
		store.complete_sync_job("chat-0000", "wake", 301).unwrap();
		assert_eq!(store.sync_job_version("chat-0000", "wake").unwrap(), Some(302));
	}
}
