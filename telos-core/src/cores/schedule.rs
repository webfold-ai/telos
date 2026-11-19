//! In-fragment integer core for the annealed edit budget (W15-T2).
//!
//! The cosine generator (`crate::schedule::raw_budget`) is float-based and lives
//! at the encoding boundary: it turns `(t, T, b_min, b_max)` into the integer
//! table `budget_table`. This module is the frozen decision core — the clamp of
//! an integer table entry into the configured band `[b_min, b_max]`. The fallible
//! index selection (`t` → last entry) is the boundary's `usize` arithmetic, not a
//! decision.

use telos_pure_core::pure_core;

/// Clamp `raw` into the band `[b_min, b_max]`.
///
/// Total: assumes the documented precondition `b_min <= b_max`; `raw` outside the
/// band saturates to the nearest endpoint. Integer only — no float.
#[pure_core]
pub fn clamp_budget(raw: i64, b_min: i64, b_max: i64) -> i64 {
    if raw < b_min {
        b_min
    } else if raw > b_max {
        b_max
    } else {
        raw
    }
}
