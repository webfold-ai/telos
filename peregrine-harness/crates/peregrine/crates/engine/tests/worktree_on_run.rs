//! Host-side worktree materialization: a Run command carrying a
//! `WorktreeSpec` creates the isolated worktree on the HOST at drain time
//! (the durable replacement for the composer's old blocking CreateWorktree
//! relay RPC), runs there, and stamps the chat row's cwd + `peregrine/<name>`
//! branch. A second spec-carrying Run for the same chat REUSES the checkout
//! instead of minting another.

use std::{
	path::PathBuf,
	process::Command,
	sync::{Arc, Mutex},
	time::Duration,
};

use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use peregrine_agent_harness::{Harness, HarnessError, RunControls};
use peregrine_doc::{MessageRole, MessageStatus, SessionCommandPayload, SessionMessageEntry};
use peregrine_engine::{
	EngineCore, HarnessRegistry,
	task_review::{
		CheckerVerdict, TaskReview, TaskReviewAuthority, TaskReviewBinding, VerifiedCheckerEvidence,
	},
};
use peregrine_proto::{
	AgentEvent, DoneStatus, HarnessId, Model, ProjectActionDraft, ProjectActionIcon, ReasoningLevel,
	RunRequest, SandboxLevel, SteeringMode, WorktreeSpec,
};

const CHAT: &str = "chat-worktree-run";

type ReviewPause = (tokio::sync::oneshot::Sender<()>, tokio::sync::oneshot::Receiver<()>);

#[derive(Default)]
struct FixtureReviewAuthority {
	reviews: std::collections::BTreeMap<String, TaskReview>,
	pause:   Mutex<Option<ReviewPause>>,
}

#[async_trait]
impl TaskReviewAuthority for FixtureReviewAuthority {
	async fn review_for_chat(&self, device_id: &str, chat_id: &str) -> Option<TaskReview> {
		let pause = self.pause.lock().unwrap().take();
		if let Some((entered, resume)) = pause {
			entered.send(()).ok()?;
			resume.await.ok()?;
		}
		self
			.reviews
			.get(chat_id)
			.filter(|review| review.authorized_task.device_id == device_id)
			.cloned()
	}
}

/// Completes a one-line turn and records the cwd each run spawned with.
struct RecordingHarness {
	cwds: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Harness for RecordingHarness {
	fn id(&self) -> HarnessId {
		HarnessId::Mock
	}

	fn display_name(&self) -> &str {
		"Recorder"
	}

	fn supports_steering(&self) -> bool {
		false
	}

	fn steering_mode(&self) -> SteeringMode {
		SteeringMode::TurnBoundary
	}

	fn reasoning_levels(&self) -> &[ReasoningLevel] {
		&[ReasoningLevel::Medium]
	}

	async fn models(&self) -> Result<Vec<Model>, HarnessError> {
		Ok(vec![])
	}

	async fn run(
		&self,
		request: RunRequest,
		_controls: RunControls,
	) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
		self.cwds.lock().unwrap().push(request.cwd.clone());
		let events: Vec<Result<AgentEvent, HarnessError>> = vec![
			Ok(AgentEvent::SessionStarted {
				harness:              HarnessId::Mock,
				model:                "mock-1".into(),
				tools:                vec![],
				cwd:                  request.cwd.clone(),
				session_id:           "sess-wt".into(),
				assistant_message_id: "a-1".into(),
			}),
			Ok(AgentEvent::TextDelta { text: format!("ack: {}", request.prompt) }),
			Ok(AgentEvent::Done {
				status:     DoneStatus::Completed,
				result:     None,
				error:      None,
				session_id: Some("sess-wt".into()),
			}),
		];
		Ok(futures::stream::iter(events).boxed())
	}
}

async fn wait_for<F>(mut predicate: F, what: &str)
where
	F: FnMut() -> bool,
{
	let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
	while !predicate() {
		assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
		tokio::time::sleep(Duration::from_millis(15)).await;
	}
}

fn complete_assistant_count(core: &EngineCore) -> usize {
	completed_turns(core, CHAT)
}

fn completed_turns(core: &EngineCore, chat_id: &str) -> usize {
	let entries: Vec<SessionMessageEntry> = core
		.doc_host
		.open(chat_id)
		.ok()
		.and_then(|h| h.doc().read_entries().ok())
		.unwrap_or_default();
	entries
		.iter()
		.filter(|e| e.role == MessageRole::Assistant && e.status == Some(MessageStatus::Complete))
		.count()
}

fn run_payload(message_id: &str, repo_path: &str, space_id: Option<&str>) -> SessionCommandPayload {
	SessionCommandPayload::Run {
		request:    RunRequest {
			mcp:           None,
			prompt:        "isolated please".into(),
			harness:       None,
			model:         None,
			reasoning:     None,
			model_options: Default::default(),
			// Fallback for hosts that predate the spec: the repo's own folder.
			cwd:           repo_path.into(),
			sandbox:       SandboxLevel::WorkspaceWrite,
			auto_approve:  true,
			attachments:   Vec::new(),
			resume:        None,
			worktree:      Some(WorktreeSpec {
				repo_path: repo_path.into(),
				base:      "main".into(),
				space_id:  space_id.map(str::to_string),
			}),
		},
		message_id: message_id.into(),
	}
}

fn git(cwd: &std::path::Path, args: &[&str]) {
	let out = Command::new("git")
		.args(args)
		.current_dir(cwd)
		.output()
		.expect("git runs");
	assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
}

#[tokio::test(flavor = "multi_thread")]
async fn run_with_worktree_spec_materializes_on_host_and_reuses() {
	check_worktree_setup_and_reuse(false).await;
	#[cfg(unix)]
	check_worktree_setup_and_reuse(true).await;
}

async fn check_worktree_setup_and_reuse(use_project_symlink: bool) {
	let tmp = tempfile::tempdir().unwrap();
	// Canonicalize: git records canonical paths in worktree gitdir links, and
	// macOS tempdirs live behind the /var → /private/var symlink.
	let tmp_path = tmp.path().canonicalize().unwrap();
	let worktrees_root = tmp_path.join("worktrees");
	unsafe { std::env::set_var("PEREGRINE_WORKTREES_DIR", &worktrees_root) };

	let repo_dir = tmp_path.join("repo");
	std::fs::create_dir_all(&repo_dir).unwrap();
	git(&repo_dir, &["init", "-b", "main"]);
	git(&repo_dir, &["config", "user.email", "t@example.com"]);
	git(&repo_dir, &["config", "user.name", "Test"]);
	std::fs::write(repo_dir.join("README.md"), "hello\n").unwrap();
	git(&repo_dir, &["add", "."]);
	git(&repo_dir, &["commit", "-m", "init"]);
	let repo_path = repo_dir.to_string_lossy().to_string();
	#[cfg(unix)]
	let project_dir = if use_project_symlink {
		let project_dir = tmp_path.join("project-link");
		std::os::unix::fs::symlink(&repo_dir, &project_dir).unwrap();
		assert_ne!(project_dir, repo_dir);
		assert_eq!(project_dir.canonicalize().unwrap(), repo_dir);
		project_dir
	} else {
		repo_dir.clone()
	};
	#[cfg(not(unix))]
	let project_dir = {
		assert!(!use_project_symlink);
		repo_dir.clone()
	};

	let cwds: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
	let registry = HarnessRegistry::new();
	registry.register(Arc::new(RecordingHarness { cwds: cwds.clone() }));
	let core =
		EngineCore::assemble(&tmp_path.join("data"), Arc::new(registry), HarnessId::Mock, None)
			.expect("engine core assembles");
	core
		.workspace
		.create_space(
			"space-worktree-run",
			&core.device_id,
			&project_dir.to_string_lossy(),
			Some("Repo".into()),
			true,
		)
		.expect("create project");
	// Save through the same RPC as the editor: the Space may use an alias
	// while the queued WorktreeSpec carries the canonical repository path.
	let client = peregrine_rpc::memory_client(core.rpc_service());
	client
        .call(
            peregrine_rpc::methods::UPSERT_PROJECT_ACTION,
            serde_json::json!({
                "spaceId": "space-worktree-run",
                "action": ProjectActionDraft {
                    name: "Setup".into(),
                    command: "printf '%s' \"$PEREGRINE_PROJECT_ROOT\" > setup-project-root; printf '%s' \"$PEREGRINE_WORKTREE_PATH\" > setup-worktree-path; printf setup > setup-marker".into(),
                    icon: ProjectActionIcon::Configure,
                    run_on_worktree_create: true,
                }
            }),
        )
        .await
        .expect("save setup Action");

	// Mirror the composer: createChat lands first (cwd-less; the engine
	// resolves the project folder), then the queued Run carries the spec.
	client
		.call(
			peregrine_rpc::methods::MUTATE,
			serde_json::json!({
				 "op": "createChat",
				 "chatId": CHAT,
				 "spaceId": "space-worktree-run",
				 "deviceId": core.device_id,
			}),
		)
		.await
		.expect("createChat");
	// Pre-title so the auto-titler's harness request stays out of the flow.
	core
		.workspace
		.rename_chat(CHAT, "Pre-titled")
		.expect("rename chat");

	let first_command = core
		.doc_host
		.queue_command(CHAT, run_payload("msg-wt-1", &repo_path, Some("space-worktree-run")))
		.expect("queue run command");
	wait_for(|| complete_assistant_count(&core) == 1, "first turn").await;

	let first_cwd = cwds.lock().unwrap().first().cloned().expect("run recorded");
	assert_ne!(
		first_cwd, repo_path,
		"the run must execute in a fresh worktree, not the repo folder"
	);
	let first = PathBuf::from(&first_cwd);
	assert!(
		first.starts_with(&worktrees_root),
		"worktree lands under the worktrees root: {first_cwd}"
	);
	assert!(first.join(".git").is_file(), "a linked worktree has a .git FILE");
	let setup = core
		.project_actions
		.take_setup_handoff(&first_command, CHAT)
		.expect("fresh worktree setup handoff");
	assert!(setup.setup_error.is_none(), "setup failed: {:?}", setup.setup_error);
	assert!(setup.setup_action.is_some());
	wait_for(|| first.join("setup-marker").is_file(), "setup Action").await;
	assert_eq!(std::fs::read_to_string(first.join("setup-project-root")).unwrap(), repo_path);
	assert_eq!(std::fs::read_to_string(first.join("setup-worktree-path")).unwrap(), first_cwd);
	// Reusing this checkout must not execute setup a second time.
	std::fs::remove_file(first.join("setup-marker")).unwrap();

	// The chat row follows: cwd repointed at the worktree, branch stamped
	// with the actual peregrine/<name> (the composer only knew the base).
	let chat = core
		.workspace
		.chat(CHAT)
		.expect("read chat row")
		.expect("chat row exists");
	assert_eq!(chat.cwd.as_deref(), Some(first_cwd.as_str()));
	let branch = chat.branch.expect("branch stamped");
	assert!(branch.starts_with("peregrine/"), "stamped branch is the worktree's own: {branch}");

	// A duplicate spec-carrying Run (client retry) REUSES the checkout.
	let second_command = core
		.doc_host
		.queue_command(CHAT, run_payload("msg-wt-2", &repo_path, Some("space-worktree-run")))
		.expect("queue second run");
	wait_for(|| complete_assistant_count(&core) == 2, "second turn").await;
	let second_cwd = cwds.lock().unwrap().get(1).cloned().expect("second run");
	assert_eq!(second_cwd, first_cwd, "a second Run with the spec must reuse the chat's worktree");
	let minted = std::fs::read_dir(worktrees_root.join("repo"))
		.map(|entries| entries.count())
		.unwrap_or(0);
	assert_eq!(minted, 1, "exactly one worktree minted for the chat");
	let reused = core
		.project_actions
		.take_setup_handoff(&second_command, CHAT)
		.expect("reuse completion handoff");
	assert!(reused.setup_action.is_none(), "setup must not run on reuse");
	assert!(reused.setup_error.is_none());
	assert!(!first.join("setup-marker").exists());

	let second_chat = "chat-worktree-review";
	client
		.call(
			peregrine_rpc::methods::MUTATE,
			serde_json::json!({
				 "op": "createChat", "chatId": second_chat, "deviceId": core.device_id,
				 "spaceId": "space-worktree-run",
			}),
		)
		.await
		.expect("create second project chat");
	core
		.workspace
		.rename_chat(second_chat, "Second project chat")
		.unwrap();
	core
		.doc_host
		.queue_command(
			second_chat,
			run_payload("msg-wt-other", &repo_path, Some("space-worktree-run")),
		)
		.expect("queue independent run");
	wait_for(|| completed_turns(&core, second_chat) == 1, "second chat turn").await;
	let other_chat = core.workspace.chat(second_chat).unwrap().unwrap();
	let other = PathBuf::from(other_chat.cwd.unwrap());
	assert_ne!(first, other);
	std::fs::write(first.join("review.json"), r#"{"status":"checked"}"#).unwrap();
	std::fs::write(other.join("second-only"), "separate write").unwrap();
	assert!(!other.join("review.json").exists());
	assert!(!first.join("second-only").exists());

	let first_outcome: serde_json::Value = client
		.call(peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME, serde_json::json!({"chatId":CHAT}))
		.await
		.expect("load first outcome");
	assert_eq!(first_outcome["review"], "awaitingReview");
	let original_head = first_outcome["currentHeadSha"].clone();
	assert_eq!(first_outcome["source"]["headSha"], original_head);
	let other_before: serde_json::Value = client
		.call(
			peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME,
			serde_json::json!({"chatId":second_chat}),
		)
		.await
		.expect("load second outcome");
	assert_eq!(other_before["currentHeadSha"], original_head);
	let binding = |chat_id: &str, task: &str, row: &serde_json::Value| TaskReviewBinding {
		device_id:     core.device_id.clone(),
		chat_id:       chat_id.into(),
		checkout_id:   row["source"]["checkoutId"].as_str().unwrap().into(),
		tenant:        "fixture-tenant".into(),
		task_id:       task.into(),
		repository_id: "fixture-repository".into(),
		reference:     format!("refs/heads/{}", row["source"]["branch"].as_str().unwrap()),
		head_sha:      row["currentHeadSha"].as_str().unwrap().into(),
	};
	let first_task = binding(CHAT, "task-first", &first_outcome);
	let other_task = binding(second_chat, "task-second", &other_before);
	let evidence = |binding| VerifiedCheckerEvidence {
		binding,
		run_id: "fixture-qa-run".into(),
		producer: "fixture-caretaker".into(),
		verdict: CheckerVerdict::Passed,
	};
	// Keep every other field identical to the second task, including
	// repository, checkout and SHA. A different task ID alone must fail.
	let wrong_task = TaskReviewBinding { task_id: first_task.task_id.clone(), ..other_task.clone() };
	let first_review = TaskReview {
		authorized_task: first_task.clone(),
		evidence:        Some(evidence(first_task)),
	};
	let first_authority = Arc::new(FixtureReviewAuthority {
		reviews: [
			(CHAT.into(), first_review.clone()),
			(second_chat.into(), TaskReview {
				authorized_task: other_task.clone(),
				evidence:        Some(evidence(wrong_task)),
			}),
		]
		.into(),
		..Default::default()
	});
	let core = core.with_task_review_authority(first_authority.clone());
	let verified = peregrine_rpc::memory_client(core.rpc_service());
	let dirty: serde_json::Value = verified
		.call(peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME, serde_json::json!({"chatId":CHAT}))
		.await
		.unwrap();
	assert_eq!(dirty["review"], "awaitingReview");
	for path in [&first, &other] {
		for name in
			["setup-marker", "setup-project-root", "setup-worktree-path", "review.json", "second-only"]
		{
			let file = path.join(name);
			if file.is_file() {
				std::fs::remove_file(file).unwrap();
			}
		}
	}
	let checked: serde_json::Value = verified
		.call(peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME, serde_json::json!({"chatId":CHAT}))
		.await
		.unwrap();
	assert_eq!(checked["review"], "checked");
	assert_eq!(checked["currentHeadSha"], original_head);

	// Leave the old checkout intact while the chat moves during review.
	let (entered, wait_entered) = tokio::sync::oneshot::channel();
	let (resume, wait_resume) = tokio::sync::oneshot::channel();
	*first_authority.pause.lock().unwrap() = Some((entered, wait_resume));
	let (retargeted, ()) = tokio::join!(
		tokio::time::timeout(
			std::time::Duration::from_secs(10),
			verified.call(
				peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME,
				serde_json::json!({"chatId":CHAT}),
			),
		),
		async {
			tokio::time::timeout(std::time::Duration::from_secs(5), wait_entered)
				.await
				.expect("authority was called")
				.expect("authority announced entry");
			assert!(core.workspace.set_chat_cwd(CHAT, &repo_path).unwrap());
			resume.send(()).expect("release authority");
		},
	);
	let retargeted = retargeted
		.expect("retargeted worktree outcome RPC completed")
		.expect("worktree outcome RPC succeeded");
	assert!(retargeted.is_null(), "obsolete association must be withheld");
	assert!(core.workspace.set_chat_cwd(CHAT, &first_cwd).unwrap());
	let mismatched: serde_json::Value = verified
		.call(
			peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME,
			serde_json::json!({"chatId":second_chat}),
		)
		.await
		.unwrap();
	assert_eq!(mismatched["review"], "awaitingReview");
	assert_eq!(mismatched["currentHeadSha"], original_head);
	drop(verified);
	std::fs::write(other.join("second-only"), "separate write").unwrap();
	git(&other, &["add", "second-only"]);
	git(&other, &["commit", "-m", "advance only the second checkout"]);
	drop(client);
	core.shutdown().await;
	drop(core);

	let reopened = EngineCore::assemble(
		&tmp_path.join("data"),
		Arc::new(HarnessRegistry::new()),
		HarnessId::Mock,
		None,
	)
	.expect("reopen engine");
	let client = peregrine_rpc::memory_client(reopened.rpc_service());
	let first_after: serde_json::Value = client
		.call(peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME, serde_json::json!({"chatId":CHAT}))
		.await
		.expect("reopen first outcome");
	let other_after: serde_json::Value = client
		.call(
			peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME,
			serde_json::json!({"chatId":second_chat}),
		)
		.await
		.expect("reopen second outcome");
	assert_eq!(first_outcome, first_after);
	assert_eq!(other_after["review"], "checkoutChanged");
	assert_eq!(other_after["source"]["headSha"], original_head);
	assert_ne!(other_after["currentHeadSha"], original_head);
	assert_ne!(first_after["source"]["checkoutId"], other_after["source"]["checkoutId"]);
	assert!(
		client
			.call(
				peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME,
				serde_json::json!({"chatId":"missing"}),
			)
			.await
			.is_err()
	);
	let stale_authority = Arc::new(FixtureReviewAuthority {
		reviews: [
			(CHAT.into(), first_review),
			(second_chat.into(), TaskReview {
				authorized_task: other_task.clone(),
				evidence:        Some(evidence(other_task)),
			}),
		]
		.into(),
		..Default::default()
	});
	let reopened = reopened.with_task_review_authority(stale_authority);
	let verified = peregrine_rpc::memory_client(reopened.rpc_service());
	let first_reopened: serde_json::Value = verified
		.call(peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME, serde_json::json!({"chatId":CHAT}))
		.await
		.unwrap();
	let stale_reopened: serde_json::Value = verified
		.call(
			peregrine_rpc::methods::GET_CHAT_WORKTREE_OUTCOME,
			serde_json::json!({"chatId":second_chat}),
		)
		.await
		.unwrap();
	assert_eq!(first_reopened["review"], "checked");
	assert_eq!(stale_reopened["review"], "awaitingReview");
	assert_ne!(stale_reopened["currentHeadSha"], original_head);
	drop(verified);
	drop(client);
	reopened.shutdown().await;
}
