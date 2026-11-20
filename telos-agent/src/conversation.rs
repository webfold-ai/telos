//! Integer decision core for conversation suffix pruning.
//!
//! `safe_boundaries[i]` means that removing messages before index `i` keeps
//! every assistant tool-call batch on one side of the cut. The wire scanner
//! that establishes this bit is a named trust boundary; this core only chooses
//! a cut from the supplied boundaries.
use telos_pure_core::pure_core;

/// Choose the latest validated cut no later than the requested suffix start.
///
/// Domain: `protected_prefix <= total_messages`, `safe_boundaries.len() >
/// total_messages`, and the bit at `protected_prefix` is true. Outside this
/// domain it returns `None`; the adapter must treat that as no pruning. In the
/// domain, the result is a set bit in `[protected_prefix,
/// max(protected_prefix, total_messages - desired_keep)]`.
#[pure_core]
pub const fn choose_suffix_cut(
    total_messages: usize,
    protected_prefix: usize,
    desired_keep: usize,
    safe_boundaries: &[bool],
) -> Option<usize> {
    if protected_prefix > total_messages
        || safe_boundaries.len() <= total_messages
        || !safe_boundaries[protected_prefix]
    {
        return None;
    }

    let requested = total_messages.saturating_sub(desired_keep);
    let target = if requested < protected_prefix {
        protected_prefix
    } else {
        requested
    };
    let mut selected = protected_prefix;
    let mut index = protected_prefix + 1;
    while index <= target {
        if safe_boundaries[index] {
            selected = index;
        }
        index += 1;
    }
    Some(selected)
}
