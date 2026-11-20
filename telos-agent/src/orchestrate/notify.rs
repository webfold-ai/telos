//! Notification classification and digest coalescing (W26 T4).
//!
//! `classify_notification` is a total map from a child event and its context to
//! [`crate::types::NotificationClass`]
//! (`docs/study/design-synthesis-2026-09-25.md` §3). It is integer/enum-encoded
//! and total: an unknown event maps to `Silent`, never a panic. The classifier
//! and its two local input types live in [`notify_core`] and are re-exported
//! below; the coalescer stays here because it owns mutable window state. The
//! Aeneas refinement is **owed** (W15b); the `#[pure_core]` marker and the
//! register row are filed, and `scripts/w26-controls.py` is the falsifier until
//! then.

use crate::types::NotificationClass;

/// The digest window: at most one digest per 60 s, or one per step boundary
/// (`docs/study/design-synthesis-2026-09-25.md` §3).
pub const DIGEST_WINDOW_US: i64 = 60_000_000;

pub use super::notify_core::{classify_notification, ChildEventKind, NotifyCtx};

impl ChildEventKind {
    /// The wire spelling a `TurnInput::ChildEvent` payload carries. Anything
    /// unrecognised is `Unknown` (never a panic).
    pub fn from_wire(s: &str) -> Self {
        match s {
            "progress" => Self::Progress,
            "done" => Self::Done,
            "fail" => Self::Fail,
            "permission" => Self::Permission,
            "budget_decision" => Self::BudgetDecision,
            "budget_breach" => Self::BudgetBreach,
            "user_breach" => Self::UserBreach,
            _ => Self::Unknown,
        }
    }
}

/// One coalesced digest: the child events folded into a single line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest {
    pub class: NotificationClass,
    pub count: u32,
    pub first_us: i64,
    pub last_us: i64,
}

/// Coalesces digest-class notifications: at most one emission per window or per
/// explicit step boundary. `record` returns an emission only when the window
/// elapsed; `flush` emits at a step boundary. 100 child events inside one window
/// collapse into a single digest of `count = 100`.
#[derive(Clone, Debug)]
pub struct DigestCoalescer {
    window_us: i64,
    pending: u32,
    first_us: i64,
    last_us: i64,
    window_start: Option<i64>,
}

impl Default for DigestCoalescer {
    fn default() -> Self {
        Self::new()
    }
}

impl DigestCoalescer {
    pub fn new() -> Self {
        Self::with_window(DIGEST_WINDOW_US)
    }

    pub fn with_window(window_us: i64) -> Self {
        Self {
            window_us,
            pending: 0,
            first_us: 0,
            last_us: 0,
            window_start: None,
        }
    }

    pub fn pending(&self) -> u32 {
        self.pending
    }

    /// Record one event. Non-digest classes are never coalesced here (they are
    /// steers/interrupts and travel immediately). Returns a digest exactly when
    /// the window elapsed.
    pub fn record(&mut self, class: NotificationClass, now_us: i64) -> Option<Digest> {
        if class != NotificationClass::Digest {
            return None;
        }
        match self.window_start {
            None => {
                self.window_start = Some(now_us);
                self.first_us = now_us;
                self.last_us = now_us;
                self.pending = 1;
                None
            }
            Some(start) => {
                if now_us.saturating_sub(start) >= self.window_us {
                    let done = self.take();
                    self.window_start = Some(now_us);
                    self.first_us = now_us;
                    self.last_us = now_us;
                    self.pending = 1;
                    Some(done)
                } else {
                    self.pending += 1;
                    self.last_us = now_us;
                    None
                }
            }
        }
    }

    /// Emit the pending digest at a step boundary. `None` when nothing is
    /// pending.
    pub fn flush(&mut self, _now_us: i64) -> Option<Digest> {
        if self.pending == 0 {
            return None;
        }
        Some(self.take())
    }

    /// Fold one digest-class event and emit at a step boundary. Exactly one
    /// digest is returned (the whole pending batch plus this event), so a step
    /// boundary can never emit twice.
    pub fn record_at_boundary(&mut self, class: NotificationClass, now_us: i64) -> Option<Digest> {
        if class != NotificationClass::Digest {
            return None;
        }
        if self.pending == 0 {
            self.first_us = now_us;
            self.window_start = Some(now_us);
        }
        self.pending += 1;
        self.last_us = now_us;
        Some(self.take())
    }

    fn take(&mut self) -> Digest {
        let d = Digest {
            class: NotificationClass::Digest,
            count: self.pending,
            first_us: self.first_us,
            last_us: self.last_us,
        };
        self.pending = 0;
        self.window_start = None;
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_classification_table_is_total() {
        let ctx = NotifyCtx::default();
        let cases = [
            (ChildEventKind::Progress, NotificationClass::Silent),
            (ChildEventKind::Done, NotificationClass::Digest),
            (ChildEventKind::Fail, NotificationClass::Digest),
            (ChildEventKind::Permission, NotificationClass::Steer),
            (ChildEventKind::BudgetDecision, NotificationClass::Steer),
            (ChildEventKind::BudgetBreach, NotificationClass::Interrupt),
            (ChildEventKind::UserBreach, NotificationClass::Interrupt),
            (ChildEventKind::Unknown, NotificationClass::Silent),
        ];
        for (kind, want) in cases {
            assert_eq!(classify_notification(kind, ctx), want, "{kind:?}");
        }
    }

    #[test]
    fn one_hundred_events_in_a_second_coalesce_to_one_digest() {
        let mut c = DigestCoalescer::new();
        let mut emitted = 0;
        for i in 0..100i64 {
            // all inside 1 s, well under the 60 s window
            if c.record(NotificationClass::Digest, i * 10_000).is_some() {
                emitted += 1;
            }
        }
        assert_eq!(emitted, 0, "no emission inside the window");
        assert_eq!(c.pending(), 100);
        let d = c.flush(1_000_000).expect("one digest at the step boundary");
        assert_eq!(d.count, 100);
        assert_eq!(d.class, NotificationClass::Digest);
        assert!(c.flush(1_100_000).is_none(), "nothing pending after flush");
    }

    #[test]
    fn the_window_emits_at_most_one_per_window() {
        let mut c = DigestCoalescer::with_window(1_000);
        assert!(c.record(NotificationClass::Digest, 0).is_none());
        assert!(c.record(NotificationClass::Digest, 500).is_none());
        let first = c
            .record(NotificationClass::Digest, 1_000)
            .expect("window elapsed");
        assert_eq!(first.count, 2);
        assert!(c.record(NotificationClass::Digest, 1_001).is_none());
    }
}
