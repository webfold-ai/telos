//! The W26 notification classifier, split off the coalescing product surface.
//!
//! `notify.rs` keeps `DigestCoalescer` — it owns mutable window state — and
//! re-exports the classifier and its two local input types from here. What lives
//! in this file is what a `#[path]`-include has to see: a total enum-to-enum map
//! with no string, no allocation, no panic path. The only import is the
//! serialised product enum `crate::types::NotificationClass`.

use telos_pure_core::pure_core;

use crate::types::NotificationClass;

/// The child event classes the classifier accepts. `Unknown` is a first-class
/// input (never a panic), and MUST map to `Silent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildEventKind {
    Progress,
    Done,
    Fail,
    Permission,
    BudgetDecision,
    BudgetBreach,
    UserBreach,
    Unknown,
}

/// The context the classifier is total over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotifyCtx {
    /// A budget breach already observed for the parent stream.
    pub budget_breached: bool,
}

/// Classify one child event. Total: every input maps to exactly one class, and
/// no branch panics or unwraps.
#[pure_core]
pub fn classify_notification(kind: ChildEventKind, ctx: NotifyCtx) -> NotificationClass {
    match kind {
        ChildEventKind::Progress | ChildEventKind::Unknown => NotificationClass::Silent,
        ChildEventKind::Permission | ChildEventKind::BudgetDecision => NotificationClass::Steer,
        ChildEventKind::BudgetBreach | ChildEventKind::UserBreach => NotificationClass::Interrupt,
        ChildEventKind::Done | ChildEventKind::Fail => {
            if ctx.budget_breached {
                NotificationClass::Interrupt
            } else {
                NotificationClass::Digest
            }
        }
    }
}
