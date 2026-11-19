//! The Aeneas fragment cores (`docs/PROOF.md` §1, W15-T2–T5).
//!
//! These modules hold the integer/fixed-point *fragment* of four decision cores.
//! They are dependency-free, allocation-free, and use only the in-fragment types
//! (integers, `bool`, slices, bounded loops) so Charon/Aeneas can extract them
//! without seeing an `f64`, a `String`, a `HashMap`, or an OS path.
//!
//! Every function here carries `#[pure_core]` and MUST have exactly one row in
//! `proof/register.toml`; `scripts/proof-register.py` enforces both directions.
//! The float/OS/collection logic stays in the callers at the encoding boundary,
//! where it is property-tested (see `crate::schedule`, `crate::history`,
//! `crate::components`, and `telos-agent::tools::path_jail`).

pub mod components;
pub mod history;
pub mod path;
pub mod schedule;
