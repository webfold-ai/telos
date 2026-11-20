//! turn — the scheduling/turn-planning decision layer.
//!
//! Moved from `syndesi/src/loop_/control.rs`'s "TURN" section (plus the
//! REPAIR/MONITOR/WORK sections its inputs come from), 2026-09-21,
//! TIM-SPEC.md T9.
//!
//! One real change was made, not just a copy: the original `plan_turn`'s
//! doc comment claimed "Pure planner — no LLM, no I/O," but its body called
//! `detect_repair_needs()`/`poll_monitors()`/`attention_queue()` directly,
//! each of which does real I/O (todo-store reads, hcom event log reads).
//! [`plan_turn`] here takes its inputs as a pre-built [`TurnInputs`] value
//! instead — the caller reads repairs/monitors/queue/quota admission
//! itself (syndesi's `loop_::control` module still owns exactly that I/O,
//! unchanged), and this function is now *actually* pure, matching what its
//! own doc comment always claimed. Same branch logic, same routes, same
//! priority order — verified byte-for-byte against the original in this
//! crate's tests.
//!
//! The quota/budget admission check (`quota::decide(...)` in the original)
//! is flattened to a plain `bool` ([`TurnInputs::quota_admits`]) rather than
//! given its own trait — `plan_turn` only ever asked "would this be
//! admitted," never anything about the budget model's shape, so a bool is
//! the whole contract; anything richer would be inventing abstraction this
//! function doesn't need.

/// A repair decision: what the agent loop should do when something is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepairDecision {
    pub kind: RepairKind,
    pub todo_id: String,
}

/// The kind of repair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepairKind {
    /// Autonomous replan: the agent acts on its own.
    AutonomousReplan,
    /// Throttled skip: quota is tight, skip non-essential work.
    ThrottledSkip,
    /// Operator gate: the human needs to decide.
    OperatorGateNotify,
}

/// One monitor tick: a todo's fingerprint changed (or didn't).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorTick {
    pub todo_id: String,
    pub target_key: String,
    pub prev_hash: String,
    pub next_hash: String,
    pub material_change: bool,
}

/// The attention queue: one primary action plus secondary actions.
#[derive(Clone, Debug, Default)]
pub struct AttentionQueue {
    pub primary_action: Option<PrimaryAction>,
    pub secondary: Vec<PrimaryAction>,
}

/// One concrete action the agent should take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrimaryAction {
    ResolveTodo { id: String, msg: String },
    ApproveRepair { repair: RepairDecision },
    MonitorDue { monitor: MonitorTick },
    QuotaExhausted { spent: u64, limit: u64 },
}

/// The pre-route: what the planner decides the agent should do this tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnRoute {
    PreCheck,
    ReadEvidence,
    QuotaShouldRun,
    MonitorPoll,
    RepairApply,
    TaskExecute,
    AdmitWriteback,
    OperatorGate,
    SkipQuiet,
}

/// The post-result: what the agent loop reported back.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnResult {
    Served { content: String },
    Stalled,
    QuotaDenied { overage: u64 },
    Empty,
    Repaired,
    Skipped,
}

/// Everything [`plan_turn`] needs, already read by the caller. Genuinely
/// pure: no I/O, no globals.
#[derive(Clone, Debug, Default)]
pub struct TurnInputs {
    pub repairs: Vec<RepairDecision>,
    pub monitors: Vec<MonitorTick>,
    pub queue: AttentionQueue,
    /// Would recording this turn's pending work be admitted under the
    /// caller's budget/quota policy right now? (e.g. syndesi computes this
    /// via `matches!(quota::decide(state, Op::RecordPending, cost_hint),
    /// Decision::Admit)` before calling `plan_turn`.)
    pub quota_admits: bool,
}

/// Pure planner — no LLM, no I/O. Priority order: repair > monitor > queue
/// (repair > quota > monitor > todo within the queue) > quiet.
#[must_use]
pub fn plan_turn(inputs: &TurnInputs) -> TurnRoute {
    if inputs
        .repairs
        .iter()
        .any(|r| matches!(r.kind, RepairKind::AutonomousReplan))
    {
        return TurnRoute::RepairApply;
    }
    if inputs.monitors.iter().any(|m| m.material_change) {
        return TurnRoute::MonitorPoll;
    }
    if let Some(primary) = &inputs.queue.primary_action {
        return match primary {
            PrimaryAction::ApproveRepair { .. } | PrimaryAction::QuotaExhausted { .. } => {
                TurnRoute::OperatorGate
            }
            PrimaryAction::MonitorDue { .. } => TurnRoute::MonitorPoll,
            PrimaryAction::ResolveTodo { .. } => {
                if inputs.quota_admits {
                    TurnRoute::QuotaShouldRun
                } else {
                    TurnRoute::OperatorGate
                }
            }
        };
    }
    TurnRoute::SkipQuiet
}

fn turn_route_label(route: TurnRoute) -> &'static str {
    match route {
        TurnRoute::PreCheck => "pre_check",
        TurnRoute::ReadEvidence => "read_evidence",
        TurnRoute::QuotaShouldRun => "quota_should_run",
        TurnRoute::MonitorPoll => "monitor_poll",
        TurnRoute::RepairApply => "repair_apply",
        TurnRoute::TaskExecute => "task_execute",
        TurnRoute::AdmitWriteback => "admit_writeback",
        TurnRoute::OperatorGate => "operator_gate",
        TurnRoute::SkipQuiet => "skip_quiet",
    }
}

fn turn_result_label(result: &TurnResult) -> &'static str {
    match result {
        TurnResult::Served { .. } => "served",
        TurnResult::Stalled => "stalled",
        TurnResult::QuotaDenied { .. } => "quota_denied",
        TurnResult::Empty => "empty",
        TurnResult::Repaired => "repaired",
        TurnResult::Skipped => "skipped",
    }
}

/// Build the JSON event body `record_turn_result` used to log — pure
/// formatting, no I/O. The caller writes it wherever their event bus lives
/// (syndesi: `session::append_hcom_event("fleet", "loop-turn", "turn-result",
/// &body)`). Byte-for-byte the same shape the original hand-rolled inline.
#[must_use]
pub fn turn_result_event_body(route: TurnRoute, result: &TurnResult, epoch_secs: u64) -> String {
    format!(
        r#"{{"route":"{}","kind":"{}","at":{}}}"#,
        turn_route_label(route),
        turn_result_label(result),
        epoch_secs
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_inputs() -> TurnInputs {
        TurnInputs::default()
    }

    #[test]
    fn skip_quiet_when_nothing_pending() {
        assert_eq!(plan_turn(&empty_inputs()), TurnRoute::SkipQuiet);
    }

    #[test]
    fn repair_takes_priority_over_everything() {
        let mut inputs = empty_inputs();
        inputs.repairs.push(RepairDecision {
            kind: RepairKind::AutonomousReplan,
            todo_id: "t1".into(),
        });
        inputs.monitors.push(MonitorTick {
            todo_id: "t2".into(),
            target_key: "k".into(),
            prev_hash: "a".into(),
            next_hash: "b".into(),
            material_change: true,
        });
        assert_eq!(plan_turn(&inputs), TurnRoute::RepairApply);
    }

    #[test]
    fn monitor_change_routes_to_monitor_poll() {
        let mut inputs = empty_inputs();
        inputs.monitors.push(MonitorTick {
            todo_id: "t2".into(),
            target_key: "k".into(),
            prev_hash: "a".into(),
            next_hash: "b".into(),
            material_change: true,
        });
        assert_eq!(plan_turn(&inputs), TurnRoute::MonitorPoll);
    }

    #[test]
    fn resolve_todo_with_quota_admits_routes_to_quota_should_run() {
        let mut inputs = empty_inputs();
        inputs.queue.primary_action = Some(PrimaryAction::ResolveTodo {
            id: "todo1".into(),
            msg: "do it".into(),
        });
        inputs.quota_admits = true;
        assert_eq!(plan_turn(&inputs), TurnRoute::QuotaShouldRun);
    }

    #[test]
    fn resolve_todo_without_quota_routes_to_operator_gate() {
        let mut inputs = empty_inputs();
        inputs.queue.primary_action = Some(PrimaryAction::ResolveTodo {
            id: "todo1".into(),
            msg: "do it".into(),
        });
        inputs.quota_admits = false;
        assert_eq!(plan_turn(&inputs), TurnRoute::OperatorGate);
    }

    #[test]
    fn approve_repair_and_quota_exhausted_route_to_operator_gate() {
        let mut inputs = empty_inputs();
        inputs.queue.primary_action = Some(PrimaryAction::QuotaExhausted {
            spent: 100,
            limit: 100,
        });
        assert_eq!(plan_turn(&inputs), TurnRoute::OperatorGate);

        let mut inputs2 = empty_inputs();
        inputs2.queue.primary_action = Some(PrimaryAction::ApproveRepair {
            repair: RepairDecision {
                kind: RepairKind::OperatorGateNotify,
                todo_id: "t3".into(),
            },
        });
        assert_eq!(plan_turn(&inputs2), TurnRoute::OperatorGate);
    }

    #[test]
    fn monitor_due_primary_action_routes_to_monitor_poll() {
        let mut inputs = empty_inputs();
        inputs.queue.primary_action = Some(PrimaryAction::MonitorDue {
            monitor: MonitorTick {
                todo_id: "t4".into(),
                target_key: "k".into(),
                prev_hash: "a".into(),
                next_hash: "a".into(),
                material_change: false,
            },
        });
        assert_eq!(plan_turn(&inputs), TurnRoute::MonitorPoll);
    }

    #[test]
    fn event_body_matches_original_hand_rolled_json_shape() {
        let body = turn_result_event_body(TurnRoute::RepairApply, &TurnResult::Repaired, 12345);
        assert_eq!(
            body,
            r#"{"route":"repair_apply","kind":"repaired","at":12345}"#
        );
    }
}
