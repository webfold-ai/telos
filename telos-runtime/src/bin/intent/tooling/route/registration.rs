//! The frozen control-route registration: `REGISTRATION` and
//! `FROZEN_REGISTRATION_SHA256`.
//!
//! One binding per control in `crates/intent-cli/src/tooling/control_catalog.json`
//! name, every `edit_set` path digest, the accept argv digest, `cwd` and the
//! dependency-route digest. `resolve` in `tooling/controls_route.rs` compares
//! all five and names the one that moved; `registration_sha256` over this table
//! must equal the frozen digest below, so an edit here without a re-emit is
//! refused rather than absorbed.
//!
//! The rows themselves are in `route/registration_emit.rs`, included by path the
//! way `controls_route.rs` includes this file.

use super::RouteBinding;

#[path = "registration_emit.rs"]
mod registration_emit;
use registration_emit::registration_rows;

/// One frozen entry per catalogue control, in catalogue order. The order is part
/// of the digest: `registration_sha256` encodes the table positionally.
pub const REGISTRATION: &[RouteBinding<'static>] = &registration_rows!();

pub const FROZEN_REGISTRATION_SHA256: &str =
    "2f7df9124e1d413f02d66f3ad89b59fb7a45ace55b163e237bec23b8aed9cdb3";
