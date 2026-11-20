//! INT-LC-T2a — the approval-mode entry rule: the default is `Guarded`, and
//! `Sovereign` requires an explicit, non-persisted per-invocation choice
//! (`docs/reviews/opencode-lifecycle-postmortem.md:178-181`).
//!
//! Two rules, in the order a session reaches them:
//!
//! 1. **which mode this invocation may run under** —
//!    [`approvals::mode_for_invocation`], beside `decide`. A recorded mode is
//!    an argument and is never read, so a fresh run and a reopen resolve the
//!    same way and a record cannot widen authority.
//! 2. **what that mode decides** — [`approvals::decide`], whose matrix this
//!    wave leaves unchanged.
//!
//! Controls (each reddens its own case by name; restore byte-identical):
//!
//! - **C-T2a-decide** — `decide`'s `Guarded` + `Mutating` arm forced to
//!   `Decision::Allow` → `guarded_asks_for_a_mutating_tool` red here, and
//!   `guarded_denies_the_mutating_write_at_the_boundary` in
//!   `approvals_boundary` red.
//! - **C-T2a-inherit** — `mode_for_invocation` returning `recorded` (the
//!   reopen inherits the record) → `a_reopen_does_not_inherit_the_recorded_mode`
//!   and `an_invocation_that_names_no_mode_runs_guarded` red.
//! - **C-T2a-default** — `#[default]` moved from `Guarded` to `Sovereign` →
//!   `guarded_is_the_default_mode` red.

use telos_agent::approvals::{danger_for, decide, mode_for_invocation, Decision, NamedMode};
use telos_agent::types::{ApprovalMode, Danger, SessionStarted, EVENT_SCHEMA_VERSION};

const ALL: [ApprovalMode; 3] = [
    ApprovalMode::Guarded,
    ApprovalMode::Sovereign,
    ApprovalMode::Plan,
];

/// Rule 1a — `Guarded` is the default, and it leads the enum. A mode a caller
/// leaves unspecified is `Guarded`, and the declaration order says so before
/// any value is read.
#[test]
fn guarded_is_the_default_mode() {
    assert_eq!(
        ApprovalMode::default(),
        ApprovalMode::Guarded,
        "an invocation that names no mode runs Guarded"
    );
    assert_eq!(ApprovalMode::Guarded as u8, 0, "Guarded must lead the enum");
    assert_eq!(ApprovalMode::Sovereign as u8, 1);
    assert_eq!(ApprovalMode::Plan as u8, 2);
}

/// Rule 1b — the wire form is unchanged. `ApprovalMode` stays a schema-v1
/// unit-variant enum: the same three lowercase names in, the same three out, so
/// every log already on disk still reads and every recorded byte still means
/// what it meant.
#[test]
fn the_wire_form_of_every_mode_is_unchanged() {
    assert_eq!(EVENT_SCHEMA_VERSION, 1, "the schema stays v1");
    for (mode, wire) in [
        (ApprovalMode::Guarded, "\"guarded\""),
        (ApprovalMode::Sovereign, "\"sovereign\""),
        (ApprovalMode::Plan, "\"plan\""),
    ] {
        assert_eq!(serde_json::to_string(&mode).unwrap(), wire, "{mode:?}");
        assert_eq!(
            serde_json::from_str::<ApprovalMode>(wire).unwrap(),
            mode,
            "{wire} must still parse"
        );
    }
    // A recorded `session_started` line carries the mode by name and is read
    // back as what it always was — and what it records is not a grant.
    let line =
        r#"{"session_id":"s1","model":"mock/recorded","approval":"sovereign","toolset":"coding"}"#;
    let started: SessionStarted = serde_json::from_str(line).expect("a v1 session_started reads");
    assert_eq!(started.approval, ApprovalMode::Sovereign);
    assert_eq!(
        serde_json::to_string(&started.approval).unwrap(),
        "\"sovereign\""
    );
}

/// Rule 1c — a reopen does not inherit the recorded mode. Every recorded mode,
/// `Sovereign` included, resolves to `Guarded` when this invocation named none:
/// the flag that granted `Sovereign` died with its process, and the record is a
/// statement about a past run, not authority for this one.
#[test]
fn a_reopen_does_not_inherit_the_recorded_mode() {
    for recorded in ALL {
        assert_eq!(
            mode_for_invocation(recorded, NamedMode::default()),
            ApprovalMode::Guarded,
            "recorded {recorded:?} must grant nothing on re-entry"
        );
        assert_eq!(
            mode_for_invocation(recorded, NamedMode::new(None)),
            ApprovalMode::Guarded,
            "recorded {recorded:?} must grant nothing on re-entry"
        );
    }
}

/// Rule 1d — a fresh run with no flag is the same case: `Guarded`. The ruling
/// is that "no explicit choice" and "returning after a death with no explicit
/// choice" resolve identically.
#[test]
fn an_invocation_that_names_no_mode_runs_guarded() {
    // A fresh run holds no recorded mode at all; it passes the default.
    assert_eq!(
        mode_for_invocation(ApprovalMode::default(), NamedMode::default()),
        ApprovalMode::Guarded
    );
    assert!(!NamedMode::default().is_named());
}

/// Rule 1e — an explicit per-invocation choice is honoured, and it is the only
/// route to `Sovereign`. Naming a narrower mode narrows too: the flag is a
/// choice, not a grant that only widens.
#[test]
fn an_explicit_choice_is_honoured_in_every_mode() {
    for named in ALL {
        for recorded in ALL {
            assert_eq!(
                mode_for_invocation(recorded, NamedMode::new(Some(named))),
                named,
                "named {named:?} against recorded {recorded:?}"
            );
        }
        let grant = NamedMode::new(Some(named));
        assert!(grant.is_named());
        assert_eq!(grant.get(), Some(named));
    }
    // Exhaustively: with no grant the only reachable mode is `Guarded`, so no
    // route out of the absent case reaches `Sovereign`.
    for mode in ALL {
        assert_ne!(
            mode_for_invocation(mode, NamedMode::default()),
            ApprovalMode::Sovereign,
            "no named mode may reach Sovereign"
        );
    }
}

/// Rule 2 — the matrix is unchanged and still total: `Guarded` asks before it
/// allows anything that mutates state, `Sovereign` allows, `Plan` proposes.
/// This is the case control C-T2a-decide reddens.
#[test]
fn guarded_asks_for_a_mutating_tool() {
    for tool in ["read", "glob", "grep", "think", "lsp_diagnostics"] {
        assert_eq!(
            decide(ApprovalMode::Guarded, tool),
            Decision::Allow,
            "{tool} is read-only"
        );
    }
    for tool in ["write", "edit", "bash", "surprise"] {
        assert_eq!(danger_for(tool), Danger::Mutating, "{tool}");
        match decide(ApprovalMode::Guarded, tool) {
            Decision::Ask { rule } => {
                assert!(rule.contains("guarded"), "{rule}");
                assert!(rule.contains(tool), "{rule}");
            }
            other => panic!("{tool} must be asked under Guarded, got {other:?}"),
        }
    }
}

/// Rule 2, the other two modes: the default change moved nothing in the matrix.
#[test]
fn the_other_two_modes_are_unchanged() {
    for tool in ["read", "write", "bash"] {
        assert_eq!(
            decide(ApprovalMode::Sovereign, tool),
            Decision::Allow,
            "an explicitly named Sovereign allows {tool}"
        );
        assert!(
            matches!(decide(ApprovalMode::Plan, tool), Decision::Propose { .. }),
            "Plan proposes for {tool}"
        );
    }
}

/// The end-to-end statement of the two rules together: the mode an invocation
/// ends up with is `Guarded` unless it says otherwise, and under `Guarded` a
/// write is a question, not an execution. No route from "named nothing" reaches
/// an executed write.
#[test]
fn a_nameless_invocation_cannot_execute_a_write() {
    let effective = mode_for_invocation(ApprovalMode::Sovereign, NamedMode::default());
    assert_eq!(effective, ApprovalMode::Guarded);
    assert!(
        !matches!(decide(effective, "write"), Decision::Allow),
        "under the resolved mode a write is asked, never allowed"
    );
}
