//! In-fragment integer cores for the prune/stall summaries (W15-T5).
//!
//! Window arithmetic is already integer in `crate::history`; the comparison core
//! is `stall_at` (the stall predicate on quantized levels) and `in_window` (the
//! prune window inclusion test). Quantization of the float trajectory happens in
//! `crate::history::stall_flag` at the encoding boundary.

use telos_pure_core::pure_core;

/// `sigma_t` on fixed-point levels: `cur - prev <= delta`.
///
/// Levels are nanounits (see `crate::history::quantize_nano`); the subtraction is
/// checked in the fragment. The window bounds (`t`, `t - w`) stay in the caller.
#[pure_core]
pub fn stall_at(prev: i64, cur: i64, delta: i64) -> bool {
    cur - prev <= delta
}

/// Whether a record of age `age` (`t - t_i`) falls inside the prune window
/// `[0, n_prune]`.
#[pure_core]
pub fn in_window(age: i64, n_prune: i64) -> bool {
    age <= n_prune
}
