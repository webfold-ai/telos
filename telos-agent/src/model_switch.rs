//! W25 — model switching: the one admission path for a model change, the priced
//! cache break, and the evaluation freeze that sits in front of it.
//!
//! `docs/ARCHITECTURE.md` §11: a main-stream switch is a `TurnInput` and MUST be
//! priced as a cache break. `docs/DIAGNOSTICS.md` §2.5: the break classifier's
//! highest-priority cause is `model_switch`, and its price is the labelled
//! counterfactual `cost_write(changed_suffix) − cost_read(changed_suffix)` at the
//! previous `rate_version`.
//!
//! ## W20 merge point
//!
//! W20 owns the real, derived break classifier and its rate tables. This module
//! defines the seam it plugs into: the [`BreakPricer`] trait. [`LocalPricer`] is
//! the minimal integer implementation this wave ships so the switch is testable
//! without W20; [`RegistryPricer`] is the real one, backed by
//! `telos_core::stats::rates::RateRegistry`, and both the production call
//! sites (the model loop and `telos-runtime model switch`) use it. The event stores
//! every input to the price (`suffix_tokens`, write/read micro-USD,
//! `rate_version`), so the price is recomputable from the record
//! (`docs/DIAGNOSTICS.md` §0.2/§2.5).
//!
//! ## Child modules
//!
//! Two concerns are split out, and each re-exports its public items here, so
//! every path above is unchanged by the split:
//!
//! - `pricing` — [`BreakCause`], [`BreakPrice`], [`PriceError`] and
//!   [`RegistryPricer`]: the priced-break algebra and the W20 rate-table pricer.
//! - `eval_record` — [`EvalMarkerEvent`], [`EvalReclaimEvent`], [`EvalClosedEvent`],
//!   [`EvalHolder`], [`active_eval_holder`] and [`is_process_alive`]: the
//!   long-lived shared record behind [`EvalGuard::begin_record`].

mod eval_record;
mod pricing;

use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::eventlog::EventLog;
use crate::providers::ModelRef;
use crate::types::{AgentError, Event, EventKind, Host, ToolCall, ToolResult, ToolSpec, Toolset};

pub use telos_core::settings::roles::POLICY_ROLE;
use telos_core::settings::roles::{RoleError, ROLE_NAMES};

pub use eval_record::*;
pub use pricing::*;

/// An active evaluation job. While one is active the policy model is frozen
/// (`docs/waves/w25-model-switching.md` T3); the id is carried into the refusal
/// so the operator can see *which* job holds the lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvalJob {
    pub id: String,
}

impl EvalJob {
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }
}

/// The evaluation state visible at a step boundary. `active` is `None` when no
/// evaluation job is active — not "an unknown job".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvalState {
    pub active: Option<EvalJob>,
}

/// The process-owned evaluation state. An eval job is owned by the process that
/// opened it: the suite-run guard installs it and the dispatch seam reads it,
/// rather than any caller volunteering an `active_job` field (major 1). No job
/// is active until [`EvalGuard::begin`] succeeds.
static EVAL_STATE: Mutex<Option<EvalJob>> = Mutex::new(None);

fn eval_slot() -> MutexGuard<'static, Option<EvalJob>> {
    // A poisoned lock still holds a valid `Option<EvalJob>`; recovering it keeps
    // the freeze fail-closed rather than panicking inside the seam.
    EVAL_STATE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// The active evaluation job in this process, if any.
pub fn active_eval_job() -> Option<EvalJob> {
    eval_slot().clone()
}

/// Snapshot the process-owned evaluation state.
pub fn eval_state() -> EvalState {
    EvalState {
        active: active_eval_job(),
    }
}

/// RAII ownership of one evaluation job. `telos-runtime run --suite` opens a guard
/// before dispatching any trial and releases it on EVERY exit path — normal
/// return, `?`, or an unwinding panic — because `Drop` clears the slot.
///
/// The guard is the one production constructor of an [`EvalJob`]: the freeze is
/// therefore real process state, not a value a caller can forget to pass.
#[derive(Debug)]
pub struct EvalGuard {
    job: EvalJob,
}

impl EvalGuard {
    /// Open the process's eval job. A second concurrent job is refused: the
    /// freeze would have an ambiguous owner.
    pub fn begin(id: impl Into<String>) -> Result<Self, SwitchError> {
        let job = EvalJob::new(id);
        let mut slot = eval_slot();
        if let Some(active) = slot.as_ref() {
            return Err(SwitchError::EvalJobActive {
                active: active.id.clone(),
                requested: job.id,
            });
        }
        *slot = Some(job.clone());
        drop(slot);
        Ok(Self { job })
    }

    pub fn job(&self) -> &EvalJob {
        &self.job
    }

    /// Prove that opening this job actually froze the policy model: a policy
    /// switch attempted now MUST be refused with THIS job named. A suite that
    /// cannot prove it refuses to run — an eval over an unpinned policy model
    /// would not be measuring what it claims.
    pub fn verify_policy_frozen(&self) -> Result<(), SwitchError> {
        match crate::seam::check_eval_freeze(POLICY_ROLE) {
            Err(SwitchError::EvalFrozen { job, .. }) if job == self.job.id => Ok(()),
            Ok(()) => Err(SwitchError::FreezeNotInEffect {
                job: self.job.id.clone(),
            }),
            Err(other) => Err(other),
        }
    }

    /// Open an evaluation job that measures a long-lived shared record.
    ///
    /// Persists `{pid, job_id, opened_at}` to the log. A live foreign holder
    /// causes this to refuse with [`SwitchError::ForeignEvalHolder`]. A stale
    /// holder (dead PID) is reclaimed by appending a receipted [`EvalReclaimEvent`].
    pub fn begin_record(id: impl Into<String>, log: &mut EventLog) -> Result<Self, SwitchError> {
        let job_id = id.into();
        let mut slot = eval_slot();
        if let Some(active) = slot.as_ref() {
            return Err(SwitchError::EvalJobActive {
                active: active.id.clone(),
                requested: job_id,
            });
        }
        if let Some(holder) = active_eval_holder(log.events()) {
            if holder.pid != std::process::id() && is_process_alive(holder.pid) {
                return Err(SwitchError::ForeignEvalHolder {
                    pid: holder.pid,
                    job: holder.job_id,
                    opened_at: holder.opened_at,
                });
            }
            let now = log
                .triad()
                .map(|t| t.wall_unix_ms as u64)
                .unwrap_or_else(current_time_ms);
            let reclaim = EvalReclaimEvent {
                stale_pid: holder.pid,
                stale_job_id: holder.job_id,
                stale_opened_at: holder.opened_at,
                reclaimed_by_pid: std::process::id(),
                reclaimed_by_job_id: job_id.clone(),
                reclaimed_at: now,
            };
            log.append(EventKind::EvalReclaim(reclaim))?;
        }
        let now = log
            .triad()
            .map(|t| t.wall_unix_ms as u64)
            .unwrap_or_else(current_time_ms);
        let marker = EvalMarkerEvent {
            pid: std::process::id(),
            job_id: job_id.clone(),
            opened_at: now,
        };
        log.append(EventKind::EvalMarker(marker))?;
        let job = EvalJob::new(job_id);
        *slot = Some(job.clone());
        drop(slot);
        Ok(Self { job })
    }

    /// Cleanly close this guard's hold on the long-lived shared record.
    pub fn close_record(&self, log: &mut EventLog) -> Result<Event, AgentError> {
        let now = log
            .triad()
            .map(|t| t.wall_unix_ms as u64)
            .unwrap_or_else(current_time_ms);
        let closed = EvalClosedEvent {
            pid: std::process::id(),
            job_id: self.job.id.clone(),
            closed_at: now,
        };
        log.append(EventKind::EvalClosed(closed))
    }
}

impl Drop for EvalGuard {
    fn drop(&mut self) {
        let mut slot = eval_slot();
        if slot.as_ref().map(|active| active.id.as_str()) == Some(self.job.id.as_str()) {
            *slot = None;
        }
    }
}

/// The price of a switch's prefix break. `None` means no break exists: the
/// reference did not change, or the break could not be priced (no rate table
/// for the old model). A pricer MUST return `Some` whenever the prefix changes
/// **and** it can price the break from a real rate table: an unmeasured break is
/// not a zero-price break (unknown ≠ zero), so a missing table yields `None`
/// with a named reason, never a fabricated or zero number.
pub trait BreakPricer {
    fn price_model_switch(&self, old: &ModelRef, new: &ModelRef) -> Option<BreakPrice>;
}

/// The minimal local pricer (W25). It is deliberately a small integer model
/// and the test seam for the priced-break contract; production prices through
/// [`RegistryPricer`], which is backed by the W20 rate tables.
///
/// Defaults are micro-USD per 1,000 tokens, chosen so a switch over the default
/// suffix is a small positive number in tests; they are a local rate, not a
/// vendor claim. The fields are private and every construction validates
/// `write >= read >= 0` (and that the rates cannot overflow `i64`), so
/// [`BreakPrice::micro_usd`] can never be negative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPricer {
    rate_version: String,
    /// Changed-suffix size in tokens.
    suffix_tokens: u64,
    write_micro_usd_per_1k: i64,
    read_micro_usd_per_1k: i64,
}

impl Default for LocalPricer {
    fn default() -> Self {
        Self {
            rate_version: "w25-local-v1".into(),
            suffix_tokens: 1_000,
            write_micro_usd_per_1k: 270,
            read_micro_usd_per_1k: 27,
        }
    }
}

impl LocalPricer {
    /// Construct a validated pricer. A negative rate, `write < read`, or a
    /// `suffix_tokens × rate` product that would overflow `i64` is a typed
    /// refusal (`PriceError`), never a silently negative or wrapped price.
    pub fn new(
        rate_version: impl Into<String>,
        suffix_tokens: u64,
        write_micro_usd_per_1k: i64,
        read_micro_usd_per_1k: i64,
    ) -> Result<Self, PriceError> {
        if write_micro_usd_per_1k < 0 {
            return Err(PriceError::NegativeRate {
                which: "write",
                value: write_micro_usd_per_1k,
            });
        }
        if read_micro_usd_per_1k < 0 {
            return Err(PriceError::NegativeRate {
                which: "read",
                value: read_micro_usd_per_1k,
            });
        }
        if write_micro_usd_per_1k < read_micro_usd_per_1k {
            return Err(PriceError::RateOrder {
                write: write_micro_usd_per_1k,
                read: read_micro_usd_per_1k,
            });
        }
        for rate in [write_micro_usd_per_1k, read_micro_usd_per_1k] {
            if (suffix_tokens as i128) * (rate as i128) > i64::MAX as i128 {
                return Err(PriceError::Overflow {
                    suffix_tokens,
                    rate,
                });
            }
        }
        Ok(Self {
            rate_version: rate_version.into(),
            suffix_tokens,
            write_micro_usd_per_1k,
            read_micro_usd_per_1k,
        })
    }

    fn cost(&self, per_1k: i64) -> i64 {
        // `new` has proven `suffix_tokens × per_1k` fits i64, so the i128
        // product and the division are exact.
        ((self.suffix_tokens as i128) * (per_1k as i128) / 1_000) as i64
    }
}

impl BreakPricer for LocalPricer {
    fn price_model_switch(&self, old: &ModelRef, new: &ModelRef) -> Option<BreakPrice> {
        if old == new {
            return None;
        }
        Some(BreakPrice {
            cause: BreakCause::ModelSwitch,
            suffix_tokens: self.suffix_tokens,
            write_micro_usd: self.cost(self.write_micro_usd_per_1k),
            read_micro_usd: self.cost(self.read_micro_usd_per_1k),
            rate_version: self.rate_version.clone(),
        })
    }
}

/// A model switch as it lands in the event log (W25 T2). The old/new references
/// and the reason are the decision's inputs; the price is the labelled
/// counterfactual, present iff the prefix broke.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSwitchEvent {
    pub old: String,
    pub new: String,
    pub reason: String,
    /// The role the new model was chosen for (`policy`, `critic`, …).
    pub role: String,
    /// `None` means no price was measured: the reference did not change (no
    /// break), or the old model has no rate table in the registry (unknown ≠
    /// zero). It is never a zero price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<BreakPrice>,
}

impl ModelSwitchEvent {
    /// The changed-suffix span is the whole train here (no prefix survives a
    /// model change); every price input is on the event.
    pub fn price_micro_usd(&self) -> Option<i64> {
        self.price.as_ref().map(BreakPrice::micro_usd)
    }
}

/// The context of one switch decision. The active evaluation job is NOT here:
/// the freeze reads process-owned state at the seam (major 1), so a caller
/// cannot omit or forge it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwitchCtx<'a> {
    /// The role the target model is chosen for.
    pub role: &'a str,
    /// Why the switch is happening (operator, analyst, …).
    pub reason: &'a str,
}

impl<'a> SwitchCtx<'a> {
    pub fn new(role: &'a str, reason: &'a str) -> Self {
        Self { role, reason }
    }

    /// The main-loop policy context.
    pub fn policy(reason: &'a str) -> Self {
        Self::new(POLICY_ROLE, reason)
    }
}

/// A typed switch refusal. The freeze arm names the job; the role arm carries
/// the known list (T1); the model arm names the bad reference.
#[derive(Debug)]
pub enum SwitchError {
    UnknownRole(telos_core::settings::roles::RoleError),
    /// T3: the evaluation freeze refused the switch.
    EvalFrozen {
        job: String,
        role: String,
    },
    /// A second evaluation job cannot open while one is active in this process.
    EvalJobActive {
        active: String,
        requested: String,
    },
    /// `EvalGuard::verify_policy_frozen` found the freeze was NOT in effect.
    FreezeNotInEffect {
        job: String,
    },
    /// The target is not `provider/model`.
    InvalidModel(String),
    Host(AgentError),
    /// A live foreign evaluation job holds the shared record.
    ForeignEvalHolder {
        pid: u32,
        job: String,
        opened_at: u64,
    },
}

impl std::fmt::Display for SwitchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SwitchError::UnknownRole(e) => write!(f, "{e}"),
            SwitchError::EvalFrozen { job, role } => write!(
                f,
                "model switch refused: evaluation job `{job}` is active and the \
                 `{role}` model is frozen until it finishes"
            ),
            SwitchError::EvalJobActive { active, requested } => write!(
                f,
                "cannot open evaluation job `{requested}`: job `{active}` is \
                 already active in this process"
            ),
            SwitchError::FreezeNotInEffect { job } => write!(
                f,
                "evaluation job `{job}` is not frozen: a policy model switch \
                 would be admitted"
            ),
            SwitchError::InvalidModel(m) => write!(f, "invalid model reference: {m}"),
            SwitchError::Host(e) => write!(f, "{e}"),
            SwitchError::ForeignEvalHolder { pid, job, opened_at } => write!(
                f,
                "model switch refused: evaluation job `{job}` is actively held on shared record by live process (pid {pid}, opened at {opened_at})"
            ),
        }
    }
}

impl std::error::Error for SwitchError {}

impl From<AgentError> for SwitchError {
    fn from(e: AgentError) -> Self {
        SwitchError::Host(e)
    }
}

/// Validate a role against the finite registry (`ROLE_NAMES`, W25 T1). Every
/// admission path calls this FIRST: an unknown role is a typed error carrying
/// the known list and MUST NOT append an event, no matter whether the target
/// came from `--to` or from role resolution.
pub fn validate_role(role: &str) -> Result<(), SwitchError> {
    if ROLE_NAMES.contains(&role) {
        Ok(())
    } else {
        Err(SwitchError::UnknownRole(RoleError::Unknown {
            requested: role.to_string(),
            known: &ROLE_NAMES,
        }))
    }
}

/// Admit one switch at a step boundary and append exactly one `model_switch`
/// event. This is the core called by [`crate::seam::admit_model_switch`], which
/// owns the evaluation freeze; it validates the role and the references, prices
/// the break, and records the event.
pub(crate) fn admit_switch<F>(
    append: &mut F,
    current: &str,
    new_model: &str,
    ctx: &SwitchCtx<'_>,
    pricer: &dyn BreakPricer,
) -> Result<ModelSwitchEvent, SwitchError>
where
    F: FnMut(EventKind) -> Result<Event, AgentError>,
{
    validate_role(ctx.role)?;
    let old = ModelRef::parse(current).map_err(|e| SwitchError::InvalidModel(e.to_string()))?;
    let new = ModelRef::parse(new_model).map_err(|e| SwitchError::InvalidModel(e.to_string()))?;
    let price = pricer.price_model_switch(&old, &new);
    let event = ModelSwitchEvent {
        old: format!("{}/{}", old.provider, old.model),
        new: format!("{}/{}", new.provider, new.model),
        reason: ctx.reason.to_string(),
        role: ctx.role.to_string(),
        price,
    };
    append(EventKind::ModelSwitch(event.clone()))?;
    Ok(event)
}

/// The current model for one role, folded from the record in log order.
/// `session_started.model` is the policy baseline (the session's one base
/// model); a `model_switch` sets the model for *its own* `role` only. Switching
/// `critic` therefore never moves `policy` (major 2). A non-policy role with no
/// switch of its own returns `None`, so the caller falls back to that role's
/// configured model rather than borrowing another role's.
pub fn current_model_for_role(events: &[Event], role: &str) -> Option<String> {
    let mut base = None;
    let mut current = None;
    for event in events {
        match &event.kind {
            EventKind::SessionStarted(s) => base = Some(s.model.clone()),
            EventKind::ModelSwitch(m) if m.role == role => current = Some(m.new.clone()),
            _ => {}
        }
    }
    if current.is_some() {
        return current;
    }
    if role == POLICY_ROLE {
        base
    } else {
        None
    }
}

/// The session's current **policy** model: the last `session_started` or
/// policy `model_switch` `new` value, in log order. Kept for call sites that
/// mean "the model of the main stream"; use [`current_model_for_role`] for any
/// other role.
pub fn current_model(events: &[Event]) -> Option<String> {
    current_model_for_role(events, POLICY_ROLE)
}

/// The model recorded by the first `session_started` event, if the record has
/// one. A switch requires this: a dangling `model_switch` with no session start
/// is a corrupt/hand-edited log, not a switchable session (moderate 5).
pub fn session_start_model(events: &[Event]) -> Option<String> {
    events.iter().find_map(|event| match &event.kind {
        EventKind::SessionStarted(s) => Some(s.model.clone()),
        _ => None,
    })
}

/// A [`Host`] that only appends events — the `telos-runtime model switch` seam adapter.
/// A model switch is not a tool call, so there is no executor: [`Host::execute`]
/// is unreachable and denies rather than pretending to run something.
pub struct EventHost {
    log: EventLog,
}

impl EventHost {
    /// Open an existing log for appending. Missing or broken records are typed
    /// errors, never a silent fresh log.
    pub fn open(path: &std::path::Path) -> Result<Self, AgentError> {
        Ok(Self {
            log: EventLog::open(path)?,
        })
    }

    pub fn events(&self) -> &[Event] {
        self.log.events()
    }
}

impl Host for EventHost {
    fn approval_mode(&self) -> crate::types::ApprovalMode {
        crate::types::ApprovalMode::Sovereign
    }

    fn toolset(&self) -> Toolset {
        Toolset::Coding
    }

    fn tool_specs(&self) -> &[ToolSpec] {
        &[]
    }

    fn cancelled(&self) -> bool {
        false
    }

    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        self.log.append(kind)
    }

    fn execute(&mut self, call: &ToolCall) -> ToolResult {
        ToolResult::denied(&call.call_id, "no executor: model switching only")
    }

    fn events(&self) -> &[Event] {
        self.log.events()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use telos_core::stats::rates::{RateRegistry, RateTable};

    fn model(s: &str) -> ModelRef {
        ModelRef::parse(s).expect("valid reference")
    }

    /// A W20 rate table in micro-USD per 1M tokens: $0.14 write, $0.014 read.
    fn table(version: &str) -> RateTable {
        RateTable {
            version: version.into(),
            currency: "USD".into(),
            input: 140_000,
            output: 280_000,
            reasoning: 280_000,
            cache_read: 14_000,
            cache_write: 140_000,
            tiers: vec![],
            effective_from: "2026-09-01".into(),
        }
    }

    #[test]
    fn local_pricer_is_no_break_for_the_same_reference() {
        let pricer = LocalPricer::default();
        let m = model("deepseek/deepseek-chat");
        assert_eq!(pricer.price_model_switch(&m, &m), None);
    }

    #[test]
    fn local_pricer_reports_integer_micro_usd() {
        let pricer = LocalPricer::new("test-v1", 1_000, 270, 27).expect("valid rates");
        let price = pricer
            .price_model_switch(&model("deepseek/a"), &model("deepseek/b"))
            .expect("a changed reference is a break");
        assert_eq!(price.cause, BreakCause::ModelSwitch);
        assert_eq!(price.write_micro_usd, 270);
        assert_eq!(price.read_micro_usd, 27);
        assert_eq!(price.micro_usd(), 243);
        assert_eq!(price.rate_version, "test-v1");
    }

    /// Minor 7: `write < read` and negative rates are construction refusals, so
    /// a negative `micro_usd` is impossible rather than silently returned.
    #[test]
    fn local_pricer_refuses_a_negative_break() {
        let err = LocalPricer::new("v", 1_000, 27, 270).expect_err("write < read MUST refuse");
        assert_eq!(
            err,
            PriceError::RateOrder {
                write: 27,
                read: 270
            }
        );
        assert!(err.to_string().contains("negative"), "{err}");

        let err = LocalPricer::new("v", 1_000, -1, 5).expect_err("a negative rate MUST refuse");
        assert_eq!(
            err,
            PriceError::NegativeRate {
                which: "write",
                value: -1
            }
        );

        let err =
            LocalPricer::new("v", 1_000, i64::MAX, 0).expect_err("an overflowing cost MUST refuse");
        assert!(
            matches!(
                err,
                PriceError::Overflow {
                    suffix_tokens: 1_000,
                    ..
                }
            ),
            "{err:?}"
        );

        // The default rates remain valid and produce a positive price.
        let price = LocalPricer::default()
            .price_model_switch(&model("deepseek/a"), &model("deepseek/b"))
            .expect("priced");
        assert!(price.micro_usd() > 0, "{}", price.micro_usd());
    }

    /// The W20 merge point: the price and the `rate_version` on the event both
    /// come from the rate table, and the number is the W20 engine's
    /// `write - read` at that table's rates. Fixture: $0.14/1M write,
    /// $0.014/1M read, 1M tokens per micro-USD unit.
    #[test]
    fn registry_pricer_prices_from_the_rate_table() {
        let mut reg = RateRegistry::new();
        reg.insert("deepseek", "deepseek-chat", table("ds-2026-09-01"))
            .expect("the fixture table carries no negative price");
        let pricer = RegistryPricer::new(reg, 1_000_000).expect("valid suffix");
        let price = pricer
            .price_model_switch(
                &model("deepseek/deepseek-chat"),
                &model("google/gemini-2.5-flash"),
            )
            .expect("a known model is priced");
        assert_eq!(price.cause, BreakCause::ModelSwitch);
        assert_eq!(price.rate_version, "ds-2026-09-01", "the table's version");
        assert_eq!(price.suffix_tokens, 1_000_000);
        // 1M tokens x 140_000 micro-USD/1M = 140_000 micro-USD written; the
        // read it displaces is 14_000.
        assert_eq!(price.write_micro_usd, 140_000);
        assert_eq!(price.read_micro_usd, 14_000);
        assert_eq!(price.micro_usd(), 126_000);
    }

    /// The residual this pricer closes: the local label `w25-local-v1` is gone
    /// from the production path, and two tables price differently.
    #[test]
    fn registry_pricer_stamps_the_table_version_not_a_local_label() {
        let mut reg = RateRegistry::new();
        reg.insert("deepseek", "a", table("ds-2026-09-01"))
            .expect("the fixture table carries no negative price");
        reg.insert("deepseek", "b", table("ds-2026-10-01"))
            .expect("the fixture table carries no negative price");
        let pricer = RegistryPricer::new(reg, 1_000_000).expect("valid suffix");
        for (old, version) in [("a", "ds-2026-09-01"), ("b", "ds-2026-10-01")] {
            let price = pricer
                .price_model_switch(&model(&format!("deepseek/{old}")), &model("deepseek/c"))
                .expect("priced");
            assert_eq!(price.rate_version, version);
            assert_ne!(price.rate_version, "w25-local-v1");
        }
    }

    /// Unknown ≠ zero: a model with no table is admitted unpriced, and the
    /// pricer names it. A zero or fabricated number is the failure.
    #[test]
    fn registry_pricer_refuses_to_price_an_unknown_model() {
        let mut reg = RateRegistry::new();
        reg.insert("deepseek", "deepseek-chat", table("ds-2026-09-01"))
            .expect("the fixture table carries no negative price");
        let pricer = RegistryPricer::new(reg, 1_000_000).expect("valid suffix");
        let old = model("nosuchvendor/nosuchmodel");
        let new = model("deepseek/deepseek-chat");
        assert_eq!(pricer.price_model_switch(&old, &new), None, "unpriced");
        let reason = pricer
            .unpriced(&old, &new)
            .expect("an unknown model is named");
        assert!(reason.contains("nosuchvendor/nosuchmodel"), "{reason}");
        assert!(reason.contains("no rate table"), "{reason}");
        // The *new* model having no table does not unprice the break: the
        // counterfactual is priced at the previous rate_version (the old
        // model's table).
        let price = pricer
            .price_model_switch(
                &model("deepseek/deepseek-chat"),
                &model("google/gemini-2.5-flash"),
            )
            .expect("priced at the old model's table");
        assert_eq!(price.rate_version, "ds-2026-09-01");
    }

    /// W32 T6: a recall prices the same way a switch does — `write − read` at
    /// the model's table — and an unknown model stays unpriced, never zero.
    #[test]
    fn registry_pricer_prices_a_recall_block_and_unprices_an_unknown_model() {
        let mut reg = RateRegistry::new();
        reg.insert("deepseek", "deepseek-chat", table("ds-2026-09-01"))
            .expect("the fixture table carries no negative price");
        let pricer = RegistryPricer::new(reg, 1_000_000).expect("valid suffix");
        let price = pricer
            .price_recall_block(&model("deepseek/deepseek-chat"), 1_000_000)
            .expect("a known model is priced");
        assert_eq!(price.suffix_tokens, 1_000_000);
        assert_eq!(price.write_micro_usd, 140_000);
        assert_eq!(price.read_micro_usd, 14_000);
        assert_eq!(price.micro_usd(), 126_000);
        assert_eq!(price.rate_version, "ds-2026-09-01");
        // Unknown ≠ zero: no table for the model, so no price at all.
        assert_eq!(
            pricer.price_recall_block(&model("nosuchvendor/nosuchmodel"), 1_000_000),
            None,
            "an unknown model MUST be unpriced, never zero"
        );
        // An empty block has no write to price (absent, never zero).
        assert_eq!(
            pricer.price_recall_block(&model("deepseek/deepseek-chat"), 0),
            None
        );
    }

    /// A pinned version prices only at that version; the latest version is the
    /// fallback when nothing is pinned.
    #[test]
    fn registry_pricer_version_selection() {
        let mut reg = RateRegistry::new();
        reg.insert("deepseek", "a", table("ds-2026-09-01"))
            .expect("the fixture table carries no negative price");
        reg.insert("deepseek", "a", table("ds-2026-10-01"))
            .expect("the fixture table carries no negative price");
        let old = model("deepseek/a");
        let new = model("deepseek/b");
        let latest = RegistryPricer::new(reg.clone(), 1_000_000).expect("valid suffix");
        assert_eq!(
            latest
                .price_model_switch(&old, &new)
                .expect("priced")
                .rate_version,
            "ds-2026-10-01",
            "the greatest version is the latest"
        );
        let pinned =
            RegistryPricer::pinned(reg.clone(), "ds-2026-09-01", 1_000_000).expect("valid suffix");
        assert_eq!(
            pinned
                .price_model_switch(&old, &new)
                .expect("priced")
                .rate_version,
            "ds-2026-09-01"
        );
        let missing = RegistryPricer::pinned(reg, "ds-1999-01-01", 1_000_000).expect("valid");
        assert_eq!(missing.price_model_switch(&old, &new), None, "unpriced");
        assert!(missing
            .unpriced(&old, &new)
            .expect("named")
            .contains("ds-1999-01-01"));
    }

    /// No prefix change is no break, and is not reported as an unpriced break.
    #[test]
    fn registry_pricer_separates_no_break_from_unpriced() {
        let mut reg = RateRegistry::new();
        reg.insert("deepseek", "a", table("ds-2026-09-01"))
            .expect("the fixture table carries no negative price");
        let pricer = RegistryPricer::new(reg, 1_000_000).expect("valid suffix");
        let m = model("deepseek/a");
        assert_eq!(pricer.price_model_switch(&m, &m), None);
        assert_eq!(pricer.unpriced(&m, &m), None, "no break, no reason");
        // A suffix that cannot be counted is a construction refusal.
        assert!(matches!(
            RegistryPricer::new(RateRegistry::new(), u64::MAX),
            Err(PriceError::SuffixTokens { .. })
        ));
    }

    #[test]
    fn current_model_folds_the_record() {
        use crate::types::SessionStarted;

        let events = vec![
            Event::new(
                0,
                EventKind::SessionStarted(SessionStarted {
                    session_id: "s".into(),
                    model: "deepseek/a".into(),
                    approval: crate::types::ApprovalMode::Sovereign,
                    toolset: Toolset::Coding,
                    title: None,
                }),
            ),
            Event::new(
                1,
                EventKind::ModelSwitch(ModelSwitchEvent {
                    old: "deepseek/a".into(),
                    new: "deepseek/b".into(),
                    reason: "operator".into(),
                    role: POLICY_ROLE.into(),
                    price: None,
                }),
            ),
        ];
        assert_eq!(current_model(&events).as_deref(), Some("deepseek/b"));
    }

    /// Major 2: a switch for one role moves only that role. The policy baseline
    /// is `session_started.model`; a `critic` switch never becomes policy.
    #[test]
    fn current_model_is_per_role() {
        use crate::types::SessionStarted;

        let switch = |seq: u64, role: &str, new: &str| {
            Event::new(
                seq,
                EventKind::ModelSwitch(ModelSwitchEvent {
                    old: "deepseek/a".into(),
                    new: new.into(),
                    reason: "operator".into(),
                    role: role.into(),
                    price: None,
                }),
            )
        };
        let events = vec![
            Event::new(
                0,
                EventKind::SessionStarted(SessionStarted {
                    session_id: "s".into(),
                    model: "mock/recorded".into(),
                    approval: crate::types::ApprovalMode::Sovereign,
                    toolset: Toolset::Coding,
                    title: None,
                }),
            ),
            switch(1, "critic", "deepseek/reasoner"),
            switch(2, POLICY_ROLE, "google/gemini-2.5-flash"),
        ];
        assert_eq!(
            current_model_for_role(&events, POLICY_ROLE).as_deref(),
            Some("google/gemini-2.5-flash")
        );
        assert_eq!(
            current_model_for_role(&events, "critic").as_deref(),
            Some("deepseek/reasoner")
        );
        assert_eq!(
            current_model_for_role(&events, "analyst"),
            None,
            "a role with no switch of its own has no recorded model"
        );
    }

    struct Guard(std::path::PathBuf);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_dir() -> (std::path::PathBuf, Guard) {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("intent-eval-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        let guard = Guard(p.clone());
        (p, guard)
    }

    fn dead_pid() -> u32 {
        let mut child = std::process::Command::new("true")
            .spawn()
            .expect("spawn true");
        let id = child.id();
        child.wait().expect("wait true");
        assert!(!is_process_alive(id), "exited child must be dead");
        id
    }

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn marker_round_trip() {
        let (dir, _g) = test_dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).expect("create log");

        let marker = EvalMarkerEvent {
            pid: std::process::id(),
            job_id: "eval-round-trip".into(),
            opened_at: 1_700_000_000_000,
        };
        log.append(EventKind::EvalMarker(marker.clone()))
            .expect("append marker");

        let reclaim = EvalReclaimEvent {
            stale_pid: 99999,
            stale_job_id: "stale-job".into(),
            stale_opened_at: 1_699_999_999_000,
            reclaimed_by_pid: std::process::id(),
            reclaimed_by_job_id: "eval-round-trip".into(),
            reclaimed_at: 1_700_000_000_100,
        };
        log.append(EventKind::EvalReclaim(reclaim.clone()))
            .expect("append reclaim");

        let closed = EvalClosedEvent {
            pid: std::process::id(),
            job_id: "eval-round-trip".into(),
            closed_at: 1_700_000_001_000,
        };
        log.append(EventKind::EvalClosed(closed.clone()))
            .expect("append closed");

        let replayed = crate::eventlog::replay(&path).expect("replay log");
        let kinds: Vec<_> = replayed.events.into_iter().map(|e| e.kind).collect();
        assert!(kinds.contains(&EventKind::EvalMarker(marker)));
        assert!(kinds.contains(&EventKind::EvalReclaim(reclaim)));
        assert!(kinds.contains(&EventKind::EvalClosed(closed)));
    }

    #[test]
    fn ctrl_w25_live_foreign_holder_refuses_and_stale_is_reclaimed() {
        let _lock = TEST_LOCK.lock().unwrap();
        let (dir, _g) = test_dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).expect("create log");

        // 1) Seed a live foreign holder (pid 1 is always running and foreign).
        let live_pid = 1u32;
        assert_ne!(live_pid, std::process::id());
        assert!(is_process_alive(live_pid), "pid 1 must be alive");
        log.append(EventKind::EvalMarker(EvalMarkerEvent {
            pid: live_pid,
            job_id: "foreign-live-suite".into(),
            opened_at: 1000,
        }))
        .expect("seed live foreign marker");

        // Opening the guard over the shared record MUST refuse because the foreign holder is live.
        let refused = EvalGuard::begin_record("my-suite", &mut log);
        match refused {
            Err(SwitchError::ForeignEvalHolder {
                pid,
                job,
                opened_at,
            }) => {
                assert_eq!(pid, live_pid);
                assert_eq!(job, "foreign-live-suite");
                assert_eq!(opened_at, 1000);
            }
            other => panic!("a live foreign holder MUST refuse: got {other:?}"),
        }

        // 2) Seed a stale holder (dead PID).
        let d_pid = dead_pid();
        let (dir2, _g2) = test_dir();
        let path2 = dir2.join("events.jsonl");
        let mut log2 = EventLog::create(&path2).expect("create log2");
        log2.append(EventKind::EvalMarker(EvalMarkerEvent {
            pid: d_pid,
            job_id: "stale-crashed-suite".into(),
            opened_at: 500,
        }))
        .expect("seed stale marker");

        // Opening the guard over the shared record MUST reclaim the dead holder.
        let guard = EvalGuard::begin_record("reclaiming-suite", &mut log2)
            .expect("stale holder MUST be reclaimable, not fatal");
        assert_eq!(guard.job().id, "reclaiming-suite");

        // Reclaim receipt event MUST precede the new marker in the log.
        let events = log2.events();
        let reclaim_event = events
            .iter()
            .find_map(|e| match &e.kind {
                EventKind::EvalReclaim(r) => Some(r),
                _ => None,
            })
            .expect("reclaim receipt event MUST be recorded");
        assert_eq!(reclaim_event.stale_pid, d_pid);
        assert_eq!(reclaim_event.stale_job_id, "stale-crashed-suite");
        assert_eq!(reclaim_event.reclaimed_by_pid, std::process::id());
        assert_eq!(reclaim_event.reclaimed_by_job_id, "reclaiming-suite");

        let holder = active_eval_holder(log2.events()).expect("new holder active");
        assert_eq!(holder.pid, std::process::id());
        assert_eq!(holder.job_id, "reclaiming-suite");

        // Clean close releases the hold.
        guard.close_record(&mut log2).expect("close record");
        assert!(active_eval_holder(log2.events()).is_none());
        drop(guard);
    }

    #[test]
    fn stale_holder_reclaim() {
        let _lock = TEST_LOCK.lock().unwrap();
        let (dir, _g) = test_dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).expect("create log");

        let d_pid = dead_pid();
        log.append(EventKind::EvalMarker(EvalMarkerEvent {
            pid: d_pid,
            job_id: "dead-job".into(),
            opened_at: 100,
        }))
        .expect("append dead marker");

        let holder = active_eval_holder(log.events()).expect("holder exists");
        assert_eq!(holder.pid, d_pid);

        let guard = EvalGuard::begin_record("new-job", &mut log).expect("reclaim succeeds");
        assert_eq!(guard.job().id, "new-job");

        let current = active_eval_holder(log.events()).expect("holder active");
        assert_eq!(current.pid, std::process::id());
        assert_eq!(current.job_id, "new-job");

        guard.close_record(&mut log).expect("clean close");
        assert!(active_eval_holder(log.events()).is_none());
        drop(guard);
    }

    #[test]
    fn live_holder_refusal() {
        let _lock = TEST_LOCK.lock().unwrap();
        let (dir, _g) = test_dir();
        let path = dir.join("events.jsonl");
        let mut log = EventLog::create(&path).expect("create log");

        let live_pid = 1u32;
        log.append(EventKind::EvalMarker(EvalMarkerEvent {
            pid: live_pid,
            job_id: "live-job".into(),
            opened_at: 200,
        }))
        .expect("append live marker");

        let count_before = log.len();
        let err =
            EvalGuard::begin_record("another-job", &mut log).expect_err("live holder must refuse");
        assert!(matches!(err, SwitchError::ForeignEvalHolder { .. }));
        assert_eq!(
            log.len(),
            count_before,
            "refused begin_record must append nothing"
        );
    }
}
