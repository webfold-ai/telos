//! In-fragment integer core for `novelty` (W15-T3).
//!
//! The caller (`crate::components::novelty`) maps component names to integer ids
//! (their index in `K`) and builds the parallel slices; this core counts distinct
//! structural components whose incumbent count is zero. Dedup is structural
//! (first-occurrence), so the result is bounded by the number of edits and by the
//! number of distinct structural ids.

use telos_pure_core::pure_core;

/// `nu`: number of distinct structural components (id `i`, `structural[i]` true)
/// whose incumbent count is zero.
///
/// `ids[i]` is the component id of edit `i` (any negative value for "none");
/// `counts[i]` its incumbent count; `structural[i]` whether it is in `K_str`.
/// If the slices disagree in length, the shortest wins (total function).
#[pure_core]
pub fn novelty_count(ids: &[i64], counts: &[i64], structural: &[bool]) -> i64 {
    let n = if ids.len() < counts.len() {
        ids.len()
    } else {
        counts.len()
    };
    let n = if n < structural.len() {
        n
    } else {
        structural.len()
    };
    let mut total: i64 = 0;
    let mut i: usize = 0;
    while i < n {
        if structural[i] && counts[i] == 0 {
            // Count only the first occurrence of this id, so a component named
            // twice in one candidate contributes exactly once.
            let mut first: bool = true;
            let mut j: usize = 0;
            while j < i {
                if ids[j] == ids[i] {
                    first = false;
                }
                j += 1;
            }
            if first {
                total += 1;
            }
        }
        i += 1;
    }
    total
}
