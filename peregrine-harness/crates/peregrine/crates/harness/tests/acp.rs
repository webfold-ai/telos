//! AcpHarness integration tests against the fake ACP agent in
//! `tests/fixtures/fake-acp.sh` (no real agent binary involved).
//!
//! Item 283: the public tree ships one ACP harness (Pi). Tests that were
//! pinned to the retired niche harnesses (Antigravity, Devin, Hermes, Grok)
//! were removed here: their descriptor identities, sign-in flows, model
//! grouping and subagent trackers no longer exist in this tree, so they could
//! only assert stub behaviour. The Cursor shim suite is tracked separately
//! (item 307) and is not part of this file.

#![cfg(unix)]

use std::{path::PathBuf, time::Duration};

use futures::StreamExt;
use peregrine_agent_harness::{AcpHarness, CancellationToken, Harness, RunControls, SteerMessage};
use peregrine_proto::{
	AgentEvent, DoneStatus, HarnessId, ReasoningLevel, RunRequest, SandboxLevel, SteeringMode,
	TodoItem, ToolCall, UserInputAnswer,
};
use tokio::sync::{mpsc, oneshot};

fn fixture_path() -> PathBuf {
	let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
		.join("tests")
		.join("fixtures")
		.join("fake-acp.sh");
	#[cfg(unix)]
	{
		use std::os::unix::fs::PermissionsExt;
		let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
	}
	path
}

fn harness() -> AcpHarness {
	AcpHarness::pi().with_executable(fixture_path())
}

fn request(prompt: &str) -> RunRequest {
	RunRequest {
		mcp:           None,
		prompt:        prompt.into(),
		harness:       None,
		model:         Some("grok-4.5".into()),
		reasoning:     None,
		model_options: serde_json::Map::new(),
		cwd:           "/tmp".into(),
		sandbox:       SandboxLevel::WorkspaceWrite,
		auto_approve:  true,
		attachments:   Vec::new(),
		worktree:      None,
		resume:        None,
	}
}

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
	let (steer_tx, steer_rx) = mpsc::channel(8);
	let token = CancellationToken::new();
	let controls = RunControls {
		execution_lease: None,
		request_input:   Box::new(move |questions| {
			let (tx, rx) = oneshot::channel();
			let answers: Vec<UserInputAnswer> = questions
				.iter()
				.map(|q| UserInputAnswer { question_id: q.id.clone(), labels: vec!["Yes".into()] })
				.collect();
			let _ = tx.send(answers);
			rx
		}),
		steering:        steer_rx,
		interrupt:       token.clone(),
	};
	(controls, steer_tx, token)
}

async fn run_to_end(
	harness: &AcpHarness,
	req: RunRequest,
	controls: RunControls,
) -> Vec<AgentEvent> {
	let stream = harness.run(req, controls).await.expect("run starts");
	tokio::time::timeout(
		Duration::from_secs(10),
		stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
	)
	.await
	.expect("run finished in time")
}

fn dones(events: &[AgentEvent]) -> Vec<(DoneStatus, Option<String>)> {
	events
		.iter()
		.filter_map(|e| match e {
			AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
			_ => None,
		})
		.collect()
}

#[tokio::test]
async fn happy_path_maps_chunks_tools_diffs_plans_and_commands() {
	let (controls, _steer, _token) = controls();
	let events = run_to_end(&harness(), request("scenario:happy"), controls).await;

	// SessionStarted from session/new's id.
	assert!(
		events.iter().any(|e| matches!(
			 e,
			 AgentEvent::SessionStarted { harness, session_id, cwd, .. }
				  if *harness == /*NICHE*/HarnessId::Pi && session_id == "s-1" && cwd == "/tmp"
		)),
		"{events:?}"
	);

	// Initialize-advertised commands surface before the turn.
	let commands: Vec<_> = events
		.iter()
		.filter_map(|e| match e {
			AgentEvent::AvailableCommands { commands } => Some(commands.clone()),
			_ => None,
		})
		.collect();
	assert_eq!(commands.len(), 2, "{events:?}");
	assert_eq!(commands[0][0].name, "compact");
	assert_eq!(commands[0][1].input_hint.as_deref(), Some("the goal"));
	// Mid-run advertisement replaces the list.
	assert_eq!(commands[1][0].name, "deep-research");

	// Chunks; the wrong-session and non-text chunks never surface.
	assert!(events.contains(&AgentEvent::TextDelta { text: "Hello".into() }));
	assert!(events.contains(&AgentEvent::ReasoningDelta { text: "thinking".into() }));
	assert!(
		!events
			.iter()
			.any(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("WRONG"))),
		"{events:?}"
	);

	// Execute tool: pending opens the call, the completed update resolves it
	// with capped multi-line output (newlines preserved verbatim).
	assert!(events.contains(&AgentEvent::ToolCall {
		id:   "t1".into(),
		call: ToolCall::Exec { command: "cargo test -p peregrine-desktop-harness".into() },
	}));
	let exec_output = events
		.iter()
		.find_map(|e| match e {
			AgentEvent::ToolResult { id, is_error: false, output: Some(output), .. } if id == "t1" => {
				Some(output.clone())
			},
			_ => None,
		})
		.expect("exec output present");
	assert!(exec_output.starts_with("   Compiling peregrine-agent-harness"));
	assert_eq!(exec_output.lines().count(), 6, "{exec_output:?}");

	// Edit tool: single-shot completed call carries the inline diff.
	assert!(events.contains(&AgentEvent::ToolCall {
		id:   "t2".into(),
		call: ToolCall::EditFile {
			path:       "/w/src/resolve.rs".into(),
			old_string: None,
			new_string: None,
		},
	}));
	let diff = events
		.iter()
		.find_map(|e| match e {
			AgentEvent::ToolResult { id, diff: Some(diff), .. } if id == "t2" => Some(diff.clone()),
			_ => None,
		})
		.expect("edit diff present");
	assert_eq!(diff.path, "/w/src/resolve.rs");
	assert!(
		diff
			.old_text
			.as_deref()
			.is_some_and(|t| t.contains(".filter(|p| p.exists())")),
		"{diff:?}"
	);
	assert!(diff.new_text.contains("split_paths"), "{diff:?}");

	// Plan → stable todo chip.
	assert!(events.contains(&AgentEvent::ToolCall {
		id:   "acp-plan".into(),
		call: ToolCall::Todo {
			items: vec![TodoItem { text: "read".into(), done: true }, TodoItem {
				text: "fix".into(),
				done: false,
			},],
		},
	}));

	// Context occupancy has a dedicated event; billing usage stays separate.
	assert!(events.contains(&AgentEvent::ContextUsage { tokens: Some(1200), window: Some(500000) }));
	assert!(!events.iter().any(|e| matches!(e, AgentEvent::Usage { .. })));

	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn config_options_apply_requested_model_and_effort() {
	let (controls, _steer, _token) = controls();
	let mut req = request("scenario:config");
	req.reasoning = Some(peregrine_proto::ReasoningLevel::Medium);
	let events = run_to_end(&harness(), req, controls).await;
	// The fixture answers refusal unless BOTH set_config_option calls
	// (model grok-4.5, effort medium) arrived before the prompt.
	assert!(events.contains(&AgentEvent::TextDelta { text: "configured".into() }), "{events:?}");
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn resumed_first_class_model_is_switched_before_prompt() {
	let (controls, _steer, _token) = controls();
	let mut req = request("scenario:model-api");
	req.resume = Some("existing-grok-session".into());
	let events = run_to_end(&harness(), req, controls).await;
	assert!(events.contains(&AgentEvent::TextDelta { text: "model switched".into() }), "{events:?}");
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn permission_requests_auto_accept_the_preferred_allow_option() {
	let (controls, _steer, _token) = controls();
	let events = run_to_end(&harness(), request("scenario:permission"), controls).await;
	// The fixture answers refusal unless the harness selected "always".
	assert!(events.contains(&AgentEvent::TextDelta { text: "approved".into() }));
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn steering_extension_injects_mid_turn() {
	let (controls, steer, _token) = controls();
	let harness = harness();
	let stream = harness
		.run(request("scenario:steer-ext"), controls)
		.await
		.expect("run starts");
	let events = tokio::time::timeout(Duration::from_secs(10), async move {
		let mut events = Vec::new();
		let mut stream = stream;
		while let Some(ev) = stream.next().await {
			let ev = ev.expect("stream event");
			if matches!(ev, AgentEvent::TextDelta { ref text } if text == "first") {
				steer
					.send(SteerMessage { prompt: "redirect please".into(), message_id: None })
					.await
					.expect("steer sent");
			}
			events.push(ev);
		}
		events
	})
	.await
	.expect("run finished in time");

	assert!(
		events
			.iter()
			.any(|e| matches!(e, AgentEvent::Steered { .. })),
		"{events:?}"
	);
	assert!(events.contains(&AgentEvent::TextDelta { text: "steered".into() }));
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

/// The steering response racing the turn's own end: the injection landed in
/// the dying turn, and the prompt response reached the wire first. The
/// boundary must still be emitted BEFORE the Done — a Steered after Done
/// re-armed the consumer (parked session → Working) with no next turn and no
/// Done ever coming (the stranded-Working / eternal-timer bug).
#[tokio::test]
async fn steer_racing_the_turn_end_never_emits_steered_after_done() {
	let (controls, steer, _token) = controls();
	let harness = harness();
	let stream = harness
		.run(request("scenario:steer-race"), controls)
		.await
		.expect("run starts");
	let events = tokio::time::timeout(Duration::from_secs(10), async move {
		let mut events = Vec::new();
		let mut stream = stream;
		while let Some(ev) = stream.next().await {
			let ev = ev.expect("stream event");
			if matches!(ev, AgentEvent::TextDelta { ref text } if text == "first") {
				steer
					.send(SteerMessage { prompt: "redirect please".into(), message_id: None })
					.await
					.expect("steer sent");
			}
			events.push(ev);
		}
		events
	})
	.await
	.expect("run finished in time");

	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)], "{events:?}");
	let steered = events
		.iter()
		.position(|e| matches!(e, AgentEvent::Steered { .. }))
		.expect("steer landed in the turn: a Steered boundary must exist");
	let done = events
		.iter()
		.position(|e| matches!(e, AgentEvent::Done { .. }))
		.expect("checked above");
	assert!(steered < done, "Steered after Done strands the session: {events:?}");
}

#[tokio::test]
async fn rejected_steer_queues_and_delivers_at_the_turn_boundary() {
	let (controls, steer, _token) = controls();
	let harness = harness();
	let stream = harness
		.run(request("scenario:steer-queue"), controls)
		.await
		.expect("run starts");
	let events = tokio::time::timeout(Duration::from_secs(10), async move {
		let mut events = Vec::new();
		let mut stream = stream;
		let mut steer = Some(steer);
		while let Some(ev) = stream.next().await {
			let ev = ev.expect("stream event");
			if matches!(ev, AgentEvent::TextDelta { ref text } if text == "first")
				&& let Some(steer) = &steer
			{
				steer
					.send(SteerMessage { prompt: "redirect please".into(), message_id: None })
					.await
					.expect("steer sent");
			}
			// Close the mailbox once the boundary turn streams so the
			// persistent session winds down and the stream ends.
			if matches!(ev, AgentEvent::TextDelta { ref text } if text == "boundary") {
				steer = None;
			}
			events.push(ev);
		}
		events
	})
	.await
	.expect("run finished in time");

	// First turn completes, then the queued steer becomes the boundary turn.
	assert_eq!(
		dones(&events),
		vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
		"{events:?}"
	);
	assert!(
		events
			.iter()
			.any(|e| matches!(e, AgentEvent::Steered { .. })),
		"{events:?}"
	);
	assert!(events.contains(&AgentEvent::TextDelta { text: "boundary".into() }));
}

#[tokio::test]
async fn interrupt_sends_session_cancel_and_ends_interrupted() {
	let (controls, _steer, token) = controls();
	let harness = harness();
	let stream = harness
		.run(request("scenario:interrupt"), controls)
		.await
		.expect("run starts");
	let events = tokio::time::timeout(Duration::from_secs(10), async move {
		let mut events = Vec::new();
		let mut stream = stream;
		while let Some(ev) = stream.next().await {
			let ev = ev.expect("stream event");
			if matches!(ev, AgentEvent::TextDelta { ref text } if text == "working") {
				token.cancel();
			}
			events.push(ev);
		}
		events
	})
	.await
	.expect("run finished in time");
	assert_eq!(dones(&events), vec![(DoneStatus::Interrupted, None)]);
}

#[tokio::test]
async fn wedged_agent_escalates_to_signals_and_still_ends_interrupted() {
	let (controls, _steer, token) = controls();
	let harness = harness().with_graces(Duration::from_millis(100), Duration::from_millis(200));
	let stream = harness
		.run(request("scenario:wedge"), controls)
		.await
		.expect("run starts");
	let events = tokio::time::timeout(Duration::from_secs(10), async move {
		let mut events = Vec::new();
		let mut stream = stream;
		while let Some(ev) = stream.next().await {
			let ev = ev.expect("stream event");
			if matches!(ev, AgentEvent::TextDelta { ref text } if text == "working") {
				token.cancel();
			}
			events.push(ev);
		}
		events
	})
	.await
	.expect("escalation reaped the child in time");
	let dones = dones(&events);
	assert_eq!(dones.len(), 1, "{events:?}");
	assert_eq!(dones[0].0, DoneStatus::Interrupted);
}

#[tokio::test]
async fn refusal_maps_to_an_errored_done() {
	let (controls, _steer, _token) = controls();
	let events = run_to_end(&harness(), request("scenario:refusal"), controls).await;
	let dones = dones(&events);
	assert_eq!(dones.len(), 1);
	assert_eq!(dones[0].0, DoneStatus::Errored);
	assert!(dones[0].1.as_deref().unwrap_or("").contains("refused"));
}

#[tokio::test]
async fn resume_loads_the_session_and_drops_replayed_history() {
	let (controls, _steer, _token) = controls();
	let mut req = request("scenario:resumed");
	req.resume = Some("s-loaded".into());
	let events = run_to_end(&harness(), req, controls).await;
	// The 600-update replay is drained without surfacing…
	assert!(
		!events
			.iter()
			.any(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("old reply"))),
		"{events:?}"
	);
	// …the loaded session id sticks, and the live turn still streams.
	assert!(events.iter().any(|e| matches!(
		 e,
		 AgentEvent::SessionStarted { session_id, .. } if session_id == "s-loaded"
	)));
	assert!(events.contains(&AgentEvent::TextDelta { text: "back again".into() }));
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}
#[tokio::test]
async fn models_are_discovered_from_the_acp_session() {
	// ACP is the source of truth: the fixture advertises a model config
	// option, so the picker list comes from the wire, not the static catalog.
	let harness = AcpHarness::pi().with_executable(fixture_path());
	let models = harness.models().await.expect("discovery");
	let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
	assert_eq!(ids, vec!["grok-4-fast", "grok-4.5"], "{models:?}");
	// Unmatched ids inherit the probe session's thought_level ladder.
	assert_eq!(
		models[0].reasoning_levels,
		vec![
			peregrine_proto::ReasoningLevel::Low,
			peregrine_proto::ReasoningLevel::Medium,
			peregrine_proto::ReasoningLevel::High,
		],
		"{models:?}"
	);
	assert_eq!(models[0].description.as_deref(), Some("Fast tier"));
	// Cached: a second call returns the same list without respawning.
	let again = harness.models().await.expect("cached");
	assert_eq!(again, models);
}

#[tokio::test]
async fn models_fall_back_to_the_static_catalog_when_the_probe_fails() {
	// An agent that exists but cannot speak ACP: the discovery probe fails
	// after launch, and the static catalog is served instead.
	use std::os::unix::fs::PermissionsExt;
	let dir = tempfile::tempdir().unwrap();
	let broken = dir.path().join("broken-pi-acp");
	std::fs::write(&broken, "#!/bin/sh\nexit 1\n").unwrap();
	std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
	let harness = AcpHarness::pi().with_executable(broken);
	assert!(harness.installed());
	let models = harness.models().await.expect("static fallback");
	let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
	assert_eq!(ids, vec!["default"], "{models:?}");
}

#[tokio::test]
async fn missing_override_is_not_installed_and_fails_discovery() {
	// An override that points at nothing is not an installed agent: the
	// registry must not offer it, and discovery names the problem instead of
	// quietly serving a catalog for a binary that can never launch.
	let harness = AcpHarness::pi().with_executable("/nonexistent/never-a-pi-acp");
	assert!(!harness.installed());
	let err = harness.models().await.expect_err("missing override");
	assert!(matches!(err, peregrine_agent_harness::HarnessError::NotInstalled(_)), "{err:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn hung_handshake_errors_instead_of_spinning_forever() {
	// An agent that consumes stdin and never answers initialize — the
	// "thinking for minutes, then nothing" startup class (issue #93). The
	// run must end with a Done that names the timeout, not hang.
	use std::os::unix::fs::PermissionsExt;
	let dir = tempfile::tempdir().unwrap();
	let script = dir.path().join("hung-agent.sh");
	// sleep inherits the stdio pipes and holds them open without ever
	// answering — a true wedge, not a crash.
	std::fs::write(&script, "#!/bin/sh\nexec sleep 1000\n").unwrap();
	std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

	let harness = AcpHarness::pi()
		.with_executable(&script)
		.with_handshake_timeout(Duration::from_millis(300));
	let (controls, _steer, _token) = controls();
	let events = run_to_end(&harness, request("hi"), controls).await;
	let dones = dones(&events);
	assert_eq!(dones.len(), 1, "{events:?}");
	let (status, error) = &dones[0];
	assert_eq!(*status, DoneStatus::Errored);
	let error = error.as_deref().unwrap_or_default();
	assert!(error.contains("did not complete the ACP handshake"), "{error}");
}
#[test]
fn pi_descriptor_surface_matches_registry_expectations() {
	let pi = AcpHarness::pi();
	assert_eq!(pi.id(), HarnessId::Pi);
	assert_eq!(pi.display_name(), "Pi");
	assert!(pi.supports_steering());
	assert_eq!(pi.steering_mode(), SteeringMode::StepBoundary);
	assert_eq!(pi.reasoning_levels(), &[
		peregrine_proto::ReasoningLevel::Minimal,
		peregrine_proto::ReasoningLevel::Low,
		peregrine_proto::ReasoningLevel::Medium,
		peregrine_proto::ReasoningLevel::High,
		peregrine_proto::ReasoningLevel::XHigh,
		peregrine_proto::ReasoningLevel::Max,
	]);
}

#[tokio::test]
async fn an_agent_without_a_sign_in_method_refuses_a_default_sign_in() {
	let error = AcpHarness::pi()
		.with_executable(fixture_path())
		.sign_in(None, |_| {})
		.await
		.unwrap_err();
	assert!(error.to_string().contains("no sign-in flow"), "{error}");
}

/// `cli_command` runs the agent's CLI itself: the same program a launch
/// resolves, without the ACP server arguments.
#[cfg(not(windows))]
#[tokio::test]
async fn cli_command_runs_the_cli_without_the_server_arguments() {
	let fixture = fixture_path();
	let command = AcpHarness::pi()
		.with_executable(&fixture)
		.cli_command(&["login", "--device-auth"])
		.await
		.unwrap();
	let std = command.as_std();
	assert_eq!(std.get_program(), fixture.as_os_str());
	let args: Vec<_> = std
		.get_args()
		.map(|a| a.to_string_lossy().into_owned())
		.collect();
	assert_eq!(args, ["login", "--device-auth"]);
}

#[tokio::test]
async fn stale_prompt_complete_never_settles_a_newer_turn() {
	let (controls, _steer, _token) = controls();
	let mut stream = harness()
		.run(request("scenario:prompt-complete-stale"), controls)
		.await
		.expect("run starts");
	let events = tokio::time::timeout(Duration::from_secs(10), async {
		let mut events = Vec::new();
		while let Some(ev) = stream.next().await {
			let ev = ev.expect("stream event");
			let done = matches!(ev, AgentEvent::Done { .. });
			events.push(ev);
			if done {
				break;
			}
		}
		events
	})
	.await
	.expect("real response settled the turn");
	// Exactly one Done, AFTER the real content — the stale/foreign
	// completions (emitted before the 1s pause) must not have settled first,
	// and must not have marked the turn Interrupted.
	let text = events
		.iter()
		.position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "real answer"))
		.expect("real content precedes the settle");
	let done = events
		.iter()
		.position(|e| matches!(e, AgentEvent::Done { .. }))
		.expect("done");
	assert!(text < done, "{events:?}");
	assert!(matches!(&events[done], AgentEvent::Done { status: DoneStatus::Completed, .. }));
	// Grok-style `_meta` usage on the response is captured.
	assert!(events.contains(&AgentEvent::Usage { input_tokens: 9, output_tokens: 4 }));
}

fn pi_fixture() -> AcpHarness {
	AcpHarness::pi()
		.with_executable(
			PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-pi-acp.sh"),
		)
		.with_graces(Duration::from_millis(100), Duration::from_millis(150))
}

#[tokio::test]
async fn pi_crash_reports_status_and_stderr_once() {
	for (prompt, status, tail) in [
		("crash", "exit code 23", "last stderr context"),
		("signal-crash", "signal 9", "signal context"),
		("inherited-pipe-crash", "exit code 25", "inherited pipe context"),
	] {
		let (controls, _steer, _) = controls();
		let events = run_to_end(&pi_fixture(), request(prompt), controls).await;
		let done = dones(&events);
		assert_eq!(done.len(), 1);
		assert_eq!(done[0].0, DoneStatus::Errored);
		let error = done[0].1.as_deref().unwrap();
		assert!(error.contains(status) && error.contains(tail), "{error}");
	}
}

#[tokio::test]
async fn pi_idle_crash_then_load_preserves_session() {
	let (ctl, _steer, _) = controls();
	let events = run_to_end(&pi_fixture(), request("idle-crash"), ctl).await;
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
	let session = events
		.iter()
		.find_map(|event| match event {
			AgentEvent::Done { session_id, .. } => session_id.clone(),
			_ => None,
		})
		.unwrap();
	let (ctl, steer, _) = controls();
	drop(steer);
	let mut req = request("resumed");
	req.resume = Some(session);
	let events = run_to_end(&pi_fixture(), req, ctl).await;
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
	assert!(events.contains(&AgentEvent::TextDelta { text: "reply:resumed".into() }));
}

#[tokio::test]
async fn pi_failed_load_announces_lost_context() {
	let (ctl, steer, _) = controls();
	drop(steer);
	let mut req = request("fresh");
	req.resume = Some("missing".into());
	let events = run_to_end(&pi_fixture(), req, ctl).await;
	assert!(events.iter().any(
		|e| matches!(e, AgentEvent::Error { message } if message.contains("without the previous context"))
	));
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn pi_frames_and_model_effort_round_trip() {
	let (ctl, steer, _) = controls();
	drop(steer);
	let mut req = request("frames");
	req.model = Some("mock/model".into());
	req.reasoning = Some(ReasoningLevel::Max);
	let events = run_to_end(&pi_fixture(), req, ctl).await;
	assert!(
		events
			.iter()
			.any(|e| matches!(e, AgentEvent::TextDelta { text } if text.len() == 1024 * 1024 + 17))
	);
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
	assert_eq!(pi_fixture().models().await.unwrap()[0].id, "mock/model");
}

#[tokio::test]
async fn pi_error_stop_reason_is_failed() {
	let (ctl, steer, _) = controls();
	drop(steer);
	let events = run_to_end(&pi_fixture(), request("error"), ctl).await;
	assert_eq!(dones(&events)[0].0, DoneStatus::Errored);
}

#[tokio::test]
async fn pi_interrupt_error_and_duplicate_terminal_settle_once() {
	let (ctl, _steer, token) = controls();
	let mut stream = pi_fixture()
		.run(request("interrupt-error"), ctl)
		.await
		.unwrap();
	let events = tokio::time::timeout(Duration::from_secs(5), async {
		let mut events = Vec::new();
		while let Some(event) = stream.next().await {
			let event = event.unwrap();
			if matches!(&event, AgentEvent::TextDelta { text } if text == "working") {
				token.cancel();
			}
			events.push(event);
		}
		events
	})
	.await
	.unwrap();
	assert_eq!(dones(&events), vec![(DoneStatus::Interrupted, None)]);
}

#[tokio::test]
async fn pi_interrupt_kills_tool_process_group() {
	let (ctl, _steer, token) = controls();
	let mut stream = pi_fixture().run(request("tree"), ctl).await.unwrap();
	let mut tree_pids = Vec::new();
	let events = tokio::time::timeout(Duration::from_secs(5), async {
		let mut events = Vec::new();
		while let Some(event) = stream.next().await {
			let event = event.unwrap();
			if let AgentEvent::TextDelta { text } = &event
				&& let Some(pid) = text.strip_prefix("tree:")
			{
				tree_pids.push(pid.parse::<i32>().unwrap());
				token.cancel();
			}
			events.push(event);
		}
		events
	})
	.await
	.unwrap();
	assert_eq!(dones(&events), vec![(DoneStatus::Interrupted, None)]);
	assert_eq!(tree_pids.len(), 2);
	for pid in tree_pids {
		// A zombie awaiting the host reaper is dead; no tool may remain running.
		let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
		assert!(stat.is_empty() || stat.split_whitespace().nth(2) == Some("Z"), "{stat}");
	}
}

#[tokio::test]
async fn pi_rejected_model_config_keeps_default_and_runs_prompt() {
	let (ctl, steer, _) = controls();
	drop(steer);
	let mut req = request("config-rejected");
	req.model = Some("mock/reject".into());
	let events = run_to_end(&pi_fixture(), req, ctl).await;
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
	assert!(!events.iter().any(|e| matches!(e, AgentEvent::Error { .. })));
}

#[tokio::test]
async fn pi_dropping_stream_terminates_tool_tree() {
	let (ctl, _steer, _) = controls();
	let mut stream = pi_fixture().run(request("tree"), ctl).await.unwrap();
	let mut pids = Vec::new();
	tokio::time::timeout(Duration::from_secs(5), async {
		while pids.len() < 2 {
			if let AgentEvent::TextDelta { text } = stream.next().await.unwrap().unwrap()
				&& let Some(pid) = text.strip_prefix("tree:")
			{
				pids.push(pid.parse::<i32>().unwrap());
			}
		}
	})
	.await
	.unwrap();
	drop(stream);
	tokio::time::timeout(Duration::from_secs(5), async {
		loop {
			if pids.iter().all(|pid| {
				let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
				stat.is_empty() || stat.split_whitespace().nth(2) == Some("Z")
			}) {
				break;
			}
			tokio::time::sleep(Duration::from_millis(10)).await;
		}
	})
	.await
	.expect("consumer shutdown must terminate the tool tree");
}

fn robust_harness() -> AcpHarness {
	AcpHarness::pi().with_executable(
		PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-robust-acp.py"),
	)
}

#[tokio::test]
async fn noise_and_large_crlf_frame_preserve_the_complete_turn() {
	let (ctl, steer, _) = controls();
	drop(steer);
	let mut req = request("frames");
	req.model = None;
	req.cwd = std::env::temp_dir().display().to_string();
	let events = run_to_end(&robust_harness(), req, ctl).await;
	let text: String = events
		.iter()
		.filter_map(|event| match event {
			AgentEvent::TextDelta { text } => Some(text.as_str()),
			_ => None,
		})
		.collect();
	assert_eq!(text, "x".repeat(2 * 1024 * 1024));
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn queued_updates_are_drained_before_completion_under_backpressure() {
	let (ctl, steer, _) = controls();
	drop(steer);
	let mut req = request("burst");
	req.model = None;
	req.cwd = std::env::temp_dir().display().to_string();
	let mut stream = robust_harness().run(req, ctl).await.unwrap();
	// Fill both bounded queues before allowing the consumer to progress.
	tokio::time::sleep(Duration::from_millis(200)).await;
	let mut text = String::new();
	let mut completed = false;
	let mut done = 0;
	tokio::time::timeout(Duration::from_secs(5), async {
		while let Some(event) = stream.next().await {
			match event.unwrap() {
				AgentEvent::TextDelta { text: chunk } => {
					assert!(!completed);
					text.push_str(&chunk);
				},
				AgentEvent::AssistantMessageCompleted { .. } => completed = true,
				AgentEvent::Done { status, .. } => {
					assert_eq!(status, DoneStatus::Completed);
					assert_eq!(text, (0..300).map(|i| format!("{i},")).collect::<String>());
					done += 1;
				},
				_ => {},
			}
		}
	})
	.await
	.unwrap();
	assert!(completed);
	assert_eq!(done, 1);
}

#[tokio::test]
async fn foreign_notifications_and_permissions_cannot_affect_parent_turn() {
	let (ctl, steer, _) = controls();
	drop(steer);
	let mut req = request("foreign");
	req.model = None;
	req.cwd = std::env::temp_dir().display().to_string();
	let events = run_to_end(&robust_harness(), req, ctl).await;
	let text: String = events
		.iter()
		.filter_map(|event| match event {
			AgentEvent::TextDelta { text } => Some(text.as_str()),
			_ => None,
		})
		.collect();
	assert_eq!(text, "foreign permission rejected");
	assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn cancel_watchdog_ignores_late_settlement_for_all_acp_specs() {
	for adapter in [AcpHarness::pi()] {
		let adapter = adapter
			.with_executable(
				PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-robust-acp.py"),
			)
			.with_graces(Duration::from_millis(50), Duration::from_millis(50));
		for scenario in ["wedge", "late-settle"] {
			let (ctl, _steer, token) = controls();
			let mut req = request(scenario);
			req.model = None;
			req.cwd = std::env::temp_dir().display().to_string();
			let mut stream = adapter.run(req, ctl).await.unwrap();
			let mut events = Vec::new();
			tokio::time::timeout(Duration::from_secs(5), async {
				while let Some(event) = stream.next().await {
					let event = event.unwrap();
					if matches!(&event, AgentEvent::TextDelta { text } if text == "ready") {
						token.cancel();
					}
					assert!(!matches!(event, AgentEvent::Usage { .. }), "late usage in {scenario}");
					events.push(event);
				}
			})
			.await
			.unwrap();
			assert_eq!(dones(&events), vec![(DoneStatus::Interrupted, None)], "{scenario}");
		}
	}
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn dropping_idle_stream_reaps_warm_adapter() {
	let (ctl, _steer, _) = controls();
	let mut req = request("idle-pid");
	req.model = None;
	req.cwd = std::env::temp_dir().display().to_string();
	let adapter = robust_harness().with_graces(Duration::from_millis(50), Duration::from_millis(50));
	let mut stream = adapter.run(req, ctl).await.unwrap();
	let mut pid = None;
	tokio::time::timeout(Duration::from_secs(5), async {
		while let Some(event) = stream.next().await {
			match event.unwrap() {
				AgentEvent::TextDelta { text } => pid = Some(text.parse::<u32>().unwrap()),
				AgentEvent::Done { .. } => break,
				_ => {},
			}
		}
	})
	.await
	.unwrap();
	let path = PathBuf::from(format!("/proc/{}", pid.unwrap()));
	assert!(path.exists(), "mailbox keeps the idle adapter warm");
	drop(stream);
	tokio::time::timeout(Duration::from_secs(2), async {
		while path.exists() {
			tokio::time::sleep(Duration::from_millis(10)).await;
		}
	})
	.await
	.expect("dropped consumer reaps the idle child");
}

async fn pi_boundary_steer(scenario: &str, trigger_on_done: bool) {
	let adapter = AcpHarness::pi().with_executable(
		PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-robust-acp.py"),
	);
	let (ctl, steer, _) = controls();
	let mut steer = Some(steer);
	let mut req = request(scenario);
	req.model = None;
	req.cwd = std::env::temp_dir().display().to_string();
	let mut stream = adapter.run(req, ctl).await.unwrap();
	let mut events = Vec::new();
	tokio::time::timeout(Duration::from_secs(5), async {
		while let Some(event) = stream.next().await {
			let event = event.unwrap();
			let trigger = if trigger_on_done {
				matches!(event, AgentEvent::Done { .. })
			} else {
				matches!(&event, AgentEvent::TextDelta { text } if text == "first")
			};
			if trigger && let Some(sender) = steer.take() {
				sender
					.send(peregrine_agent_harness::SteerMessage {
						prompt:     "second".into(),
						message_id: None,
					})
					.await
					.unwrap();
			}
			events.push(event);
		}
	})
	.await
	.unwrap();
	assert_eq!(
		events
			.iter()
			.filter(|e| matches!(e, AgentEvent::TextDelta { text } if text == "second"))
			.count(),
		1
	);
	let second_text = events
		.iter()
		.position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "second"))
		.unwrap();
	if trigger_on_done {
		// Idle between turns: the steer is simply the next turn.
		assert_eq!(dones(&events), vec![(DoneStatus::Completed, None); 2]);
		let first_done = events
			.iter()
			.position(|e| matches!(e, AgentEvent::Done { .. }))
			.unwrap();
		assert!(first_done < second_text);
	} else {
		// Mid-turn: the steer preempts (here the turn ended first anyway) and
		// continues the run behind a Steered boundary — one run, one Done.
		assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
		let steered = events
			.iter()
			.position(|e| matches!(e, AgentEvent::Steered { .. }))
			.expect("steer boundary");
		assert!(steered < second_text);
	}
}

#[tokio::test]
async fn pi_without_steering_extension_queues_live_steer_once() {
	pi_boundary_steer("steer-live", false).await;
}

#[tokio::test]
async fn pi_without_steering_extension_dispatches_idle_steer_immediately() {
	pi_boundary_steer("steer-idle", true).await;
}

#[tokio::test]
async fn mcp_injection_all_acp_harnesses_new_resume_and_fallback() {
	for harness in [AcpHarness::pi()] {
		let harness = harness.with_executable(fixture_path());
		for resume in [None, Some("mcp-loaded"), Some("load-fail")] {
			let mut req = request("scenario:mcp");
			req.model = None;
			req.resume = resume.map(str::to_owned);
			req.mcp = Some(peregrine_proto::McpServer {
				name:    "peregrine".into(),
				command: "/path with spaces/peregrine".into(),
				args:    vec!["mcp".into()],
				env:     [
					("PEREGRINE_CHAT_ID".into(), "origin-chat".into()),
					("PEREGRINE_IPC_PORT".into(), "27699".into()),
				]
				.into(),
			});
			let (controls, _steer, _token) = controls();
			let mut stream = harness.run(req, controls).await.unwrap();
			let events = tokio::time::timeout(Duration::from_secs(10), async {
				let mut events = Vec::new();
				while let Some(event) = stream.next().await {
					let event = event.unwrap();
					let done = matches!(event, AgentEvent::Done { .. });
					events.push(event);
					if done {
						break;
					}
				}
				events
			})
			.await
			.unwrap_or_else(|_| panic!("{:?} {resume:?} timed out", harness.id()));

			assert!(
				events.contains(&AgentEvent::TextDelta { text: "mcp configured".into() }),
				"{:?} {resume:?}: {events:?}",
				harness.id()
			);
		}
	}
}

#[tokio::test]
async fn all_acp_harnesses_use_project_scoped_session_command_updates() {
	for h in [AcpHarness::pi()] {
		let h = h.with_executable(fixture_path());
		for name in ["project-a", "project-b"] {
			let cwd = tempfile::tempdir().unwrap();
			std::fs::write(cwd.path().join(".command-fixture"), name).unwrap();
			let commands = h
				.commands_for(&cwd.path().canonicalize().unwrap())
				.await
				.unwrap();
			assert_eq!(commands.len(), 1, "{:?}", h.id());
			assert_eq!(commands[0].name, name, "{:?}", h.id());
		}
	}
}

#[tokio::test]
async fn shared_acp_skills_require_explicit_native_command_classification() {
	use peregrine_proto::invocation::{Invocation, harness_prompt};
	for h in [AcpHarness::pi()] {
		let h = h.with_executable(fixture_path());
		let cwd = tempfile::tempdir().unwrap();
		let skill_dir = cwd.path().join(".agents/skills/peregrine-fixture-review");
		std::fs::create_dir_all(&skill_dir).unwrap();
		std::fs::write(
			skill_dir.join("SKILL.md"),
			"---\nname: peregrine-fixture-review\ndescription: Review changes\n---\nReview the changes.",
		)
		.unwrap();
		let command_name = if h.id() == HarnessId::Pi {
			"skill:peregrine-fixture-review"
		} else {
			"peregrine-fixture-review"
		};
		std::fs::write(cwd.path().join(".command-fixture"), command_name).unwrap();
		let skills = h
			.skills(&cwd.path().canonicalize().unwrap())
			.await
			.unwrap()
			.unwrap();
		let skill = skills
			.into_iter()
			.find(|s| s.name == "peregrine-fixture-review")
			.unwrap();
		assert_eq!(skill.command.is_some(), h.id() == HarnessId::Pi);
		let invocation =
			Invocation::Skill { name: skill.name, path: skill.path, command: skill.command };
		assert_eq!(
			harness_prompt(&format!("{} inspect tests", invocation.link()), h.id()),
			if h.id() == HarnessId::Pi {
				format!("/{command_name} inspect tests")
			} else {
				format!("Use the skill {} inspect tests", invocation.prompt_text())
			}
		);
	}
}
