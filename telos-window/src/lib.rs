//! The one derivation of a compaction threshold.
//!
//! Two callers need a threshold and each brings its own *policy*: the loop (`telos-agent`) reads a ratio and headroom
//! declared per model, and the coding-agent hook (`telos-hook`) applies a host policy of its own. The *formula* is the
//! same for both and lives here, once, with no dependencies so a git hook can use it without pulling the loop in.

/// Prompt tokens at which compaction runs:
/// `floor(min(window × ratio, window − reserved_output − headroom))`.
///
/// The ratio term is the declared fraction of the window (in per-mille, 500 = half); the subtraction term is what is
/// left once the answer's room and the headroom are held back; the lesser binds. Saturating, and exact in integers:
/// no float, no dependence on any session.
#[must_use]
pub fn compaction_threshold(
    context_tokens: u64,
    ratio_permille: u32,
    reserved_output_tokens: u64,
    headroom_tokens: u64,
) -> u64 {
    let ceiling = context_tokens
        .saturating_sub(reserved_output_tokens)
        .saturating_sub(headroom_tokens);
    let by_ratio = u64::try_from(u128::from(context_tokens) * u128::from(ratio_permille) / 1_000)
        .unwrap_or(u64::MAX);
    by_ratio.min(ceiling)
}

/// One compaction policy: the figures a caller brings to [`compaction_threshold`].
///
/// The two callers supply different figures and the same shape: the coding-agent hook a host policy, and the loop a
/// ratio and headroom declared per model plus the output ceiling the request itself declares. Keeping the shape here
/// means neither caller can reach the formula with a figure the other cannot express, and a policy is an input to
/// the one derivation, never a second derivation of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// The fraction of the window compaction runs at, in per-mille (500 = half).
    pub ratio_permille: u32,
    /// The output ceiling held back inside the window.
    pub reserved_output_tokens: u64,
    /// Slack left uncompacted on top of the output reservation.
    pub headroom_tokens: u64,
}

impl Policy {
    /// The policy carrying these figures.
    #[must_use]
    pub const fn new(ratio_permille: u32, reserved_output_tokens: u64, headroom_tokens: u64) -> Self {
        Self { ratio_permille, reserved_output_tokens, headroom_tokens }
    }

    /// The prompt tokens at which compaction runs in a window of `context_tokens`.
    #[must_use]
    pub fn threshold(self, context_tokens: u64) -> u64 {
        compaction_threshold(
            context_tokens,
            self.ratio_permille,
            self.reserved_output_tokens,
            self.headroom_tokens,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{compaction_threshold as t, Policy};

    #[test]
    fn a_policy_is_the_figures_the_formula_takes() {
        let policy = Policy::new(500, 8_192, 16_384);
        for window in [32_000u64, 256_000, 1_000_000] {
            assert_eq!(policy.threshold(window), t(window, 500, 8_192, 16_384), "window {window}");
        }
    }

    #[test]
    fn the_ratio_binds_on_a_wide_window_and_the_ceiling_on_a_narrow_one() {
        // 1M at 50%, 16,384 headroom, 8,192 reserved: the ratio (500,000) binds
        assert_eq!(t(1_000_000, 500, 8_192, 16_384), 500_000);
        // 32k at 90%: the ratio gives 28,800 but the ceiling is 32,000 - 8,192 - 1,024 = 22,784
        assert_eq!(t(32_000, 900, 8_192, 1_024), 22_784);
    }

    #[test]
    fn it_saturates_instead_of_wrapping() {
        assert_eq!(t(1_000, 500, 5_000, 5_000), 0, "a reservation larger than the window leaves nothing");
        assert_eq!(t(0, 700, 0, 0), 0);
        assert_eq!(t(u64::MAX, 1_000, 0, 0), u64::MAX, "no overflow at the top of the range");
    }

    #[test]
    fn the_ratio_is_exact_integer_arithmetic() {
        assert_eq!(t(999, 500, 0, 0), 499, "floor, not round");
        assert_eq!(t(1_000_000, 700, 0, 0), 700_000);
    }
}
