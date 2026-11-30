//! Integer evaluation decisions extracted from this executing source.
//! Serialization, float conversion and OS behavior are encoding boundaries.
use telos_pure_core::pure_core;

/// Codes: terminal completed=0, ceiling=1, agent_error=2, infra=3;
/// finish complete=0, cap=1, cancelled=2, error=3;
/// outcome complete=0, cancelled=1, error=2. Unknown codes fail closed.
#[pure_core]
pub fn terminal_code(
    verified: bool,
    torn: bool,
    finish_count: u64,
    session_closed: bool,
    finish: u8,
    outcome: u8,
) -> u8 {
    if !verified || torn || finish_count != 1 || !session_closed {
        return 3;
    }
    if finish == 0 && outcome == 0 {
        0
    } else if finish == 1 && outcome == 2 {
        1
    } else if finish == 2 && outcome == 1 {
        2
    } else {
        3
    }
}

/// Append one scheduled trial. Every trial advances the denominator, including
/// destroyed trials; destroyed trials add zero to the numerator. Score units
/// are millionths. Overflow and out-of-range reward refuse the transition.
///
/// The explicit `match … None => return None` shape is REQUIRED, not stylistic:
/// `?` desugars through `Try::branch`, which the pinned Aeneas backend emits as
/// the opaque axiom `core.option.Option.Insts.CoreOpsTry_traitTry.branch`
/// instead of executable code, and the freshness gate (`run.sh --check`)
/// refuses that hole. Keeping the matches is why the lint is allowed here.
#[pure_core]
#[allow(clippy::question_mark)]
pub fn score_step(
    count: u64,
    sum: u64,
    missing: u64,
    graded: bool,
    reward: u64,
) -> Option<(u64, u64, u64)> {
    if reward > 1_000_000 {
        return None;
    }
    let next_count = match count.checked_add(1) {
        Some(value) => value,
        None => return None,
    };
    let next_sum = match sum.checked_add(if graded { reward } else { 0 }) {
        Some(value) => value,
        None => return None,
    };
    let next_missing = match missing.checked_add(if graded { 0 } else { 1 }) {
        Some(value) => value,
        None => return None,
    };
    Some((next_count, next_sum, next_missing))
}

/// Full measurement evidence is required before a receipt can authorize
/// selection. This is a conjunction, never a substitute for evidence checks.
#[pure_core]
pub fn selection_ready(
    identity: bool,
    schedule: bool,
    exposure: bool,
    completion: bool,
    calibration: bool,
) -> bool {
    identity && schedule && exposure && completion && calibration
}

/// Fixed check-count denominator; floor the ratio to millionths. Products fit
/// u64 for every u32 input, so the division cannot overflow or divide by zero.
#[pure_core]
pub const fn fixed_score_micros(passed: u32, total: u32) -> Option<u32> {
    if total == 0 || passed > total {
        return None;
    }
    Some(((passed as u64 * 1_000_000_u64) / total as u64) as u32)
}
