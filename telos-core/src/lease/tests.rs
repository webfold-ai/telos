//! Tests for the pure lease seam and reaper accounting
//! (`docs/ARCHITECTURE.md` §16).
//!
//! `off_seam_creation_is_refused` is the falsifiable control's acceptance: with
//! the off-seam path guard removed from [`super::Ledger::admit`], a path outside
//! the lane's declared root is granted and the test reddens.

use super::*;

fn budget() -> LaneBudget {
    LaneBudget {
        owner: "L1".into(),
        root: "a server path (removed)".into(),
        disk_ceiling: 1000,
    }
}

fn request(path: &str, bytes: u64) -> LeaseRequest {
    LeaseRequest {
        owner: "L1".into(),
        kind: LeaseKind::Scratch,
        path: path.into(),
        created: 100,
        ttl_secs: 60,
        reclaim: Reclaim::RemoveTree,
        bytes,
    }
}

/// The control target: the off-seam refusal is removed, this reddens.
#[test]
fn off_seam_creation_is_refused() {
    let mut ledger = Ledger::new();
    ledger.declare(budget());

    // A path outside the lane's declared root is an artefact created off the
    // seam: refused by name.
    assert_eq!(
        ledger.admit(request("a server path (removed)", 10)),
        Err(Refusal::ResourceUnbounded {
            owner: "L1".into(),
            path: "a server path (removed)".into(),
        })
    );

    // A `..` segment cannot be resolved by the pure predicate, so it is refused
    // rather than assumed contained.
    assert!(matches!(
        ledger.admit(request("a server path (removed)", 10)),
        Err(Refusal::ResourceUnbounded { .. })
    ));

    // A lane that declared no budget leases nothing.
    let mut unbounded = Ledger::new();
    assert!(matches!(
        unbounded.admit(request("a server path (removed)", 10)),
        Err(Refusal::ResourceUnbounded { .. })
    ));

    // The declared lane leases within its root.
    assert!(ledger.admit(request("a server path (removed)", 10)).is_ok());
}

#[test]
fn a_lease_is_identified_and_receipted() {
    let mut ledger = Ledger::new();
    ledger.declare(budget());
    let first = ledger.admit(request("a server path (removed)", 400)).unwrap();
    let second = ledger.admit(request("a server path (removed)", 400));
    // Same (owner, kind, path) → same id, and the second is a live conflict.
    assert_eq!(
        first.id,
        lease_id("L1", LeaseKind::Scratch, "a server path (removed)")
    );
    assert!(!first.receipt.is_empty());
    assert!(matches!(second, Err(Refusal::LeaseConflict { .. })));
}

#[test]
fn crossing_the_ceiling_suspends() {
    let mut ledger = Ledger::new();
    ledger.declare(budget());
    ledger.admit(request("a server path (removed)", 800)).unwrap();
    assert_eq!(
        ledger.admit(request("a server path (removed)", 300)),
        Err(Refusal::DiskBudgetExpired {
            owner: "L1".into(),
            ceiling: 1000,
            allocated: 800,
            requested: 300,
        })
    );
    // Reclaiming the first frees its bytes and admits the second.
    let held = ledger.leases[0].id.clone();
    ledger.reclaim(&held, 800).unwrap();
    assert!(ledger.admit(request("a server path (removed)", 300)).is_ok());
}

#[test]
fn reaper_accounts_bytes_and_a_leak_is_refused() {
    let mut ledger = Ledger::new();
    ledger.declare(budget());
    let a = ledger.admit(request("a server path (removed)", 400)).unwrap();
    let b = ledger.admit(request("a server path (removed)", 200)).unwrap();

    // Before the TTL nothing is due: the audit passes.
    assert!(ledger.audit(100).is_ok());

    // Reclaim `a`; its 380 freed bytes are recorded and its receipt returned.
    let receipt = ledger.reclaim(&a.id, 380).unwrap();
    assert_eq!(receipt.bytes, 380);
    assert!(matches!(
        ledger.reclaim(&a.id, 380),
        Err(Refusal::AlreadyReclaimed { .. })
    ));

    // At now = 200, `b` is past its TTL and unreclaimed: a leak, named.
    let totals = ledger.totals(200);
    assert_eq!(totals.allocated_bytes, 600);
    assert_eq!(totals.reclaimed_bytes, 380);
    assert_eq!(totals.leaked_bytes, 200);
    assert_eq!(
        ledger.audit(200),
        Err(Refusal::Leaked {
            bytes: 200,
            leases: vec![b.id.clone()],
        })
    );

    // Reclaiming the leak clears the refusal.
    ledger.reclaim(&b.id, 200).unwrap();
    assert_eq!(ledger.audit(200), Ok(totals_with(600, 580, 0)));
}

#[test]
fn unleased_paths_are_the_off_seam_census() {
    let mut ledger = Ledger::new();
    ledger.declare(budget());
    ledger.admit(request("a server path (removed)", 10)).unwrap();
    let observed = vec![
        "a server path (removed)".to_string(),
        "a server path (removed)".to_string(),
    ];
    assert_eq!(ledger.unleased(&observed), vec![&observed[1]]);
}

fn totals_with(allocated: u64, reclaimed: u64, leaked: u64) -> Totals {
    Totals {
        allocated_bytes: allocated,
        reclaimed_bytes: reclaimed,
        leaked_bytes: leaked,
    }
}
