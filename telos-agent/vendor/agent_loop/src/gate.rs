//! gate — the policy-check seam a host plugs its enforcement stack into.
//!
//! Moved from `syndesi/src/main.rs`'s `execute_action_ext`/
//! `gate_and_guardrail_check` (2026-09-21, TIM-SPEC.md T9). The exact
//! two-stage sequencing (cheap synchronous local check, then the full
//! async chain) is preserved in [`dispatch_action`]; what varies per host
//! (AIM revocation + iotadb ACL + Cedar guardrail + Telos in syndesi's
//! case) is behind the [`PolicyGate`] trait so a different host — a
//! `telos`-native caller, a test double — can plug in its own without this
//! crate knowing what AIM/iotadb/Cedar/Telos are.

use crate::action::{ActionResult, CodeAction, Permissions, ToolRunner};

/// A local (synchronous, in-process, no I/O) allow/deny decision — the fast
/// path a caller runs before paying for the full async gate chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalDecision {
    Allow,
    Deny(String),
}

/// The policy seam. Implemented by the host (syndesi's `State`, wired to its
/// `Gate`+`Guardrail`+Telos stack in `main.rs`).
pub trait PolicyGate {
    /// The identity string that shows up in a deny message, e.g.
    /// `"agent:abc123"`. Kept part of the trait (rather than passed
    /// separately) so a denial's wording is exactly the gate's own idea of
    /// who's asking — it's not something `dispatch_action` should be
    /// guessing at.
    fn subject(&self) -> String;

    /// Cheap, synchronous, no I/O — run first.
    fn check_local(&self, action: &CodeAction) -> LocalDecision;

    /// The full check — may hit a database, an ACL service, a policy
    /// engine. Only called if `check_local` allowed. `Err` carries a
    /// human-readable deny reason.
    fn check_full(
        &self,
        action: &CodeAction,
        tool_name: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send;
}

/// The exact orchestration `execute_action_ext` ran: local gate, then full
/// gate, then (if both pass) run the action if `force` or the host's own
/// permission config already allows it. Returns the raw `ActionResult` —
/// formatting (`"[tool result ...]"`), advisory suffixes, and post-tool
/// hooks are call-site concerns the original kept in `main.rs`, and stay
/// there; they aren't part of "the loop."
pub async fn dispatch_action<G: PolicyGate>(
    gate: &G,
    action: &CodeAction,
    tool_name: &str,
    force: bool,
    config_allows: bool,
) -> ActionResult {
    if let LocalDecision::Deny(reason) = gate.check_local(action) {
        return ActionResult {
            ok: false,
            data: String::new(),
            error: Some(format!("gate denied ({}): {reason}", gate.subject())),
        };
    }
    if let Err(reason) = gate.check_full(action, tool_name).await {
        return ActionResult {
            ok: false,
            data: String::new(),
            error: Some(format!("gate denied ({}): {reason}", gate.subject())),
        };
    }
    if force || config_allows {
        ToolRunner::run_with_permissions(action, &Permissions::allow_all())
    } else {
        ActionResult {
            ok: false,
            data: String::new(),
            error: Some(format!("{tool_name} requires an explicit permission allow")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AllowAll;
    impl PolicyGate for AllowAll {
        fn subject(&self) -> String {
            "test:agent".into()
        }
        fn check_local(&self, _action: &CodeAction) -> LocalDecision {
            LocalDecision::Allow
        }
        async fn check_full(&self, _action: &CodeAction, _tool_name: &str) -> Result<(), String> {
            Ok(())
        }
    }

    struct DenyLocal;
    impl PolicyGate for DenyLocal {
        fn subject(&self) -> String {
            "test:agent".into()
        }
        fn check_local(&self, _action: &CodeAction) -> LocalDecision {
            LocalDecision::Deny("identity revoked".into())
        }
        async fn check_full(&self, _action: &CodeAction, _tool_name: &str) -> Result<(), String> {
            panic!("check_full must not run when check_local denies");
        }
    }

    struct DenyFull;
    impl PolicyGate for DenyFull {
        fn subject(&self) -> String {
            "test:agent".into()
        }
        fn check_local(&self, _action: &CodeAction) -> LocalDecision {
            LocalDecision::Allow
        }
        async fn check_full(&self, _action: &CodeAction, _tool_name: &str) -> Result<(), String> {
            Err("telos denied [budget]: over limit".into())
        }
    }

    #[tokio::test]
    async fn local_deny_short_circuits_before_full_check() {
        let result = dispatch_action(
            &DenyLocal,
            &CodeAction::Think {
                thought: "hi".into(),
            },
            "think",
            false,
            true,
        )
        .await;
        assert!(!result.ok);
        assert_eq!(
            result.error.unwrap(),
            "gate denied (test:agent): identity revoked"
        );
    }

    #[tokio::test]
    async fn full_deny_surfaces_reason() {
        let result = dispatch_action(
            &DenyFull,
            &CodeAction::Think {
                thought: "hi".into(),
            },
            "think",
            false,
            true,
        )
        .await;
        assert!(!result.ok);
        assert_eq!(
            result.error.unwrap(),
            "gate denied (test:agent): telos denied [budget]: over limit"
        );
    }

    #[tokio::test]
    async fn allowed_but_not_config_allowed_and_not_forced_is_denied() {
        let result = dispatch_action(
            &AllowAll,
            &CodeAction::Bash {
                command: "echo hi".into(),
            },
            "bash",
            false,
            false,
        )
        .await;
        assert!(!result.ok);
        assert_eq!(
            result.error.unwrap(),
            "bash requires an explicit permission allow"
        );
    }

    #[tokio::test]
    async fn allowed_and_forced_runs_the_action() {
        let result = dispatch_action(
            &AllowAll,
            &CodeAction::Think {
                thought: "hello".into(),
            },
            "think",
            true,
            false,
        )
        .await;
        assert!(result.ok);
        assert_eq!(result.data, "hello");
    }

    #[tokio::test]
    async fn dispatch_action_completes_well_under_10ms_for_a_local_action() {
        let start = std::time::Instant::now();
        let _ = dispatch_action(
            &AllowAll,
            &CodeAction::Think {
                thought: "timing".into(),
            },
            "think",
            true,
            false,
        )
        .await;
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 10,
            "dispatch_action took {elapsed:?}, expected < 10ms"
        );
    }
}
