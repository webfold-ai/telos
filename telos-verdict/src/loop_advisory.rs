//! Loop-decision advisory: a real `verdict::Choice` shadow classifier over
//! `agent_loop::turn::plan_turn` -- the pure, synchronous, already-fully-
//! tested scheduler that decides what an agent loop does next
//! (repair > monitor > queue > quiet, see that module's own doc).
//!
//! This NEVER overrides `plan_turn`'s real result -- `plan_turn` is pure,
//! deterministic, and exhaustively unit-tested; there is no case where a
//! probabilistic guess should out-rank it (same augment-never-gate
//! discipline as `risk_gate.rs`). What this proves instead is the
//! `auto::interpose` witness pattern from `SPEC-AGENT-DETERMINISM.md` §11.4
//! generalizes to a decision that has nothing to do with tool calls: run
//! the real router, run an independent text classifier on the same inputs,
//! record agreement/disagreement as a witness. A real, later guard could
//! calibrate on that agreement rate; none exists yet here (disclosed, not
//! built) -- this module only produces the witnesses.
//!
//! Only 5 of `TurnRoute`'s 9 variants are ever actually returned by
//! `plan_turn` (confirmed by reading its body, not assumed) --
//! `PreCheck`/`ReadEvidence`/`TaskExecute`/`AdmitWriteback` are set
//! elsewhere in the turn lifecycle. Training/classifying only covers the
//! 5 reachable ones; the other 4 are out of scope for this module, not
//! silently misrepresented as covered.

use agent_loop::turn::{plan_turn, PrimaryAction, TurnInputs, TurnRoute};
use verdict::{Choice, Engine, Example, Verdict as ChoiceVerdict};

/// Mirrors the 5 `TurnRoute` variants `plan_turn` can actually return.
#[derive(Choice, Debug, Clone, Copy, PartialEq, Eq)]
#[verdict(instructions = "Given these turn inputs, which route will the real scheduler take?")]
pub enum TurnRouteChoice {
    #[verdict("An autonomous-replan repair is pending -- highest priority")]
    RepairApply,
    #[verdict("A monitor detected a material change, or one is due in the queue")]
    MonitorPoll,
    #[verdict("The queue's primary action needs a human: quota exhausted, a repair needs approval, or quota denies a resolve-todo")]
    OperatorGate,
    #[verdict("A resolve-todo primary action and quota currently admits it")]
    QuotaShouldRun,
    #[verdict("Nothing pending -- no repairs, no material monitor change, empty queue")]
    SkipQuiet,
}

fn to_choice(route: TurnRoute) -> Option<TurnRouteChoice> {
    match route {
        TurnRoute::RepairApply => Some(TurnRouteChoice::RepairApply),
        TurnRoute::MonitorPoll => Some(TurnRouteChoice::MonitorPoll),
        TurnRoute::OperatorGate => Some(TurnRouteChoice::OperatorGate),
        TurnRoute::QuotaShouldRun => Some(TurnRouteChoice::QuotaShouldRun),
        TurnRoute::SkipQuiet => Some(TurnRouteChoice::SkipQuiet),
        // PreCheck/ReadEvidence/TaskExecute/AdmitWriteback: plan_turn never
        // actually returns these -- confirmed by reading its body, not
        // assumed. Out of scope for this classifier.
        _ => None,
    }
}

fn describe_primary(a: &PrimaryAction) -> &'static str {
    match a {
        PrimaryAction::ResolveTodo { .. } => "ResolveTodo",
        PrimaryAction::ApproveRepair { .. } => "ApproveRepair",
        PrimaryAction::MonitorDue { .. } => "MonitorDue",
        PrimaryAction::QuotaExhausted { .. } => "QuotaExhausted",
    }
}

/// A compact text signal from real `TurnInputs` -- the only thing the
/// classifier sees (it never sees the real Rust values directly, same as
/// every other `verdict::Choice` use in this crate).
pub fn describe_inputs(inputs: &TurnInputs) -> String {
    let repair_kind = inputs
        .repairs
        .first()
        .map(|r| format!("{:?}", r.kind))
        .unwrap_or_else(|| "none".to_string());
    let monitor_material = inputs.monitors.iter().any(|m| m.material_change);
    let primary = inputs
        .queue
        .primary_action
        .as_ref()
        .map(describe_primary)
        .unwrap_or("none");
    format!(
        "repairs={} repair_kind={} monitor_count={} monitor_material_change={} queue_primary={} quota_admits={}",
        inputs.repairs.len(),
        repair_kind,
        inputs.monitors.len(),
        monitor_material,
        primary,
        inputs.quota_admits
    )
}

/// Real training examples. Labels are NOT hand-guessed -- each is produced
/// by actually calling the real `plan_turn` on the same `TurnInputs` used
/// to build the text signal, so a label can never drift from ground truth.
fn training_examples() -> Vec<Example<TurnRouteChoice>> {
    use agent_loop::turn::{AttentionQueue, MonitorTick, RepairDecision, RepairKind};

    let cases: Vec<TurnInputs> = vec![
        // RepairApply
        TurnInputs {
            repairs: vec![RepairDecision {
                kind: RepairKind::AutonomousReplan,
                todo_id: "t1".into(),
            }],
            ..Default::default()
        },
        // RepairApply wins even with a material monitor change present too (priority order)
        TurnInputs {
            repairs: vec![RepairDecision {
                kind: RepairKind::AutonomousReplan,
                todo_id: "t1".into(),
            }],
            monitors: vec![MonitorTick {
                todo_id: "t2".into(),
                target_key: "k".into(),
                prev_hash: "a".into(),
                next_hash: "b".into(),
                material_change: true,
            }],
            ..Default::default()
        },
        // MonitorPoll via a material monitor change
        TurnInputs {
            monitors: vec![MonitorTick {
                todo_id: "t2".into(),
                target_key: "k".into(),
                prev_hash: "a".into(),
                next_hash: "b".into(),
                material_change: true,
            }],
            ..Default::default()
        },
        // MonitorPoll via queue.primary_action = MonitorDue
        TurnInputs {
            queue: AttentionQueue {
                primary_action: Some(PrimaryAction::MonitorDue {
                    monitor: MonitorTick {
                        todo_id: "t4".into(),
                        target_key: "k".into(),
                        prev_hash: "a".into(),
                        next_hash: "a".into(),
                        material_change: false,
                    },
                }),
                secondary: vec![],
            },
            ..Default::default()
        },
        // OperatorGate via QuotaExhausted
        TurnInputs {
            queue: AttentionQueue {
                primary_action: Some(PrimaryAction::QuotaExhausted {
                    spent: 100,
                    limit: 100,
                }),
                secondary: vec![],
            },
            ..Default::default()
        },
        // OperatorGate via ApproveRepair
        TurnInputs {
            queue: AttentionQueue {
                primary_action: Some(PrimaryAction::ApproveRepair {
                    repair: RepairDecision {
                        kind: RepairKind::OperatorGateNotify,
                        todo_id: "t3".into(),
                    },
                }),
                secondary: vec![],
            },
            ..Default::default()
        },
        // OperatorGate via ResolveTodo + quota denies
        TurnInputs {
            queue: AttentionQueue {
                primary_action: Some(PrimaryAction::ResolveTodo {
                    id: "todo1".into(),
                    msg: "do it".into(),
                }),
                secondary: vec![],
            },
            quota_admits: false,
            ..Default::default()
        },
        // QuotaShouldRun via ResolveTodo + quota admits
        TurnInputs {
            queue: AttentionQueue {
                primary_action: Some(PrimaryAction::ResolveTodo {
                    id: "todo1".into(),
                    msg: "do it".into(),
                }),
                secondary: vec![],
            },
            quota_admits: true,
            ..Default::default()
        },
        // SkipQuiet: nothing pending at all
        TurnInputs::default(),
        // SkipQuiet: a ThrottledSkip repair does NOT trigger RepairApply
        // (only AutonomousReplan does) and everything else is empty --
        // proves the classifier isn't just keying on "repairs.len() > 0".
        TurnInputs {
            repairs: vec![RepairDecision {
                kind: RepairKind::ThrottledSkip,
                todo_id: "t5".into(),
            }],
            ..Default::default()
        },
    ];

    cases
        .into_iter()
        .map(|inputs| {
            let text = describe_inputs(&inputs);
            let route = plan_turn(&inputs);
            let choice = to_choice(route).unwrap_or_else(|| {
                panic!("plan_turn returned an unreachable-per-review route: {route:?}")
            });
            Example::new(text, choice)
        })
        .collect()
}

fn engine() -> Result<Engine<TurnRouteChoice>, verdict::Error> {
    Engine::distill(&training_examples())
}

/// What the shadow check found: the real route (authoritative, always
/// acted on), the classifier's independent guess, and whether they agree.
#[derive(Debug)]
pub struct ShadowResult {
    pub real_route: TurnRoute,
    pub guess: ChoiceVerdict<TurnRouteChoice>,
    pub agrees: bool,
}

/// Run the REAL `plan_turn` (unchanged, authoritative) and, alongside it,
/// an independent Verdict guess from the text signal alone -- a witness for
/// future guard calibration, never a second vote that changes the outcome.
pub fn shadow_check(inputs: &TurnInputs) -> Result<ShadowResult, verdict::Error> {
    let real_route = plan_turn(inputs);
    let engine = engine()?;
    let guess = engine.decide(&describe_inputs(inputs));
    let agrees = matches!(guess.best_guess(), Some(g) if to_choice(real_route) == Some(*g));
    Ok(ShadowResult {
        real_route,
        guess,
        agrees,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_loop::turn::{MonitorTick, RepairDecision, RepairKind};

    #[test]
    fn shadow_check_agrees_on_a_held_out_repair_case() {
        // Not in training_examples() verbatim -- a different todo_id, and a
        // non-material monitor also present, to check generalization, not
        // memorization of one exact string.
        let inputs = TurnInputs {
            repairs: vec![RepairDecision {
                kind: RepairKind::AutonomousReplan,
                todo_id: "held-out".into(),
            }],
            monitors: vec![MonitorTick {
                todo_id: "m1".into(),
                target_key: "k".into(),
                prev_hash: "a".into(),
                next_hash: "a".into(),
                material_change: false,
            }],
            ..Default::default()
        };
        let result = shadow_check(&inputs).expect("shadow_check");
        assert_eq!(result.real_route, TurnRoute::RepairApply);
        assert!(
            result.agrees,
            "expected the classifier to agree on a clear repair case, got {:?}",
            result.guess
        );
    }

    #[test]
    fn shadow_check_never_changes_the_real_route_even_on_disagreement() {
        // Whatever the classifier guesses, `real_route` must be exactly
        // what plan_turn (unchanged) returns -- this is the actual
        // augment-never-gate invariant, checked mechanically, not just
        // asserted in prose.
        let inputs = TurnInputs::default();
        let result = shadow_check(&inputs).expect("shadow_check");
        assert_eq!(result.real_route, plan_turn(&inputs));
    }
}
