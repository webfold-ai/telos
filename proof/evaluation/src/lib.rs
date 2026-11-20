// The proof-source shim: the production files, compiled verbatim and extracted by
// path. Nothing here is written for the extraction — every `mod` below is a
// `#[path]` onto a committed source file, so the extracted bodies are the ones the
// loop runs, not copies.
//
// The paths are repository-relative (three levels up from `proof/evaluation/src`),
// so the lane runs from any checkout or worktree and the frozen
// `IntentEvaluation/Extract.lean` records no machine's absolute path.
//
// This crate is `std`, not `no_std`: `crates/intent-core/src/selection/deployment.rs`
// names `String` in `IdentityTuple`, `DeploymentTarget` and `DeploymentState`, because
// an identity tuple is a set of digests. That `String` is the encoding boundary of
// the D15 decision and belongs to `deployment_ineligibility` and `decide_deployment`,
// not to the two `#[pure_core]` bodies this lane extracts; the extracted `ineligible`
// and `first_eligible` take and return integers, an enum and a `bool`.
//
// `selection/hard_axis.rs` and `selection/deployment.rs` are modules of
// `crates/intent-core/src/selection.rs`, and are compiled here as siblings of the
// other extracted modules for the reason `crates/intent-cli/src/evaluation/decision.rs`
// is: `selection.rs` itself needs `crate::components::novelty`, `crate::config::RrsiConfig`
// and `BTreeMap`, which would drag the whole `intent-core` crate into this shim. Both
// files compile standalone, so the shim compiles them at the crate root and the
// extracted module paths are `hard_axis::` and `deployment::` rather than
// `selection::hard_axis::` and `selection::deployment::` — the same flattening the
// other three modules already use.
#[path = "../../../crates/intent-agent/src/conversation.rs"]
pub mod conversation;
#[path = "../../../crates/intent-cli/src/evaluation/decision.rs"]
pub mod decision;
#[path = "../../../crates/intent-cli/src/evaluation/frame_admission.rs"]
pub mod frame_admission;
#[path = "../../../crates/intent-core/src/selection/deployment.rs"]
pub mod deployment;
#[path = "../../../crates/intent-core/src/selection/hard_axis.rs"]
pub mod hard_axis;
