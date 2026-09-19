//! telos-core -- Phase 2: the Intent -> Spec -> Plan -> Task ->
//! DefinitionOfDone -> Check -> Verification pipeline
//! (docs/specs/agent-completion-governance-intent.md §4, steps 2-8;
//! docs/specs/claim-verification-loop.md, the normative source for step 7).
//!
//! ## What this crate honestly does not cover (Phase 2 scope, stated up
//! front rather than left implicit)
//!
//! - **Policy gate (step 3)** is `telos-policy`, already built in Phase 1.
//!   This crate does not gate an `Intent`; a caller runs `telos-policy`
//!   between recording an `Intent` and building a `Spec`.
//! - **Execution (step 6)** is the agent's own tool calls plus syndesi's
//!   trust/approval loop (`os/`, out of this crate's scope per the intent
//!   spec §5.5 -- a separate configurable component).
//! - **`VerificationMethod::ExternalQuery`** cannot auto-resolve. See
//!   `evaluator`'s module doc comment for why building a "caller supplies
//!   the answer" bypass would violate evaluator isolation rather than
//!   satisfy it.
//! - **Regression checking** (claim-verification-loop.md §4 step 4: a claim
//!   MUST NOT be Proved/Anchored if it regresses a previously-passing
//!   held-out check) and the **deployment ratchet** (§4 step 7) both
//!   require a held-out-check history / prior-benchmark store this crate
//!   does not yet build. Both are named, not faked.
//! - **Context-budget enforcement** (agent-completion-governance-intent.md
//!   §5.3: "a task that exceeds its budget MUST log why") -- `Task` carries
//!   `tokens_spent`/`context_budget` fields for a caller to populate, but
//!   this crate does not implement the context-injection layer that would
//!   measure or log against them.

pub mod dod;
pub mod evaluator;
pub mod intent;
pub mod persist;
pub mod plan;
pub mod spec;
pub mod task;

pub use dod::{Check, ClaimState, DefinitionOfDone, DodError, VerificationMethod};
pub use evaluator::verify_check;
pub use intent::Intent;
pub use persist::{persist_record, RecordKind};
pub use plan::Plan;
pub use spec::{Requirement, Rfc2119Keyword, Spec};
pub use task::{Task, TaskError, TaskStatus};
