//! Host-side boundary between retained project chats and the task/check
//! authority.
use async_trait::async_trait;

/// Canonical identifiers resolved by host task enrollment. These values must
/// come from the authorized task, not the chat document or its worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskReviewBinding {
	pub device_id:     String,
	pub chat_id:       String,
	pub checkout_id:   String,
	pub tenant:        String,
	pub task_id:       String,
	pub repository_id: String,
	pub reference:     String,
	pub head_sha:      String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckerVerdict {
	Passed,
	Failed,
	AwaitingReview,
	Errored,
}

/// Verifier output from an authenticated Caretaker publication. The QA
/// dashboard projection does not carry the authorized task binding and
/// cannot construct this output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedCheckerEvidence {
	pub binding:  TaskReviewBinding,
	pub run_id:   String,
	pub producer: String,
	pub verdict:  CheckerVerdict,
}

#[derive(Debug, Clone)]
pub struct TaskReview {
	pub authorized_task: TaskReviewBinding,
	pub evidence:        Option<VerifiedCheckerEvidence>,
}

/// Engine hosts may attach their existing enrolled task authority and QA
/// publisher verifier. Worktree files and wire requests never supply this
/// implementation, and default daemon assembly leaves it absent.
#[async_trait]
pub trait TaskReviewAuthority: Send + Sync {
	async fn review_for_chat(&self, device_id: &str, chat_id: &str) -> Option<TaskReview>;
}

impl TaskReview {
	pub(crate) fn passes_current(
		&self,
		device_id: &str,
		chat_id: &str,
		checkout_id: &str,
		branch: &str,
		head_sha: &str,
	) -> bool {
		let task = &self.authorized_task;
		let valid_sha =
			matches!(head_sha.len(), 40 | 64) && head_sha.bytes().all(|byte| byte.is_ascii_hexdigit());
		valid_sha
			&& task.device_id == device_id
			&& task.chat_id == chat_id
			&& task.checkout_id == checkout_id
			&& !task.tenant.trim().is_empty()
			&& !task.task_id.trim().is_empty()
			&& !task.repository_id.trim().is_empty()
			&& task.reference.strip_prefix("refs/heads/") == Some(branch)
			&& task.head_sha == head_sha
			&& self.evidence.as_ref().is_some_and(|evidence| {
				evidence.binding == *task
					&& evidence.verdict == CheckerVerdict::Passed
					&& !evidence.run_id.trim().is_empty()
					&& !evidence.producer.trim().is_empty()
			})
	}
}
