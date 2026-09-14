//! Shared application state — initialised once at startup.

use margin_ledger::{Dec, Ledger};
use margin_planner::Planner;
use margin_policy::{AgentContext, PolicyEngine};
use std::sync::Arc;
use tokio::sync::Mutex;
use uuid::Uuid;

/// Agent identity used for proposal authorization in this service.
/// In a multi-tenant deployment this would be extracted from the Mattermost
/// incoming webhook payload (e.g. the bot's own `tenant_id` claim).
const DEFAULT_TENANT: &str = "00000000-0000-0000-0000-000000000000";

/// The core shared state — clone is cheap because the inner engines are
/// read-only after construction.
#[derive(Clone)]
pub struct AppState {
    /// The read-only planner (borrows the policy engine).
    pub planner: Arc<Planner<'static>>,
    /// The read-only policy engine — shared so both the planner and direct
    /// authorize calls see the same Cedar + ZEN state.
    pub policy_engine: Arc<PolicyEngine>,
    /// The in-memory append-only ledger.
    pub ledger: Arc<Mutex<Ledger>>,
    /// The agent principal for authorize calls.
    pub agent: AgentContext,
    /// Inbound webhook shared secret.
    pub webhook_secret: String,
    /// Resolved repo root path.
    pub repo_root: std::path::PathBuf,
}

impl AppState {
    /// Build `AppState` from environment variables.
    ///
    /// `REPO_ROOT`           — path to the margin repo root
    ///                         (default: derived from CARGO_MANIFEST_DIR)
    /// `MM_WEBHOOK_SECRET`   — required; service refuses to start without it
    /// `AGENT_BOOTSTRAP_BUDGET` — optional (default "50.00")
    /// `AGENT_EARNED_BUDGET`    — optional (default "0.00")
    pub fn from_env() -> Result<Self, String> {
        let repo_root = {
            let base = match std::env::var("REPO_ROOT") {
                Ok(v) => std::path::PathBuf::from(v),
                Err(_) => match std::env::var("CARGO_MANIFEST_DIR") {
                    Ok(v) => std::path::PathBuf::from(v).join("../.."),
                    Err(e) => {
                        return Err(format!("REPO_ROOT / CARGO_MANIFEST_DIR: neither set: {e}"))
                    }
                },
            };
            std::fs::canonicalize(&base)
                .map_err(|e| format!("repo root {}: {e}", base.display()))?
        };

        tracing::info!("repo_root = {}", repo_root.display());

        let webhook_secret =
            std::env::var("MM_WEBHOOK_SECRET").map_err(|_| "MM_WEBHOOK_SECRET is not set")?;

        let policy_engine = PolicyEngine::from_repo(&repo_root)
            .map_err(|e| format!("PolicyEngine::from_repo: {e}"))?;

        let bootstrap = std::env::var("AGENT_BOOTSTRAP_BUDGET").unwrap_or_else(|_| "50.00".into());
        let earned = std::env::var("AGENT_EARNED_BUDGET").unwrap_or_else(|_| "0.00".into());

        let agent = AgentContext {
            tenant_id: DEFAULT_TENANT.into(),
            earned_budget_available: Dec::from_strict(&earned).unwrap_or(Dec::ZERO),
            bootstrap_budget_remaining: Dec::from_strict(&bootstrap).unwrap_or(Dec::ZERO),
        };

        Ok(Self::from_parts(
            policy_engine,
            agent,
            webhook_secret,
            repo_root,
        ))
    }

    /// Assemble an `AppState` from already-loaded components.
    ///
    /// Shared by `from_env` (production) and the integration tests. The engine
    /// is placed in its `Arc` FIRST and the planner's `'static` reference is
    /// derived from the Arc's heap allocation — never from a stack local,
    /// which would dangle as soon as the local was moved or dropped.
    pub fn from_parts(
        policy_engine: PolicyEngine,
        agent: AgentContext,
        webhook_secret: String,
        repo_root: std::path::PathBuf,
    ) -> Self {
        let tenant_uuid: Uuid = agent.tenant_id.parse().unwrap_or_else(|_| Uuid::nil());
        let ledger = Ledger::new(tenant_uuid);

        let policy_arc = Arc::new(policy_engine);
        let planner = Planner::new(agent.clone(), Self::as_static(Arc::as_ref(&policy_arc)));

        Self {
            planner: Arc::new(planner),
            policy_engine: policy_arc,
            ledger: Arc::new(Mutex::new(ledger)),
            agent,
            webhook_secret,
            repo_root,
        }
    }

    /// Promote a borrowed PolicyEngine reference to a 'static lifetime.
    /// Safe because PolicyEngine is immutable and owns all its data.
    #[allow(unsafe_code)]
    fn as_static<'s>(p: &'s PolicyEngine) -> &'static PolicyEngine {
        // Safety: PolicyEngine contains no borrowed pointers — all fields are owned.
        // Converting &PolicyEngine → &'static PolicyEngine is a lifetime widening
        // that is sound precisely because the referent is never mutated or freed
        // while this reference is live (it lives inside Arc<AppState>).
        unsafe { std::mem::transmute::<&'s PolicyEngine, &'static PolicyEngine>(p) }
    }
}
