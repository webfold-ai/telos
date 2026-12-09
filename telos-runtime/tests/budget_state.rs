//! `INTENT-…-BUDGET` — the shared budget account: the reserve/allocate/settle
//! lifecycle, the accounting identity, and the controls that make each refusal
//! attributable.
//!
//! Gate: `cargo test -p telos-runtime --test budget_state`. The module is
//! `#[path]`-included rather than reached through `telos_runtime::budget`, so
//! this target compiles the file itself and the gate runs without the crate
//! re-export; the lead adds `pub mod budget;` at integration and the identical
//! source then compiles inside the crate.
//!
//! Every test name carries the `budget_state` token because libtest filters on
//! test names, not module paths (`telos-runtime/tests/fleet_state.rs:7`).
//!
//! The refusals here are the negatives this module owns: an over-draw, a
//! second settlement, an unpriced reservation, a changed price list, a
//! compaction that would erase a live commitment, a discovery record asked to
//! spend, and a relative path. The decisive control is the first test: two
//! supervisors with independent handles and a real `flock` competing for the
//! last affordable allowance, where exactly one reservation may exist.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

#[path = "../src/budget.rs"]
mod budget;

use budget::{
    allocate, authority_record, compact, instance_record, release, reserve, settle, Account,
    Disposition, MicroUsd, RateCard, ReleaseOutcome, ReleaseReason, Reservation, Role,
    SettleOutcome, Usage,
};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "intent-budget-state-{label}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("create temp dir");
    Dir(path)
}

fn account_path(dir: &Dir) -> PathBuf {
    dir.0.join("budget.toml")
}

/// The account every test starts from: 10 USD monthly limit, 1 USD protected
/// reserve, nothing settled, no rows — so spendable is 9 USD.
fn open(dir: &Dir, price: Option<RateCard>) -> Account {
    let path = account_path(dir);
    let mut account = authority_record(&path, "acct-main");
    account.header.monthly_limit = MicroUsd::new(10_000_000);
    account.header.protected_reserve = MicroUsd::new(1_000_000);
    account.header.price = price;
    account.save().expect("write the account");
    Account::load(&path).expect("reopen the account")
}

/// A card priced per request and per thousand tokens, in µUSD.
fn card(per_request: u64, in_ktok: u64, out_ktok: u64) -> Option<RateCard> {
    Some(RateCard {
        per_request: MicroUsd::new(per_request),
        per_ktok_in: MicroUsd::new(in_ktok),
        per_ktok_out: MicroUsd::new(out_ktok),
    })
}

fn used(requests: u64, input_ktok: u64, output_ktok: u64) -> Usage {
    Usage::Known {
        requests,
        input_ktok,
        output_ktok,
    }
}

/// The identity as a comparable tuple, for a receipt or a failure message.
fn identity(account: &Account) -> (u64, u64, u64, u64, u64) {
    let ledger = account.ledger().expect("the identity closes");
    assert!(ledger.balanced(), "identity must close at every state");
    (
        ledger.limit.get(),
        ledger.settled.get(),
        ledger.reserved.get(),
        ledger.protected.get(),
        ledger.spendable.get(),
    )
}

// ---------------------------------------------------------------------------
// The decisive control: two supervisors, one allowance.
// ---------------------------------------------------------------------------

/// Two supervisors with independent handles, a real `flock` and a barrier so
/// both reach the reserve together, competing for the last affordable allowance.
/// Exactly one reservation may exist afterwards; the other gets
/// [`budget::Refusal::InsufficientSpendable`] naming the spendable figure it
/// found under the lock.
///
/// Four rounds, each on its own file: the winner is not determined, the outcome
/// distribution is. The last round reopens the file from disk, which is the
/// crash leg — the surviving reservation is durable and the loser left no trace
/// on the file at all.
#[test]
fn budget_state_two_supervisors_race_for_the_last_allowance() {
    for round in 0..4u64 {
        let dir = dir(&format!("race{round}"));
        let path = account_path(&dir);
        let setup = open(&dir, card(1_000, 2_000, 10_000));
        let affordable = setup.ledger().expect("identity").spendable;
        assert_eq!(affordable.get(), 9_000_000, "9 USD is spendable");

        // Two supervisors, each holding its own in-memory copy loaded BEFORE the
        // race: neither sees the other's reservation, so both would reserve if
        // the check were made on the caller's stale copy.
        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for supervisor in 0..2u32 {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                let mut account = Account::load(&path).expect("each supervisor opens the account");
                barrier.wait();
                (
                    supervisor,
                    budget::reserve(
                        &mut account,
                        &format!("t-{supervisor}"),
                        affordable,
                        card(1_000, 2_000, 10_000),
                    ),
                )
            }));
        }
        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("supervisor thread"))
            .collect();

        let winners: Vec<&(u32, Result<Reservation, budget::Refusal>)> = results
            .iter()
            .filter(|(_, outcome)| outcome.is_ok())
            .collect();
        let losers: Vec<&(u32, Result<Reservation, budget::Refusal>)> = results
            .iter()
            .filter(|(_, outcome)| outcome.is_err())
            .collect();
        assert_eq!(
            winners.len(),
            1,
            "exactly one supervisor may reserve the last allowance, round {round}: {results:?}"
        );
        assert_eq!(
            losers.len(),
            1,
            "exactly one supervisor is refused, round {round}"
        );

        // The refusal is attributed: it names the task, the request and the
        // spendable figure the loser observed UNDER the lock, which is 0 because
        // the winner's reservation was already durable.
        match &losers[0].1 {
            Err(budget::Refusal::InsufficientSpendable {
                requested,
                spendable,
                ..
            }) => {
                assert_eq!(*requested, affordable);
                assert_eq!(*spendable, MicroUsd::ZERO, "the winner took it all");
            }
            other => panic!("the loser must name an insufficient spendable figure: {other:?}"),
        }

        // The crash leg: drop every handle and reopen. The file is the record,
        // and it holds exactly the winner's reservation with its whole
        // allowance still held.
        let reopened = Account::load(&path).expect("reopen after the race");
        let problems = reopened.validate();
        assert!(
            problems.is_empty(),
            "the reopened account is sound: {problems:?}"
        );
        assert_eq!(reopened.rows.len(), 1, "one reservation, not two");
        assert_eq!(
            reopened.rows[0].held, affordable,
            "the allowance is still held"
        );
        assert_eq!(reopened.rows[0].allocated, MicroUsd::ZERO);
        assert_eq!(reopened.rows[0].disposition, Disposition::Open);
        assert_eq!(
            identity(&reopened),
            (10_000_000, 0, 9_000_000, 1_000_000, 0),
            "limit / settled / reserved / protected / spendable"
        );
    }
}

// ---------------------------------------------------------------------------
// Crash recovery.
// ---------------------------------------------------------------------------

/// A reservation survives the process that made it: a fresh read of the durable
/// file after every handle is dropped shows the allowance held, the generation
/// intact, and nothing spendable.
#[test]
fn budget_state_reservation_survives_reopen() {
    let dir = dir("crash");
    let path = account_path(&dir);
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let row = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(2_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    assert_eq!(row.id, "r-00000001", "the first generation is r-00000001");

    // No handle survives: drop everything and read the bytes back.
    drop(account);
    let reopened = Account::load(&path).expect("reopen after the crash");
    assert_eq!(reopened.rows.len(), 1);
    assert_eq!(reopened.rows[0].task, "t-leaf");
    assert_eq!(reopened.rows[0].allowance, MicroUsd::new(2_000_000));
    assert_eq!(reopened.rows[0].held, MicroUsd::new(2_000_000));
    assert_eq!(
        identity(&reopened),
        (10_000_000, 0, 2_000_000, 1_000_000, 7_000_000)
    );

    // A second supervisor opening the same file sees the same commitment, which
    // is what makes one accounting authority per account: it does not compute
    // its own figure from its own copy.
    let mut second = Account::load(&path).expect("a second supervisor opens");
    assert_eq!(
        second.ledger().expect("identity").spendable.get(),
        7_000_000
    );
    let refused = reserve(
        &mut second,
        "t-other",
        MicroUsd::new(7_000_001),
        card(1_000, 2_000, 10_000),
    );
    assert_eq!(
        refused.expect_err("one µUSD over the shared spendable"),
        budget::Refusal::InsufficientSpendable {
            task: "t-other".to_string(),
            requested: MicroUsd::new(7_000_001),
            spendable: MicroUsd::new(7_000_000),
        }
    );
}

/// A retry does not overwrite the attempt before it: each reserve is a new
/// generation and both rows are durable, so a crash mid-retry leaves the first
/// commitment visible.
#[test]
fn budget_state_retry_does_not_overwrite_the_previous_reservation() {
    let dir = dir("retry");
    let path = account_path(&dir);
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let first = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("first");
    let second = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("second");
    assert_eq!(first.id, "r-00000001");
    assert_eq!(second.id, "r-00000002", "a retry is a new generation");
    assert_ne!(first.id, second.id);

    let reopened = Account::load(&path).expect("reopen");
    assert_eq!(reopened.rows.len(), 2, "both attempts are durable");
    assert_eq!(
        identity(&reopened),
        (10_000_000, 0, 2_000_000, 1_000_000, 7_000_000)
    );
}

// ---------------------------------------------------------------------------
// Settle, release, reconcile.
// ---------------------------------------------------------------------------

/// The whole lifecycle with the identity at each state, and a second settlement
/// of the same row refused: a charge is recorded once.
#[test]
fn budget_state_duplicate_settlement_is_refused() {
    let dir = dir("settle");
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let row = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(4_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    assert_eq!(
        identity(&account),
        (10_000_000, 0, 4_000_000, 1_000_000, 5_000_000)
    );

    // Allocate before the request: 1 request + 10 ktok out at 10_000 µUSD = 101_000.
    let drawn = allocate(
        &mut account,
        &row.id,
        used(1, 0, 10),
        card(1_000, 2_000, 10_000),
    )
    .expect("allocate");
    assert_eq!(drawn.get(), 101_000, "1_000 + 10 * 10_000");
    assert_eq!(
        identity(&account),
        (10_000_000, 0, 4_000_000, 1_000_000, 5_000_000)
    );
    assert_eq!(
        account.row(&row.id).expect("row").held.get(),
        4_000_000 - 101_000
    );

    // The provider reports less than was drawn: the actual charge settles and
    // the unused allowance returns.
    let outcome = settle(&mut account, &row.id, used(1, 0, 5)).expect("settle");
    assert_eq!(
        outcome,
        SettleOutcome::Settled {
            charge: MicroUsd::new(51_000),
            released: MicroUsd::new(3_899_000),
        },
        "1_000 + 5 * 10_000 charged; drawn remainder and unused allowance returned"
    );
    // limit 10 USD = settled 51_000 + protected 1 USD; nothing outstanding.
    assert_eq!(
        identity(&account),
        (10_000_000, 51_000, 0, 1_000_000, 8_949_000)
    );
    assert_eq!(
        account.row(&row.id).expect("row").disposition,
        Disposition::Settled
    );

    // The duplicate: refused, and refused because the row is terminal, not
    // because the charge happens to match.
    assert_eq!(
        settle(&mut account, &row.id, used(1, 0, 5)).expect_err("a charge is recorded once"),
        budget::Refusal::NotOpen {
            id: row.id.clone(),
            disposition: "settled",
        }
    );
    assert_eq!(
        identity(&account),
        (10_000_000, 51_000, 0, 1_000_000, 8_949_000),
        "the refused settlement moved nothing"
    );
}

/// A charge above what was drawn before the requests is refused rather than
/// over-drawn: a top-up needs its own reservation.
#[test]
fn budget_state_settlement_above_the_allocation_is_refused() {
    let dir = dir("overdraw");
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let row = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(500_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    allocate(
        &mut account,
        &row.id,
        used(1, 0, 10),
        card(1_000, 2_000, 10_000),
    )
    .expect("allocate 101_000");
    assert_eq!(
        settle(&mut account, &row.id, used(1, 0, 100))
            .expect_err("1_001_000 above the 101_000 drawn"),
        budget::Refusal::ChargeExceedsAllocated {
            id: row.id.clone(),
            charge: MicroUsd::new(1_001_000),
            allocated: MicroUsd::new(101_000),
        }
    );
    assert_eq!(
        identity(&account),
        (10_000_000, 0, 500_000, 1_000_000, 8_500_000),
        "the commitment is untouched by the refusal"
    );
}

/// Missing usage is not zero usage. `settle(Unknown)` moves nothing and marks
/// the row `unresolved`; the figure arrives later through a second `settle`,
/// which is the reconciliation.
#[test]
fn budget_state_missing_usage_leaves_the_commitment_outstanding() {
    let dir = dir("unknown-usage");
    let path = account_path(&dir);
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let row = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(3_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    allocate(
        &mut account,
        &row.id,
        used(2, 1, 4),
        card(1_000, 2_000, 10_000),
    )
    .expect("allocate");

    let outcome = settle(&mut account, &row.id, Usage::Unknown).expect("unknown usage is accepted");
    assert_eq!(
        outcome,
        SettleOutcome::Unresolved {
            holds: MicroUsd::new(3_000_000)
        },
        "the whole commitment stands: 3_000_000 allocated + drawn, nothing returned"
    );
    assert_eq!(
        identity(&account),
        (10_000_000, 0, 3_000_000, 1_000_000, 6_000_000)
    );
    assert_eq!(
        account.row(&row.id).expect("row").disposition,
        Disposition::Unresolved
    );

    // It survives the crash, still unresolved and still holding.
    drop(account);
    let mut reopened = Account::load(&path).expect("reopen");
    assert_eq!(
        reopened.row(&row.id).expect("row").disposition,
        Disposition::Unresolved
    );
    assert_eq!(
        identity(&reopened),
        (10_000_000, 0, 3_000_000, 1_000_000, 6_000_000)
    );

    // Reconciliation: the figure arrives, and the charge is the drawn amount.
    let reconciled = reopened.ledger().expect("identity");
    assert_eq!(
        reconciled.reserved.get(),
        3_000_000,
        "still reserved until reconciled"
    );
    let outcome = settle(&mut reopened, &row.id, used(2, 1, 4)).expect("reconcile");
    let SettleOutcome::Settled { charge, released } = outcome else {
        panic!("a known figure settles: {outcome:?}");
    };
    assert_eq!(charge.get(), 44_000, "2*1_000 + 1*2_000 + 4*10_000");
    assert_eq!(released.get(), 3_000_000 - 44_000);
    assert_eq!(
        identity(&reopened),
        (10_000_000, 44_000, 0, 1_000_000, 8_956_000)
    );
}

/// Retry exhaustion with nothing drawn returns the allowance. Cancellation with
/// a drawn allowance outstanding returns nothing: cancellation does not
/// establish that a request was free.
#[test]
fn budget_state_retry_exhaustion_and_cancellation_release_per_the_contract() {
    let dir = dir("release");
    let path = account_path(&dir);
    let mut account = open(&dir, card(1_000, 2_000, 10_000));

    // Nothing drawn: the whole unallocated allowance comes back.
    let clean = reserve(
        &mut account,
        "t-clean",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    assert_eq!(
        release(&mut account, &clean.id, ReleaseReason::RetryExhausted).expect("release"),
        ReleaseOutcome::Released {
            returned: MicroUsd::new(1_000_000)
        }
    );
    assert_eq!(
        account.row(&clean.id).expect("row").disposition,
        Disposition::Released
    );
    assert_eq!(identity(&account), (10_000_000, 0, 0, 1_000_000, 9_000_000));

    // A drawn allowance outstanding: nothing returns, and the row needs a
    // reconciliation whatever the reason.
    let dirty = reserve(
        &mut account,
        "t-dirty",
        MicroUsd::new(2_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    allocate(
        &mut account,
        &dirty.id,
        used(1, 0, 10),
        card(1_000, 2_000, 10_000),
    )
    .expect("allocate");
    let before = account.ledger().expect("identity");
    assert_eq!(
        release(&mut account, &dirty.id, ReleaseReason::Cancelled).expect("release"),
        ReleaseOutcome::RetainedForReconciliation {
            held: MicroUsd::new(1_899_000),
            allocated: MicroUsd::new(101_000),
        },
        "a cancelled request that already drew is not free"
    );
    assert_eq!(
        account.row(&dirty.id).expect("row").disposition,
        Disposition::Unresolved
    );
    assert_eq!(
        account.ledger().expect("identity"),
        before,
        "cancellation returned nothing"
    );

    // The retained commitment survives a crash and is still there for whoever
    // reconciles it.
    drop(account);
    let reopened = Account::load(&path).expect("reopen");
    assert_eq!(
        identity(&reopened),
        (10_000_000, 0, 2_000_000, 1_000_000, 7_000_000)
    );
}

// ---------------------------------------------------------------------------
// Unknown is not zero; changed prices do not re-value.
// ---------------------------------------------------------------------------

/// A reservation reserved without a price card cannot be allocated, and is
/// never priced at zero. `Usage::Unknown` prices at nothing: there is no
/// `charge` for it to return, so the draw is refused rather than drawn as 0.
#[test]
fn budget_state_missing_price_or_usage_is_never_zero() {
    let dir = dir("unknown-price");
    let mut account = open(&dir, None);
    assert_eq!(
        account.header.price, None,
        "the account has no price list either"
    );
    let row = reserve(&mut account, "t-leaf", MicroUsd::new(1_000_000), None)
        .expect("reserve without a price");
    assert_eq!(row.price, None);
    assert_eq!(
        allocate(&mut account, &row.id, used(1, 0, 10), None)
            .expect_err("an unpriced reservation cannot be drawn against"),
        budget::Refusal::PriceUnknown { id: row.id.clone() }
    );
    // Not zero: the charge is refused, and the commitment is intact.
    assert_eq!(
        identity(&account),
        (10_000_000, 0, 1_000_000, 1_000_000, 8_000_000)
    );
    assert_eq!(
        settle(&mut account, &row.id, used(1, 0, 10))
            .expect_err("an unpriced settlement cannot be computed"),
        budget::Refusal::PriceUnknown { id: row.id.clone() }
    );
    // Unknown usage on an unpriced row is still accepted as unresolved: it moves
    // nothing, so it needs no price.
    assert_eq!(
        settle(&mut account, &row.id, Usage::Unknown).expect("unknown usage"),
        SettleOutcome::Unresolved {
            holds: MicroUsd::new(1_000_000)
        }
    );
    assert_eq!(
        identity(&account),
        (10_000_000, 0, 1_000_000, 1_000_000, 8_000_000)
    );

    // A priced row refuses an unknown usage with no charge figure at all: the
    // API has no way to ask for a zero.
    let priced = reserve(
        &mut account,
        "t-priced",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve with a price");
    assert_eq!(
        priced.price.unwrap().charge(Usage::Unknown),
        None,
        "an unknown usage has no charge, and is never 0"
    );
    assert_eq!(
        priced
            .price
            .unwrap()
            .charge(used(1, 0, 10))
            .expect("known charge")
            .get(),
        101_000
    );
}

/// A price list that changes after the reservation does not re-value it. The
/// draw is charged at the frozen card; a caller quoting the new card is refused
/// by name. The account's current list only prices NEW reservations.
#[test]
fn budget_state_changed_prices_do_not_revalue_a_reservation() {
    let dir = dir("prices");
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let row = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve at the old price");

    // The account's price list moves: 10_000 → 99_000 per thousand output
    // tokens, a tenfold change.
    account.header.price = card(1_000, 2_000, 99_000);
    account.save().expect("write the new list");

    // The draw is still priced at the frozen card.
    let drawn = allocate(&mut account, &row.id, used(1, 0, 10), None).expect("allocate");
    assert_eq!(drawn.get(), 101_000, "1_000 + 10 * the FROZEN 10_000");

    // And quoting the new card is refused rather than silently re-valued.
    let new_price = account.header.price;
    reserve(&mut account, "t-next", MicroUsd::new(1_000_000), new_price)
        .expect("a new reservation freezes the new list");
    let next = account
        .rows
        .iter()
        .find(|candidate| candidate.task == "t-next")
        .expect("the new reservation")
        .clone();
    assert_eq!(
        next.price.unwrap().per_ktok_out,
        MicroUsd::new(99_000),
        "a new reservation is worth the new list"
    );
    assert_eq!(
        allocate(
            &mut account,
            &next.id,
            used(1, 0, 10),
            card(1_000, 2_000, 10_000)
        )
        .expect_err("quoting the old card against a new reservation"),
        budget::Refusal::PriceChanged {
            id: next.id.clone(),
            frozen: card(1_000, 2_000, 99_000),
            quoted: card(1_000, 2_000, 10_000),
        }
    );
    assert_eq!(next.price.unwrap().per_ktok_out, MicroUsd::new(99_000));
}

// ---------------------------------------------------------------------------
// One accounting authority per account.
// ---------------------------------------------------------------------------

/// A discovery record names the account and the authority that spends, and
/// carries no figures. Every mutation refuses it, so an instance file can never
/// become a second spendable copy — and a doctored one that carries a limit is
/// named rather than read as authority.
#[test]
fn budget_state_instance_records_are_discovery_only() {
    let dir = dir("instance");
    let authority_path = account_path(&dir);
    let mut authority = open(&dir, card(1_000, 2_000, 10_000));
    let row = reserve(
        &mut authority,
        "t-leaf",
        MicroUsd::new(4_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");

    // A second file for the same account: discovery only.
    let instance_path = dir.0.join("budget.instance.toml");
    let instance = instance_record(&instance_path, "acct-main", &authority_path);
    instance.save().expect("write the instance record");
    let mut instance = Account::load(&instance_path).expect("reopen the instance");
    assert_eq!(instance.header.role, Role::Instance);
    assert!(!instance.is_authoritative());
    assert_eq!(instance.header.authority, authority_path.to_string_lossy());

    let refusals = vec![
        budget::reserve(&mut instance, "t-ghost", MicroUsd::new(1), card(1, 1, 1))
            .expect_err("an instance cannot reserve"),
        budget::allocate(&mut instance, &row.id, used(1, 1, 1), None)
            .expect_err("an instance cannot allocate"),
        budget::settle(&mut instance, &row.id, used(1, 1, 1))
            .expect_err("an instance cannot settle"),
        budget::release(&mut instance, &row.id, ReleaseReason::Cancelled)
            .expect_err("an instance cannot release"),
        budget::compact(&mut instance).expect_err("an instance cannot compact"),
    ];
    for refusal in refusals {
        assert!(
            matches!(
                refusal,
                budget::Refusal::NotAuthoritative {
                    role: "instance",
                    ..
                }
            ),
            "every mutation refuses a discovery record: {refusal:?}"
        );
    }
    assert_eq!(
        instance.rows.len(),
        0,
        "nothing was written to the instance"
    );
    assert_eq!(
        instance.ledger().expect("identity").spendable,
        MicroUsd::ZERO
    );

    // The authority is untouched by all of that, and holds exactly one
    // commitment.
    let reopened = Account::load(&authority_path).expect("reopen the authority");
    assert_eq!(
        identity(&reopened),
        (10_000_000, 0, 4_000_000, 1_000_000, 5_000_000)
    );
    assert_eq!(reopened.rows.len(), 1);
}

/// A doctored instance that claims a limit is refused by `validate`, so a
/// second spendable copy cannot be smuggled in as a discovery record.
#[test]
fn budget_state_doctored_instance_carrying_a_limit_is_named() {
    let dir = dir("doctored");
    let instance_path = dir.0.join("budget.instance.toml");
    let text = format!(
        "[budget]\naccount = \"acct-main\"\nrole = \"instance\"\nauthority = {}\nmonthly_limit = \
         50000000\nprotected_reserve = 0\nsettled = 0\nprice = \"known\"\nper_request = 0\n\
         per_ktok_in = 0\nper_ktok_out = 0\n",
        budget_quoted(&dir.0.join("authority.toml").to_string_lossy())
    );
    let instance = Account::parse(&text, &instance_path).expect("the bytes parse");
    let problems = instance.validate();
    assert!(
        problems
            .iter()
            .any(|line| line.contains("discovery record is never independently spendable")),
        "a limit on an instance is named: {problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|line| line.contains("an `instance` record carries")),
        "and it is the limit specifically: {problems:?}"
    );
}

fn budget_quoted(text: &str) -> String {
    format!("\"{text}\"")
}

// ---------------------------------------------------------------------------
// The closed schema and the identity's refusals.
// ---------------------------------------------------------------------------

/// Compaction drops terminal rows and refuses to drop a live one: a dropped
/// live reservation would hand back money a provider may still charge.
#[test]
fn budget_state_compaction_keeps_live_reservations() {
    let dir = dir("compact");
    let path = account_path(&dir);
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let live = reserve(
        &mut account,
        "t-live",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    let done = reserve(
        &mut account,
        "t-done",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    release(&mut account, &done.id, ReleaseReason::RetryExhausted).expect("release");
    assert_eq!(account.rows.len(), 2);

    assert_eq!(
        compact(&mut account).expect_err("a live reservation is kept"),
        budget::Refusal::OpenReservation {
            id: live.id.clone()
        }
    );
    assert_eq!(account.rows.len(), 2, "the refusal wrote nothing");

    settle(&mut account, &live.id, Usage::Unknown).expect("mark unresolved");
    assert_eq!(
        compact(&mut account).expect_err("an unresolved reservation is still live"),
        budget::Refusal::OpenReservation {
            id: live.id.clone()
        }
    );

    // With both rows terminal the file compacts, and the figure it recomputes
    // afterwards is unchanged: dropping terminal rows moves no money.
    settle(&mut account, &live.id, used(0, 0, 0)).expect("settle nothing");
    let before = identity(&account);
    assert_eq!(compact(&mut account).expect("compact"), 2);
    assert_eq!(account.rows.len(), 0);
    assert_eq!(identity(&account), before, "compaction moved no money");
    assert_eq!(Account::load(&path).expect("reopen").rows.len(), 0);
}

/// The refusals that are not about spending: a relative path, a closed schema
/// and a doctored identity. Each names its line.
#[test]
fn budget_state_closed_schema_refusals() {
    let dir = dir("schema");
    let path = account_path(&dir);
    let _ = open(&dir, card(1_000, 2_000, 10_000));

    // A relative path is a usage error: resolved against a working directory it
    // is a different account per directory.
    assert_eq!(
        Account::load(PathBuf::from("relative/budget.toml").as_path()).expect_err("relative"),
        budget::Refusal::NotAbsolute {
            path: PathBuf::from("relative/budget.toml")
        }
    );

    // An unknown key.
    let text = std::fs::read_to_string(&path).expect("read the fixture");
    assert_eq!(
        Account::parse(&format!("{text}oops = 1\n"), &path).expect_err("unknown key"),
        budget::Refusal::Parse {
            path: path.clone(),
            line: 12,
            problem: "unknown key `oops`".to_string(),
        }
    );
    // An unknown section.
    assert!(matches!(
        Account::parse(&format!("{text}\n[other]\nx = 1\n"), &path).expect_err("section"),
        budget::Refusal::Parse { line: 13, .. }
    ));
    // A negative figure, which would be a wrapped u64 if the reader narrowed
    // blindly.
    assert!(matches!(
        Account::parse(
            &text.replace("monthly_limit = 10000000", "monthly_limit = -1"),
            &path
        )
        .expect_err("negative"),
        budget::Refusal::Parse { problem, .. } if problem.contains("is negative"),
    ));
    // A figure that does not close: the settled total above the limit means
    // there is no spendable figure at all.
    let overspent = Account::parse(&text.replace("settled = 0", "settled = 20000000"), &path)
        .expect("the bytes parse");
    assert!(matches!(
        overspent.ledger().expect_err("no spendable figure"),
        budget::Refusal::Overspent { .. }
    ));
    assert!(overspent
        .validate()
        .iter()
        .any(|line| line.contains("no spendable figure")));
}

/// The rendered file round-trips to the same bytes, so a receipt of the account
/// is comparable and a durable record is byte-identical across a reopen.
#[test]
fn budget_state_render_round_trips() {
    let dir = dir("roundtrip");
    let path = account_path(&dir);
    let mut account = open(&dir, card(1_000, 2_000, 10_000));
    let first = reserve(
        &mut account,
        "t-leaf",
        MicroUsd::new(1_000_000),
        card(1_000, 2_000, 10_000),
    )
    .expect("reserve");
    assert_eq!(first.id, "r-00000001");
    let second =
        reserve(&mut account, "t-dirty", MicroUsd::new(1_000_000), None).expect("reserve unpriced");
    assert_eq!(second.price, None, "an unpriced reservation says so");
    allocate(&mut account, &first.id, used(1, 1, 1), None).expect("allocate the priced row");

    let bytes = std::fs::read_to_string(&path).expect("read");
    let reparsed = Account::parse(&bytes, &path).expect("reparse");
    assert_eq!(
        reparsed.to_toml(),
        bytes,
        "render(parse(render(x))) == render(x)"
    );
    assert!(reparsed.validate().is_empty(), "{:?}", reparsed.validate());
    // The unpriced row says so in the file rather than omitting the keys.
    assert!(bytes.contains("price = \"unknown\""));
}
