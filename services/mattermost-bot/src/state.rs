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
        let repo_root = std::env::var("REPO_ROOT")
            .map(std::path::PathBuf::from)
            .or_else(|_| {
                std::env::var("CARGO_MANIFEST_DIR").map(std::path::PathBuf::from)
            })
            .map(|d| std::path::PathBuf::from(d).join("../.."))
            .and_then(|p| {
                std::fs::canonicalize(&p).map_err(|e| format!("repo root {p:?}: {e}"))
            })
            .map_err(|e: String| format!("REPO_ROOT / CARGO_MANIFEST_DIR: {e}"))?;

        tracing::info!("repo_root = {}", repo_root.display());

        let webhook_secret =
            std::env::var("MM_WEBHOOK_SECRET").map_err(|_| "MM_WEBHOOK_SECRET is not set")?;

        let policy_engine =
            PolicyEngine::from_repo(&repo_root).map_err(|e| format!("PolicyEngine::from_repo: {e}"))?;

        let bootstrap =
            std::env::var("AGENT_BOOTSTRAP_BUDGET").unwrap_or_else(|_| "50.00".into());
        let earned = std::env::var("AGENT_EARNED_BUDGET").unwrap_or_else(|_| "0.00".into());

        let agent = AgentContext {
            tenant_id: DEFAULT_TENANT.into(),
            earned_budget_available: Dec::from_strict(&earned).unwrap_or(Dec::ZERO),
            bootstrap_budget_remaining: Dec::from_strict(&bootstrap).unwrap_or(Dec::ZERO),
        };

        let tenant_uuid: Uuid = DEFAULT_TENANT
            .parse()
            .map_err(|_| "DEFAULT_TENANT is not a valid UUID")?;

        let ledger = Ledger::new(tenant_uuid);

        // PolicyEngine is held in an Arc and lives for the lifetime of AppState.
        // Planner requires a 'static reference to PolicyEngine, which is satisfied
        // because the Arc-owned PolicyEngine is guaranteed to live long enough.
        // SAFETY: PolicyEngine is immutable after construction (no borrowed refs).
        let policy_arc = Arc::new(policy_engine);
        let planner = Planner::new(
            agent.clone(),
            Self::as_static(Arc::as_ref(&policy_arc)),
        );

        Ok(Self {
            planner: Arc::new(planner),
            policy_engine: policy_arc,
            ledger: Arc::new(Mutex::new(ledger)),
            agent,
            webhook_secret,
            repo_root,
        })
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
