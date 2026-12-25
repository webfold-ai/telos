//! Contract tests for the goldfish flow. Each test names what a consumer would
//! observe if it broke.

use std::{
	fs,
	path::{Path, PathBuf},
};

use peregrine_goldfish::{
	context::{ContextError, InputRole, ReviewerContext, referenced_paths},
	persona, record,
	review_loop::{
		Elephant, LoopError, Outcome, RawFinding, Resolution, RoundRecord, Severity, SpawnError,
		Spawner, Status, run,
	},
};

fn fixture(name: &str) -> PathBuf {
	let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("goldfish-{name}"));
	let _ = fs::remove_dir_all(&dir);
	fs::create_dir_all(dir.join("src")).unwrap();
	fs::create_dir_all(dir.join("docs")).unwrap();
	fs::write(dir.join("src/a.rs"), "pub fn a() {} // SOURCE_A\n").unwrap();
	fs::write(dir.join("src/b.rs"), "pub fn b() {} // SOURCE_B_UNREFERENCED\n").unwrap();
	fs::write(dir.join("notes.txt"), "CONVERSATION_NOTES_DO_NOT_LEAK\n").unwrap();
	fs::write(
		dir.join("docs/draft.md"),
		"# Webhooks\nSee [the handler](../src/a.rs#L1) and `src/a.rs:12`. Elsewhere: `no/such/file.rs`, \
       https://example.com/x.rs, `../outside.txt`.\n",
	)
	.unwrap();
	dir
}

fn design_critic() -> persona::Persona {
	persona::persona("design_critic").unwrap()
}

#[test]
fn a_reviewer_gets_the_draft_and_the_source_it_cites_and_nothing_else() {
	let root = fixture("scope");
	// The draft cites ../src/a.rs relative to docs/, which is a repo-relative
	// `src/a.rs` only via the backticked `src/a.rs:12`; the markdown link is
	// resolved against the root, not the draft.
	let ctx =
		ReviewerContext::build(&root, "docs/draft.md", design_critic(), &["zoom-out-standard"])
			.unwrap();
	let roles: Vec<(InputRole, &str)> = ctx
		.inputs()
		.iter()
		.map(|i| (i.role, i.path.as_str()))
		.collect();
	assert_eq!(roles, vec![
		(InputRole::Persona, "agents/design_critic.md"),
		(InputRole::Standard, "standards/zoom-out-standard.md"),
		(InputRole::Draft, "docs/draft.md"),
		(InputRole::ReferencedSource, "src/a.rs"),
	]);
	let prompt = ctx.prompt();
	assert!(prompt.contains("SOURCE_A"));
	assert!(!prompt.contains("SOURCE_B_UNREFERENCED"), "an unreferenced file reached the reviewer");
	assert!(
		!prompt.contains("CONVERSATION_NOTES_DO_NOT_LEAK"),
		"an unrelated file reached the reviewer"
	);
	assert_eq!(ctx.references(), ["src/a.rs".to_owned()]);
}

#[test]
fn citations_that_escape_the_root_or_are_urls_are_not_followed() {
	let root = fixture("escape");
	let outside = root.parent().unwrap().join("goldfish-escape-outside.txt");
	fs::write(&outside, "OUTSIDE_SECRET").unwrap();
	#[cfg(unix)]
	std::os::unix::fs::symlink(&outside, root.join("src/link.rs")).unwrap();
	let text = "`src/link.rs` `../goldfish-escape-outside.txt` `/etc/passwd` `src/a.rs` (https://example.com/q.rs)";
	assert_eq!(referenced_paths(text, &root), vec!["src/a.rs".to_owned()]);
}

#[test]
fn an_unsafe_or_escaping_draft_is_refused() {
	let root = fixture("draft-refused");
	for bad in ["../docs/draft.md", "/etc/passwd", "docs\\draft.md", "docs/missing.md"] {
		assert!(ReviewerContext::build(&root, bad, design_critic(), &[]).is_err(), "{bad}");
	}
	let outside = root.parent().unwrap().join("goldfish-draft-outside.md");
	fs::write(&outside, "# outside").unwrap();
	#[cfg(unix)]
	std::os::unix::fs::symlink(&outside, root.join("docs/linked.md")).unwrap();
	assert_eq!(
		ReviewerContext::build(&root, "docs/linked.md", design_critic(), &[]).unwrap_err(),
		ContextError::EscapesRoot("docs/linked.md".to_owned())
	);
	assert_eq!(
		ReviewerContext::build(&root, "docs/draft.md", design_critic(), &["nope"]).unwrap_err(),
		ContextError::UnknownStandard("nope".to_owned())
	);
}

#[test]
fn every_embedded_persona_and_standard_is_the_goldfish_prompt() {
	assert_eq!(persona::PERSONAS.len(), 7);
	for p in persona::PERSONAS {
		assert!(p.body.contains("Goldfish"), "{}", p.shortname);
		assert!(p.body.contains("Strict Read-Only Protocol"), "{}", p.shortname);
	}
	assert_eq!(persona::STANDARDS.len(), 6);
}

#[test]
fn the_webfold_standard_is_registered_and_states_its_checkable_requirements() {
	let s = persona::standard("wf-rd-001-standard").expect("registered");
	for must in [
		"Traceability",
		"Fact and judgment",
		"Scope",
		"Uncertainty",
		"Alternatives",
		"Baselines and controls",
	] {
		assert!(s.body.contains(must), "missing requirement: {must}");
	}
	// a reviewer can be built against it, and the standard reaches the reviewer as
	// the Standard input
	let root = fixture("converge");
	let ctx =
		ReviewerContext::build(&root, "docs/draft.md", design_critic(), &["wf-rd-001-standard"])
			.unwrap();
	assert!(
		ctx.inputs()
			.iter()
			.any(|i| i.role == InputRole::Standard && i.path == "standards/wf-rd-001-standard.md")
	);
}

// ---- the loop
// ----------------------------------------------------------------------------------

struct Scripted<F: FnMut(&str, usize, usize) -> Result<Vec<RawFinding>, SpawnError>> {
	fresh: bool,
	calls: usize,
	f:     F,
}

impl<F: FnMut(&str, usize, usize) -> Result<Vec<RawFinding>, SpawnError>> Spawner for Scripted<F> {
	fn fresh_context_available(&self) -> bool {
		self.fresh
	}

	fn spawn(
		&mut self,
		reviewer: &str,
		round: usize,
		context: &ReviewerContext,
	) -> Result<Vec<RawFinding>, SpawnError> {
		assert!(
			context
				.inputs()
				.iter()
				.all(|i| i.role != InputRole::ReferencedSource || i.path == "src/a.rs"),
			"spawner saw an input outside the draft's references"
		);
		self.calls += 1;
		let n = self.calls;
		(self.f)(reviewer, round, n)
	}
}

#[derive(Default)]
struct Human {
	settle:     Vec<String>,
	fix_scopes: Vec<String>,
	halt_after: Option<usize>,
	seen:       Vec<usize>,
}

impl Elephant for Human {
	fn resolve(&mut self, round: &RoundRecord) -> Resolution {
		self.seen.push(round.round);
		Resolution {
			settled_ids:        self.settle.clone(),
			applied_fix_scopes: self.fix_scopes.clone(),
			halt:               self.halt_after == Some(round.round),
		}
	}
}

fn finding(sev: Severity, scope: &str) -> RawFinding {
	RawFinding { severity: sev, scope: scope.to_owned(), summary: format!("{scope} issue") }
}

fn ctx_for(root: &Path) -> impl Fn(&str, usize) -> Result<ReviewerContext, ContextError> + '_ {
	move |reviewer, _round| {
		ReviewerContext::build(root, "docs/draft.md", persona::persona(reviewer).unwrap(), &[
			"feature-spec-standard",
		])
	}
}

#[test]
fn two_consecutive_clean_rounds_converge_and_one_is_not_enough() {
	let root = fixture("converge");
	let mut spawner = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, round, _n| match round {
			1 => Ok(vec![finding(Severity::Major, "Retries"), finding(Severity::Nit, "Intro")]),
			_ => Ok(vec![finding(Severity::Nit, "Intro")]),
		},
	};
	let mut human = Human::default();
	let result = run(&["design_critic"], 5, &ctx_for(&root), &mut spawner, &mut human).unwrap();
	assert_eq!(result.outcome, Outcome::Converged);
	assert_eq!(result.rounds.len(), 3, "round 1 dirty, rounds 2 and 3 clean");
	assert_eq!(result.rounds.iter().map(|r| r.clean).collect::<Vec<_>>(), [false, true, true]);
	assert_eq!(human.seen, [1, 2], "no resolution after the converging round");
	assert_eq!(result.rounds[0].reviewers[0].findings[0].id, "design_critic-1-1");
	assert_eq!(result.draft_references, ["src/a.rs".to_owned()]);
}

#[test]
fn a_failed_reviewer_is_retried_once_then_not_run_and_the_round_is_not_clean() {
	let root = fixture("notrun");
	let mut spawner = Scripted {
		fresh: true,
		calls: 0,
		f:     |r, round, _n| {
			if r == "zoom_out" && round == 1 {
				Err(SpawnError::Failed("timeout".into()))
			} else {
				Ok(Vec::new())
			}
		},
	};
	let mut human = Human { halt_after: Some(1), ..Human::default() };
	let result =
		run(&["design_critic", "zoom_out"], 5, &ctx_for(&root), &mut spawner, &mut human).unwrap();
	let round1 = &result.rounds[0];
	let zoom = round1
		.reviewers
		.iter()
		.find(|r| r.reviewer == "zoom_out")
		.unwrap();
	assert_eq!((zoom.status, zoom.attempts), (Status::NotRun, 2), "one retry, then not_run");
	assert!(zoom.findings.is_empty());
	assert!(!round1.clean, "a reviewer that never ran is not a clean pass");
	assert_eq!(spawner.calls, 3, "design_critic once, zoom_out twice");
	assert_eq!(result.outcome, Outcome::Halted);
}

#[test]
fn a_reviewer_that_fails_once_and_then_succeeds_is_completed_on_attempt_two() {
	let root = fixture("retry-ok");
	let mut spawner = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, _round, n| {
			if n == 1 {
				Err(SpawnError::Failed("flaky".into()))
			} else {
				Ok(Vec::new())
			}
		},
	};
	let result =
		run(&["design_critic"], 5, &ctx_for(&root), &mut spawner, &mut Human::default()).unwrap();
	let r = &result.rounds[0].reviewers[0];
	assert_eq!((r.status, r.attempts), (Status::Completed, 2));
}

#[test]
fn with_no_fresh_context_the_loop_refuses_to_review_in_place() {
	let root = fixture("nofresh");
	let mut spawner = Scripted { fresh: false, calls: 0, f: |_, _, _| Ok(Vec::new()) };
	let err =
		run(&["design_critic"], 5, &ctx_for(&root), &mut spawner, &mut Human::default()).unwrap_err();
	assert_eq!(err, LoopError::NoFreshContext);
	assert_eq!(spawner.calls, 0, "no reviewer may run");
	// and a spawn that discovers it at call time stops the loop the same way
	let mut late =
		Scripted { fresh: true, calls: 0, f: |_, _, _| Err(SpawnError::NoFreshContext) };
	assert_eq!(
		run(&["design_critic"], 5, &ctx_for(&root), &mut late, &mut Human::default()).unwrap_err(),
		LoopError::NoFreshContext
	);
}

#[test]
fn the_loop_stops_at_five_rounds() {
	let root = fixture("cap");
	let mut spawner = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, round, _n| Ok(vec![finding(Severity::Blocker, &format!("Scope-{round}"))]),
	};
	let result =
		run(&["design_critic"], 99, &ctx_for(&root), &mut spawner, &mut Human::default()).unwrap();
	assert_eq!(result.outcome, Outcome::Cap);
	assert_eq!(result.rounds.len(), 5);
	let short =
		run(&["design_critic"], 3, &ctx_for(&root), &mut spawner, &mut Human::default()).unwrap();
	assert_eq!(
		(short.outcome, short.rounds.len()),
		(Outcome::Halted, 3),
		"a lower caller cap is a halt"
	);
}

#[test]
fn a_settled_finding_raised_again_does_not_reopen_and_a_fixed_scope_raised_again_is_churn() {
	let root = fixture("settled");
	// round 1: major at "Retries"; the elephant contests it. Round 2 and 3 raise it
	// again.
	let mut spawner = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, _round, _n| Ok(vec![finding(Severity::Major, "Retries")]),
	};
	let mut human = Human { settle: vec!["design_critic-1-1".into()], ..Human::default() };
	let result = run(&["design_critic"], 5, &ctx_for(&root), &mut spawner, &mut human).unwrap();
	assert!(result.rounds[1].reviewers[0].findings[0].settled, "settled scope stays settled");
	assert_eq!(result.rounds.iter().map(|r| r.clean).collect::<Vec<_>>(), [false, true, true]);
	assert_eq!(result.outcome, Outcome::Converged);

	// a fix applied at "Retries" and a finding at "Retries" next round: stop for
	// the human
	let mut again = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, _round, _n| Ok(vec![finding(Severity::Major, "Retries")]),
	};
	let mut fixer = Human { fix_scopes: vec!["Retries".into()], ..Human::default() };
	let churned = run(&["design_critic"], 5, &ctx_for(&root), &mut again, &mut fixer).unwrap();
	assert_eq!(churned.outcome, Outcome::Churn);
	assert_eq!(churned.rounds.len(), 2);
}

#[test]
fn the_record_states_fresh_read_only_reviewers_and_escapes_text() {
	let root = fixture("record");
	let mut spawner = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, round, _n| {
			if round == 1 {
				Ok(vec![finding(Severity::Major, "Section \"A\"\n1")])
			} else {
				Ok(Vec::new())
			}
		},
	};
	let result =
		run(&["design_critic"], 5, &ctx_for(&root), &mut spawner, &mut Human::default()).unwrap();
	let json = record::to_json("docs/draft.md", &result);
	assert!(
		json.starts_with("{\"schema\":\"caretaker.review-loop/1\",\"target\":\"docs/draft.md\"")
	);
	assert!(json.contains("\"harness\":{\"fresh_context_spawn\":true}"));
	assert!(json.contains("\"conversation_history\":false"));
	assert!(json.contains("\"tools\":[\"Read\",\"Grep\",\"Glob\"]"));
	assert!(json.contains("\"scope\":\"Section \\\"A\\\"\\n1\""), "{json}");
	assert!(json.contains("\"draft_references\":[\"src/a.rs\"]"));
	assert!(json.contains("\"outcome\":\"converged\""));
	assert!(!json.contains("CONVERSATION_NOTES"), "no file content, only paths, in the record");
}

/// Writes the records that Peregrine/caretaker's `caretaker-gate review-loop`
/// verifies, so the two repositories' contract can be checked end to end (see
/// the PR description).
#[test]
fn records_for_the_caretaker_gate_are_written_to_the_target_tmp_dir() {
	let root = fixture("emit");
	let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("goldfish-records");
	fs::create_dir_all(&out).unwrap();
	let mut converge = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, round, _n| {
			Ok(if round == 1 {
				vec![finding(Severity::Major, "Retries")]
			} else {
				Vec::new()
			})
		},
	};
	let converged =
		run(&["design_critic", "zoom_out"], 5, &ctx_for(&root), &mut converge, &mut Human::default())
			.unwrap();
	fs::write(out.join("converged.json"), record::to_json("docs/draft.md", &converged)).unwrap();
	let mut capped_spawner = Scripted {
		fresh: true,
		calls: 0,
		f:     |_r, round, _n| Ok(vec![finding(Severity::Blocker, &format!("Scope-{round}"))]),
	};
	let capped =
		run(&["design_critic"], 5, &ctx_for(&root), &mut capped_spawner, &mut Human::default())
			.unwrap();
	fs::write(out.join("cap.json"), record::to_json("docs/draft.md", &capped)).unwrap();
	assert_eq!((converged.outcome, capped.outcome), (Outcome::Converged, Outcome::Cap));
}
