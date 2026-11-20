//! W09 T2 — the durable inbox view.
//!
//! The inbox is the session log: a `claim` row is written ahead of the ack
//! (`TurnStarted`), so a crash between the two leaves recoverable pending work
//! and a redelivery is idempotent by claim id. This module is the read/claim
//! driver the daemon uses; it adds no second queue and no in-memory authority.

use telos_agent::eventlog::{acked_claims, pending_claims, ClaimOutcome};
use telos_agent::types::{Event, InboxClaimed, TurnInput};
use telos_agent::SessionHost;

/// Inputs claimed but not yet acked — the work a restart MUST recover, in claim
/// order.
pub fn pending(events: &[Event]) -> Vec<InboxClaimed> {
    pending_claims(events)
}

/// Inputs already acked (exactly-once candidates).
pub fn acked(events: &[Event]) -> Vec<InboxClaimed> {
    acked_claims(events)
}

/// The oldest unacked input, if any.
pub fn next_pending(events: &[Event]) -> Option<InboxClaimed> {
    pending_claims(events).into_iter().next()
}

/// Write-ahead claim one delivery. `true` when this call wrote the claim;
/// `false` when it was already claimed or already acked (idempotent redelivery,
/// never a double-apply).
pub fn enqueue(host: &mut SessionHost, ordinal: u64, input: &TurnInput) -> anyhow::Result<bool> {
    match host
        .claim(ordinal, input)
        .map_err(|e| anyhow::anyhow!("{e}"))?
    {
        ClaimOutcome::Claimed(_) => Ok(true),
        ClaimOutcome::AlreadyClaimed { .. } | ClaimOutcome::AlreadyAcked { .. } => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_agent::types::{EventKind, TurnInput};

    #[test]
    fn claim_then_ack_leaves_nothing_pending() {
        let claim = InboxClaimed {
            claim_id: "c1".into(),
            input: TurnInput::Scheduled {
                job: "heartbeat".into(),
            },
        };
        let events = vec![
            Event::new(0, EventKind::InboxClaimed(claim.clone())),
            Event::new(
                1,
                EventKind::TurnStarted(telos_agent::types::TurnStarted {
                    turn: 0,
                    input: claim.input.clone(),
                }),
            ),
        ];
        assert!(pending(&events).is_empty());
        assert_eq!(acked(&events).len(), 1);
        assert!(next_pending(&events).is_none());
    }

    #[test]
    fn an_unacked_claim_is_recovered_in_order() {
        let events = vec![Event::new(
            0,
            EventKind::InboxClaimed(InboxClaimed {
                claim_id: "c1".into(),
                input: TurnInput::User { text: "go".into() },
            }),
        )];
        let recovered = next_pending(&events).expect("pending");
        assert_eq!(recovered.input, TurnInput::User { text: "go".into() });
    }
}
