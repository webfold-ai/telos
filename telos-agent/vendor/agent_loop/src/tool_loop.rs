//! tool_loop — sequential dispatch of a model's resolved tool calls, one at
//! a time, pausing for a permission prompt when one is needed.
//!
//! Moved from `syndesi/src/main.rs`'s `PendingToolLoop`/`run_tool_batch`
//! (2026-09-21, TIM-SPEC.md T9). Generalized over [`ToolLoopHost`] so a
//! host's TUI/session/LLM-respawn state stays out of this crate — syndesi's
//! `State` implements it via a small adapter (`StateWithUi` in `main.rs`,
//! since `ui_tx` isn't a `State` field); anything else driving a tool-call
//! batch can implement it directly.
//!
//! The exact control flow is preserved: items run strictly in the order the
//! model emitted them (`idx` only ever advances by one, via
//! [`ToolLoopHost::finish_item`]'s host-side bookkeeping — this crate never
//! reorders `items`); a permission-needed item pauses the loop *without*
//! advancing `idx`, so resuming re-examines the same item; batch completion
//! is a single host callback carrying the last item's result.

use crate::action::CodeAction;

/// A paused tool-execution batch, awaiting a permission decision (or just
/// mid-flight). `items` pairs the raw tool name the model used with the
/// `CodeAction` it resolved to — `None` means the name didn't resolve
/// (unrecognized tool or bad arguments), preserved so the loop still emits
/// an error tool-result for it rather than silently skipping.
#[derive(Clone, Debug, Default)]
pub struct PendingToolLoop {
    pub items: Vec<(String, Option<CodeAction>)>,
    pub idx: usize,
    pub last_result: String,
}

/// What the generic dispatch loop needs from its host. Every method here is
/// a thin wrapper the host already had a concrete version of before
/// extraction — this trait doesn't add behavior, it names the seam.
pub trait ToolLoopHost {
    /// The host's paused-batch slot (`State.pending_tools` in syndesi).
    fn pending(&mut self) -> &mut Option<PendingToolLoop>;
    /// Does this action need an interactive permission prompt right now?
    fn needs_permission(&self, action: &CodeAction) -> bool;
    /// Pause: surface a permission prompt for this action. The loop returns
    /// immediately after this call without advancing `idx`.
    fn pause_for_permission(&mut self, action: &CodeAction);
    /// Actually run the action (through the host's own gate + `ToolRunner`
    /// chain) and return the formatted tool-result string.
    fn execute(&mut self, action: &CodeAction) -> String;
    /// Record one item's result (append to transcript/event log, advance
    /// `idx`, update `last_result` — the host owns exactly how).
    fn finish_item(&mut self, msg: String);
    /// The batch is done — feed `last_result` back into whatever happens
    /// next (originally: re-spawn the LLM request with it).
    fn on_batch_complete(&mut self, last_result: String);
}

/// Drive the paused tool batch: run each resolved action, pausing on any
/// that needs a permission prompt. When the batch finishes, hand the last
/// result to the host. Re-entrant — a permission-prompt resume path can
/// call this again and it picks up exactly where it paused.
pub fn run_tool_batch<H: ToolLoopHost>(host: &mut H) {
    loop {
        let (idx, len) = match host.pending() {
            Some(p) => (p.idx, p.items.len()),
            None => return,
        };
        if idx >= len {
            let last = match host.pending().take() {
                Some(p) => p.last_result,
                // Single-threaded: unreachable, but a library path never
                // panics on an invariant.
                None => return,
            };
            host.on_batch_complete(last);
            return;
        }
        let (name, action) = match host.pending().as_ref().and_then(|p| p.items.get(idx)) {
            Some(item) => item.clone(),
            // Single-threaded: unreachable, but never panic on a library path.
            None => return,
        };
        match action {
            Some(a) if host.needs_permission(&a) => {
                host.pause_for_permission(&a);
                return;
            }
            Some(a) => {
                let msg = host.execute(&a);
                host.finish_item(msg);
            }
            None => {
                let msg =
                    format!("[tool result {name} error]\nunrecognized tool or invalid arguments");
                host.finish_item(msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal host: no gate, no permissions, records what happened so
    /// tests can assert on ordering/pausing/completion.
    struct MockHost {
        pending: Option<PendingToolLoop>,
        always_needs_permission_for: Option<&'static str>,
        executed: Vec<String>,
        completed_with: Option<String>,
    }

    impl ToolLoopHost for MockHost {
        fn pending(&mut self) -> &mut Option<PendingToolLoop> {
            &mut self.pending
        }
        fn needs_permission(&self, action: &CodeAction) -> bool {
            matches!(
                (self.always_needs_permission_for, action),
                (Some("bash"), CodeAction::Bash { .. })
            )
        }
        fn pause_for_permission(&mut self, _action: &CodeAction) {
            // no-op: test just checks that idx didn't advance and the loop returned
        }
        fn execute(&mut self, action: &CodeAction) -> String {
            let label = crate::action::action_name(action).to_string();
            self.executed.push(label.clone());
            format!("[tool result {label} ok]\nran")
        }
        fn finish_item(&mut self, msg: String) {
            if let Some(p) = self.pending.as_mut() {
                p.last_result = msg;
                p.idx += 1;
            }
        }
        fn on_batch_complete(&mut self, last_result: String) {
            self.completed_with = Some(last_result);
        }
    }

    fn host_with(items: Vec<(String, Option<CodeAction>)>) -> MockHost {
        MockHost {
            pending: Some(PendingToolLoop {
                items,
                idx: 0,
                last_result: String::new(),
            }),
            always_needs_permission_for: None,
            executed: Vec::new(),
            completed_with: None,
        }
    }

    #[test]
    fn no_pending_batch_is_a_no_op() {
        let mut host = MockHost {
            pending: None,
            always_needs_permission_for: None,
            executed: Vec::new(),
            completed_with: None,
        };
        run_tool_batch(&mut host);
        assert!(host.completed_with.is_none());
    }

    #[test]
    fn runs_items_strictly_in_order_then_completes() {
        let mut host = host_with(vec![
            (
                "think".into(),
                Some(CodeAction::Think {
                    thought: "one".into(),
                }),
            ),
            (
                "think".into(),
                Some(CodeAction::Think {
                    thought: "two".into(),
                }),
            ),
        ]);
        run_tool_batch(&mut host);
        assert_eq!(host.executed, vec!["think", "think"]);
        assert!(
            host.pending.is_none(),
            "batch should be taken on completion"
        );
        assert_eq!(
            host.completed_with,
            Some("[tool result think ok]\nran".into())
        );
    }

    #[test]
    fn unrecognized_tool_gets_an_error_result_and_the_loop_continues() {
        let mut host = host_with(vec![
            ("mystery".into(), None),
            (
                "think".into(),
                Some(CodeAction::Think {
                    thought: "after".into(),
                }),
            ),
        ]);
        run_tool_batch(&mut host);
        assert_eq!(host.executed, vec!["think"]);
        assert_eq!(
            host.completed_with,
            Some("[tool result think ok]\nran".into())
        );
    }

    #[test]
    fn pausing_for_permission_does_not_advance_idx() {
        let mut host = host_with(vec![(
            "bash".into(),
            Some(CodeAction::Bash {
                command: "rm -rf /".into(),
            }),
        )]);
        host.always_needs_permission_for = Some("bash");
        run_tool_batch(&mut host);
        assert!(host.executed.is_empty(), "must not run without permission");
        assert!(
            host.completed_with.is_none(),
            "batch must not complete while paused"
        );
        let p = host.pending.as_ref().unwrap();
        assert_eq!(p.idx, 0, "idx must not advance while paused");
    }

    #[test]
    fn resuming_after_permission_grant_continues_from_the_same_item() {
        let mut host = host_with(vec![(
            "bash".into(),
            Some(CodeAction::Bash {
                command: "ls".into(),
            }),
        )]);
        host.always_needs_permission_for = Some("bash");
        run_tool_batch(&mut host); // pauses
        assert_eq!(host.pending.as_ref().unwrap().idx, 0);

        // Simulate a granted permission: the real host calls execute_action_ext
        // with force=true directly (mirroring handle_permission_key), then
        // resumes the batch loop. Here we just flip the flag off and resume.
        host.always_needs_permission_for = None;
        run_tool_batch(&mut host);
        assert_eq!(host.executed, vec!["bash"]);
        assert!(host.completed_with.is_some());
    }
}
