//! INTENT-BUDGET-W38-T1 — the durable reservation id, and the settlement entry
//! that reads it (`docs/DIAGNOSTICS.md` §7.4).
//!
//! A [`ReservationGrant`] is produced only by `reserve_for_launch`, lives in the
//! tick that reserved, and is dropped when that tick returns: it has no public
//! constructor and cannot be reconstructed. So a reservation taken by a routed
//! launch had no durable name, and `integrate`, `return` and a restarted
//! supervisor could not reach `settle_on_integration` at all. The fix is a
//! durable `r-<id>` column on the `taken` ledger row plus
//! [`settle_reserved`](telos_runtime::fleet::settle_reserved), which resolves
//! that id against the loaded account.
//!
//! Gate: `cargo test -p telos-runtime --test budget_durable`, alongside
//! `--test budget_fleet` and `--test budget_state`.
//!
//! | test | what it holds |
//! |---|---|
//! | D1 | two racers with a real `flock` and a `Barrier(2)` over the whole spendable produce one grant and one typed `budget_refused`, and the winner's id is durable, survives a log reopen, and names the live row in the reopened account |
//! | D2 | **the crash/restart case** — the in-memory `BudgetedLaunch`, the account handle and the log are dropped; the log and the account reopen from disk and `settle_reserved` settles by the recovered id, with no grant and no constructor. A second settle of the same id is refused as terminal |
//! | D3 | `settle_reserved` refuses a foreign task's id by name and preserves every typed refusal `budget::settle` raises, each leaving the file byte-identical; `Usage::Unknown` stays held and its later reconciliation settles |
//! | D4 | the column is read-side enforced (a `refused` row naming a reservation is malformed) and additive (a row written without the key parses; an absent id writes no key) |
//!
//! What this does NOT show: no launch route reserves yet (`fleet_cmd.rs:697-702`
//! returns `LaunchError::Unavailable` before any budget call), so nothing in
//! production writes the id — D1 and D2 append the `taken_reserved` row the way
//! the launch path will once it holds a grant. `integrate` still does not call
//! `settle_reserved`. Both are named residuals, not properties proved here.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use telos_agent::eventlog::EventLog;
use telos_agent::types::{Event as LogEvent, EventKind, FleetLeaseEvent as LeaseEvent};
use telos_runtime::budget::{
    authority_record, instance_record, Account, Disposition, MicroUsd, RateCard, Refusal,
    SettleOutcome, Usage,
};
use telos_runtime::fleet::{
    budgeted_launch, settle_reserved, tick_with_ledger, Blocker, BlockerCause, BudgetedLaunch,
    FleetState, LaunchRequest, LeaseRefusal, ReservationGrant,
};
use telos_runtime::fleet_ledger::{fold_ledger, Ledger};

static N: AtomicU64 = AtomicU64::new(0);

/// A scratch directory outside the `/tmp` tmpfs where there is one: this host
/// fills `/tmp` with finished control copies (`AGENTS.md` §10).
fn scratch(label: &str) -> PathBuf {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let base = if Path::new("/tmp/opencode").is_dir() {
        PathBuf::from("/tmp/opencode")
    } else {
        std::env::temp_dir()
    };
    let path = base.join(format!(
        "intent-budget-durable-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("create scratch dir");
    path
}

fn account_path(dir: &Path) -> PathBuf {
    dir.join("budget.toml")
}

/// 10 USD monthly limit, 1 USD protected reserve, nothing settled, no rows.
fn account(dir: &Path) -> Account {
    let path = account_path(dir);
    let mut account = authority_record(&path, "acct-main");
    account.header.monthly_limit = MicroUsd::new(10_000_000);
    account.header.protected_reserve = MicroUsd::new(1_000_000);
    account.save().expect("write the account");
    Account::load(&path).expect("reopen the account")
}

fn card() -> Option<RateCard> {
    Some(RateCard {
        per_request: MicroUsd::new(1_000),
        per_ktok_in: MicroUsd::new(2_000),
        per_ktok_out: MicroUsd::new(10_000),
    })
}

fn used(requests: u64, input_ktok: u64, output_ktok: u64) -> Usage {
    Usage::Known {
        requests,
        input_ktok,
        output_ktok,
    }
}

/// One approved pending task with disjoint paths, under the file name `name`.
fn population(dir: &Path, name: &str, count: usize) -> (PathBuf, FleetState) {
    let path = dir.join(format!("{name}.toml"));
    let mut text = String::from(
        "[fleet]\ntarget_active = 8\nfloor_active = 1\ntick_ms = 15000\nrefill = true\n",
    );
    for index in 0..count {
        text.push_str(&format!(
            "\n[[task]]\nid = \"t-{index:02}\"\ndepends_on = []\nowned_paths = \
             [\"/w/fleet/{index:02}.rs\"]\nbase_revision = \"af3ad9a\"\napproved = true\nstate = \
             \"pending\"\nlease = 0\n"
        ));
    }
    std::fs::write(&path, text).expect("write state");
    let state = FleetState::load(&path).expect("the population parses");
    (path, state)
}

fn request(task: &str, generation: u64) -> LaunchRequest {
    LaunchRequest {
        task: task.to_string(),
        generation,
        paths: vec![PathBuf::from(format!("/w/fleet/{task}.rs"))],
        base_revision: "af3ad9a".to_string(),
    }
}

// ---------------------------------------------------------------------------
// D1 — the taken grant's id is durable, under contention.
// ---------------------------------------------------------------------------

/// D1 — two supervisors, one allowance, a real `flock` inside
/// [`budget::reserve`](telos_runtime::budget::reserve), a real
/// [`Barrier`] between them. Both ask the whole spendable figure, so the loser
/// cannot afford its request and is refused with the figures named. The winner's
/// `r-<id>` is written on the `taken` row, survives a reopen of the log, and
/// names the live row in the reopened account — which is the whole point of the
/// column: the id on the log is the id on the money.
#[test]
fn budget_durable_one_racer_takes_the_allowance_and_its_id_is_durable() {
    for round in 0..4u64 {
        let dir = scratch(&format!("d1r{round}"));
        let affordable = account(&dir).ledger().expect("identity").spendable;
        assert_eq!(affordable.get(), 9_000_000);
        let barrier = Arc::new(Barrier::new(2));

        let mut racers = Vec::new();
        for supervisor in 0..2u32 {
            let dir = dir.clone();
            let barrier = Arc::clone(&barrier);
            racers.push(std::thread::spawn(move || {
                let mut account = Account::load(&account_path(&dir)).expect("open the account");
                let request = request(&format!("t-{supervisor:02}"), 1);
                let mut log_path = dir.clone();
                log_path.push(format!("events-{supervisor}.jsonl"));
                let mut log = EventLog::create(&log_path).expect("create the log");
                barrier.wait();
                let result = telos_runtime::fleet::reserve_for_launch(
                    &mut account,
                    &request,
                    affordable,
                    card(),
                );
                match result {
                    Ok(grant) => {
                        // The durable write a launch makes once it holds the
                        // grant: the id crosses onto the `taken` row here and
                        // nowhere else.
                        let id = grant.id().to_string();
                        {
                            let mut ledger = Ledger::new(&mut log);
                            ledger.request(&request).expect("write the request");
                            ledger
                                .taken_reserved(&request.task, 1, None, Some(&id))
                                .expect("write the taken row with the id");
                        }
                        drop(log);
                        (Some((request.task.clone(), id, log_path)), None)
                    }
                    Err(refusal) => {
                        let cause = refusal.cause();
                        {
                            let mut ledger = Ledger::new(&mut log);
                            ledger.request(&request).expect("write the request");
                            ledger
                                .blocker(&Blocker {
                                    task: request.task.clone(),
                                    cause,
                                    detail: refusal.to_string(),
                                })
                                .expect("write the blocker");
                        }
                        drop(log);
                        (None, Some((refusal, log_path)))
                    }
                }
            }));
        }

        let results: Vec<_> = racers
            .into_iter()
            .map(|racer| racer.join().expect("racer thread"))
            .collect();
        let winners: Vec<_> = results.iter().filter_map(|(w, _)| w.clone()).collect();
        let losers: Vec<_> = results.iter().filter_map(|(_, l)| l.clone()).collect();
        assert_eq!(
            winners.len(),
            1,
            "exactly one grant between them, round {round}"
        );
        assert_eq!(losers.len(), 1, "exactly one refusal, round {round}");

        // The refusal is typed and names the figures it was refused against.
        let (refusal, loser_log) = &losers[0];
        assert!(
            matches!(
                refusal,
                LeaseRefusal::Budget(Refusal::InsufficientSpendable {
                    requested,
                    spendable,
                    ..
                }) if requested.get() == 9_000_000 && spendable.get() == 0
            ),
            "refused by name with the figures: {refusal}"
        );
        assert!(
            refusal.to_string().contains("budget") && refusal.to_string().contains("spendable"),
            "the refusal is a budget refusal: {refusal}"
        );

        // The winner's id came off disk: a fresh `EventLog::open`, folded.
        let (task, id, winner_log) = &winners[0];
        let reopened = EventLog::open(winner_log).expect("the winner's log reopens");
        let events: Vec<LogEvent> = reopened.events().to_vec();
        drop(reopened);
        let fold = fold_ledger(&events);
        assert!(
            fold.malformed.is_empty(),
            "no malformed row: {:?}",
            fold.malformed
        );
        let record = fold.record(task).expect("the taken launch is in the fold");
        assert!(record.taken);
        assert_eq!(
            record.reservation.as_deref(),
            Some(id.as_str()),
            "the durable row names the reservation the launch was taken under"
        );
        assert!(record.reservation.as_deref().unwrap().starts_with("r-"));

        // And the loser's log records a refusal with no reservation: nothing ran,
        // so nothing is held and no id is invented.
        let loser = EventLog::open(loser_log).expect("the loser's log reopens");
        let loser_events: Vec<LogEvent> = loser.events().to_vec();
        drop(loser);
        let loser_fold = fold_ledger(&loser_events);
        assert!(
            loser_fold.malformed.is_empty(),
            "{:?}",
            loser_fold.malformed
        );
        assert_eq!(loser_fold.blockers.len(), 1);
        match loser_fold.blockers[0].cause.clone() {
            BlockerCause::BudgetRefused(message) => {
                assert!(
                    message.contains("9000000") && message.contains("0 spendable"),
                    "{message}"
                )
            }
            other => panic!("the loser's refusal is not reconstructible: {other:?}"),
        }
        for record in &loser_fold.records {
            assert_eq!(
                record.reservation, None,
                "a refused launch names no reservation: {record:?}"
            );
        }

        // The tie to the money: the id in the log is the row in the account.
        let money = Account::load(&account_path(&dir)).expect("reopen after the race");
        assert_eq!(money.rows.len(), 1, "one reservation, not two");
        assert_eq!(money.rows[0].id, *id, "the account row IS the logged id");
        assert_eq!(money.rows[0].disposition, Disposition::Open);
        assert_eq!(
            money.rows[0].held, affordable,
            "the whole allowance is held"
        );
        assert_eq!(
            money
                .row(record.reservation.as_deref().expect("the fold named it"))
                .map(|row| row.held),
            Some(affordable),
            "the fold's id resolves against the reopened account"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------------------------------------------------------------------------
// D2 — a settlement outlives the process that took the grant.
// ---------------------------------------------------------------------------

/// D2 — **the crash/restart case.** A launch runs through a `BudgetedLaunch`,
/// which allocates before the request and names a session. The grant is copied to
/// the `taken` row as a plain id, and then the binding, the account handle and
/// the log are all dropped: this process can produce no further
/// [`ReservationGrant`], and no public constructor exists to make one. The log
/// and the account are reopened from disk, the id is recovered from the fold, and
/// [`settle_reserved`] settles by it. A second settle of the same recovered id is
/// refused as terminal, so a duplicated integrate cannot double-charge.
#[test]
fn budget_durable_a_settlement_is_named_by_the_durable_id_after_a_restart() {
    let dir = scratch("d2");
    let log_path = dir.join("events.jsonl");
    let (_state_path, mut state) = population(&dir, "fleet", 1);
    let mut log = EventLog::create(&log_path).expect("create the log");
    let mut account = account(&dir);
    let wrote: Option<String>;

    {
        let mut ledger = Ledger::new(&mut log);
        let account_dir = dir.clone();
        let route = &mut move |request: &LaunchRequest, grant: &ReservationGrant| {
            assert_eq!(grant.task(), request.task);
            let mut drawn =
                Account::load(&account_path(&account_dir)).expect("durable before the route");
            let charge = telos_runtime::budget::allocate(
                &mut drawn,
                grant.id(),
                used(4, 10, 20),
                grant.price(),
            )
            .expect("allocate before the request");
            assert_eq!(charge, MicroUsd::new(224_000));
            Ok(Some(format!("ses_{}", request.task)))
        };
        let mut budgeted =
            BudgetedLaunch::new(&mut account, MicroUsd::new(3_000_000), card(), route);
        {
            let mut launch = budgeted_launch(&mut budgeted);
            let outcome = tick_with_ledger(&mut state, &mut launch, None, Some(&mut ledger))
                .expect("the tick");
            assert_eq!(outcome.launched.len(), 1, "{outcome:?}");
        }
        // The launch ran under a grant; the id is the only thing that leaves.
        let id = budgeted
            .grant_for("t-00")
            .expect("the grant the launch took")
            .id()
            .to_string();
        // The tick's own `taken` row carries no id yet — the launch path reaches
        // no budget at all (`fleet_cmd.rs:697-702` returns `Unavailable` before any
        // `reserve`), so the durable row carrying the id is appended here, which
        // is the write the launch path makes once it holds the grant.
        ledger
            .taken_reserved("t-00", 1, Some("ses_t-00"), Some(&id))
            .expect("write the taken row with the id");
        wrote = Some(id);
    }
    // The crash: every in-memory handle goes. Nothing here is a
    // `ReservationGrant`, and nothing can make one.
    drop(log);
    drop(account);
    drop(state);

    // Restart: both records come off disk.
    let reopened = EventLog::open(&log_path).expect("the log reopens after the crash");
    let events: Vec<LogEvent> = reopened.events().to_vec();
    drop(reopened);
    let fold = fold_ledger(&events);
    assert!(
        fold.malformed.is_empty(),
        "no malformed row: {:?}",
        fold.malformed
    );
    let record = fold
        .record("t-00")
        .expect("the taken launch is in the fold");
    assert!(record.taken);
    assert!(
        record.receipt.is_none(),
        "no receipt row: the integration has not happened yet"
    );
    let recovered = record
        .reservation
        .clone()
        .expect("the fold recovered the reservation id from the log alone");
    assert_eq!(recovered, wrote.expect("the id that was written"));

    let mut money = Account::load(&account_path(&dir)).expect("the account reopens");
    assert_eq!(money.rows.len(), 1);
    assert_eq!(
        money.rows[0].id, recovered,
        "the recovered id names the live row"
    );
    assert_eq!(money.rows[0].disposition, Disposition::Open, "still held");
    assert_eq!(money.ledger().expect("identity").reserved.get(), 3_000_000);

    // Settled by the recovered id, with no grant in hand.
    let settled =
        settle_reserved(&mut money, "t-00", &recovered, used(4, 10, 20)).expect("settled by id");
    assert_eq!(
        settled,
        SettleOutcome::Settled {
            charge: MicroUsd::new(224_000),
            released: MicroUsd::new(2_776_000),
        }
    );
    let after = Account::load(&account_path(&dir)).expect("reopen after settlement");
    assert!(after.validate().is_empty(), "{:?}", after.validate());
    let identity = after.ledger().expect("identity");
    assert!(identity.balanced());
    assert_eq!(
        (
            identity.settled.get(),
            identity.reserved.get(),
            identity.spendable.get()
        ),
        (224_000, 0, 8_776_000),
        "the commitment is returned and the account is whole again"
    );
    assert_eq!(after.rows[0].disposition, Disposition::Settled);
    assert_eq!(after.rows[0].holds(), MicroUsd::ZERO);

    // A second settle of the same recovered id is refused as terminal: settlement
    // is idempotent by refusal, so a duplicated integrate cannot double-charge.
    let mut again = Account::load(&account_path(&dir)).expect("reopen");
    let repeat =
        settle_reserved(&mut again, "t-00", &recovered, used(4, 10, 20)).expect_err("terminal row");
    assert!(
        matches!(
            repeat,
            LeaseRefusal::Budget(Refusal::NotOpen { ref id, disposition })
                if *id == recovered && disposition == "settled"
        ),
        "a settled row is refused by name: {repeat}"
    );
    assert_eq!(
        Account::load(&account_path(&dir))
            .expect("reopen")
            .header
            .settled,
        MicroUsd::new(224_000),
        "the refused second settle moved nothing"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// D3 — attribution and the refusal set.
// ---------------------------------------------------------------------------

/// D3 — the settlement entry is attributed and refuses by name. A row reserved
/// for another task is [`LeaseRefusal::NoReservation`]; an id no row carries is
/// the account's own `unknown_reservation`; a terminal row is `not open`; an
/// unpriced row is `price_unknown`; a charge above what was drawn is
/// `charge_exceeds_allocated`; a discovery record is `not authoritative`. Each
/// refusal leaves the file untouched. `Usage::Unknown` moves nothing and the
/// commitment stands — it is not released by silence — and a later call with the
/// figure is the reconciliation.
#[test]
fn budget_durable_settle_reserved_is_attributed_and_keeps_every_typed_refusal() {
    let dir = scratch("d3");
    let mut account = account(&dir);
    let bytes = || std::fs::read(account_path(&dir)).expect("read the account file");

    // (a) A row reserved for `t-00` is not `t-99`'s to settle.
    let id = telos_runtime::fleet::reserve_for_launch(
        &mut account,
        &request("t-00", 1),
        MicroUsd::new(3_000_000),
        card(),
    )
    .expect("reserve")
    .id()
    .to_string();
    telos_runtime::budget::allocate(&mut account, &id, used(4, 10, 20), card())
        .expect("allocate before the request");
    let before = bytes();
    let foreign = settle_reserved(&mut account, "t-99", &id, used(4, 10, 20))
        .expect_err("another task's reservation is refused");
    assert_eq!(
        foreign,
        LeaseRefusal::NoReservation {
            task: "t-99".to_string()
        },
        "refused by name, the same refusal `require` raises"
    );
    assert_eq!(bytes(), before, "the refused settle wrote nothing");

    // (b) An id no row carries is the account's own refusal, naming the id.
    let absent = settle_reserved(&mut account, "t-00", "r-99999999", used(1, 1, 1))
        .expect_err("an unknown id is refused");
    assert!(
        matches!(
            absent,
            LeaseRefusal::Budget(Refusal::UnknownReservation { ref id }) if id == "r-99999999"
        ),
        "refused by name: {absent}"
    );
    assert_eq!(bytes(), before, "the refused settle wrote nothing");

    // (c) `Usage::Unknown` is held, not released and not priced at zero.
    let unknown = settle_reserved(&mut account, "t-00", &id, Usage::Unknown)
        .expect("an unknown settlement is not a refusal");
    assert_eq!(
        unknown,
        SettleOutcome::Unresolved {
            holds: MicroUsd::new(3_000_000)
        },
        "the whole allowance stands: unknown is not zero"
    );
    let held = Account::load(&account_path(&dir)).expect("reopen");
    assert_eq!(held.rows[0].disposition, Disposition::Unresolved);
    assert_eq!(held.ledger().expect("identity").reserved.get(), 3_000_000);
    assert_eq!(held.ledger().expect("identity").settled.get(), 0);

    // (d) The reconciliation supplies the figure.
    assert_eq!(
        settle_reserved(&mut account, "t-00", &id, used(4, 10, 20)).expect("reconciled"),
        SettleOutcome::Settled {
            charge: MicroUsd::new(224_000),
            released: MicroUsd::new(2_776_000),
        }
    );

    // (e) A charge above what was drawn is refused, not over-drawn.
    let drawn_id = telos_runtime::fleet::reserve_for_launch(
        &mut account,
        &request("t-01", 1),
        MicroUsd::new(3_000_000),
        card(),
    )
    .expect("reserve")
    .id()
    .to_string();
    telos_runtime::budget::allocate(&mut account, &drawn_id, used(1, 1, 1), card())
        .expect("allocate");
    let before = bytes();
    let overdrawn =
        settle_reserved(&mut account, "t-01", &drawn_id, used(4, 10, 20)).expect_err("over-drawn");
    assert!(
        matches!(
            overdrawn,
            LeaseRefusal::Budget(Refusal::ChargeExceedsAllocated { .. })
        ),
        "refused by name: {overdrawn}"
    );
    assert_eq!(bytes(), before, "the refused settle wrote nothing");

    // (f) A row reserved with no card cannot be priced and is not priced at zero.
    let unpriced_id = telos_runtime::fleet::reserve_for_launch(
        &mut account,
        &request("t-02", 1),
        MicroUsd::new(3_000_000),
        None,
    )
    .expect("reserve")
    .id()
    .to_string();
    let unpriced =
        settle_reserved(&mut account, "t-02", &unpriced_id, used(1, 1, 1)).expect_err("no card");
    assert!(
        matches!(unpriced, LeaseRefusal::Budget(Refusal::PriceUnknown { .. })),
        "refused by name: {unpriced}"
    );

    // (g) A discovery record is not spendable and the mutation is refused.
    let discovery = instance_record(&dir.join("instance.toml"), "acct-main", &account_path(&dir));
    discovery.save().expect("write the discovery record");
    let mut discovery = Account::load(&discovery.path).expect("open the discovery record");
    let not_authoritative =
        settle_reserved(&mut discovery, "t-00", &id, used(1, 1, 1)).expect_err("not authoritative");
    assert!(
        matches!(
            not_authoritative,
            LeaseRefusal::Budget(Refusal::NotAuthoritative { .. })
        ),
        "refused by name: {not_authoritative}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// The read side of the new column, as two hand-written rows: a `refused` lease
/// naming a reservation is malformed (nothing ran, so nothing is held), and a
/// row written before the column existed still parses — the schema change is
/// additive, so an old log is not unreadable.
#[test]
fn budget_durable_a_refused_row_naming_a_reservation_is_malformed_and_an_old_row_parses() {
    let dir = scratch("d3b");
    let log_path = dir.join("events.jsonl");
    let log = EventLog::create(&log_path).expect("create the log");
    let events: Vec<LogEvent> = log.events().to_vec();
    drop(log);
    assert!(events.is_empty(), "a fresh log is empty");

    // A `taken` row carrying an id, then a `refused` row carrying one: the second
    // is the contradiction.
    let request_row = LogEvent::new(
        0,
        EventKind::FleetTask(Box::new(telos_agent::types::FleetTaskEvent {
            task: "t-00".to_string(),
            generation: 1,
            paths: vec!["/w/fleet/t-00.rs".to_string()],
            base_revision: "af3ad9a".to_string(),
        })),
    );
    let refused_row = LogEvent::new(
        1,
        EventKind::FleetLease(Box::new(LeaseEvent {
            task: "t-00".to_string(),
            generation: 1,
            outcome: telos_agent::types::FleetLeaseOutcome::Refused,
            cause: Some("budget_refused: no spendable".to_string()),
            detail: "a refusal that nevertheless names a reservation".to_string(),
            session: None,
            reservation: Some("r-00000001".to_string()),
        })),
    );
    let fold = fold_ledger(&[request_row, refused_row]);
    assert!(
        fold.malformed
            .iter()
            .any(|line| line.contains("refused but names reservation")),
        "a refused row naming a reservation is malformed: {:?}",
        fold.malformed
    );

    // A row written before the column existed: no `reservation` key, and it
    // parses. An old log is not an unreadable log.
    let old: LeaseEvent = serde_json::from_value(serde_json::json!({
        "task": "t-00",
        "generation": 1,
        "outcome": "taken",
        "cause": null,
        "detail": "task `t-00` runs under lease generation 1",
        "session": "ses_t-00",
    }))
    .expect("a row written before the column existed still parses");
    assert_eq!(old.reservation, None, "absent, not invented");
    assert_eq!(old.session.as_deref(), Some("ses_t-00"));

    // And the row round-trips: the id is written on disk, not only in memory.
    let written = serde_json::to_value(&LeaseEvent {
        task: "t-01".to_string(),
        generation: 2,
        outcome: telos_agent::types::FleetLeaseOutcome::Taken,
        cause: None,
        detail: "task `t-01` runs under lease generation 2".to_string(),
        session: None,
        reservation: Some("r-00000002".to_string()),
    })
    .expect("serialise");
    assert_eq!(
        written["reservation"],
        serde_json::json!("r-00000002"),
        "the id is on the wire"
    );
    let none_written = serde_json::to_value(&LeaseEvent {
        task: "t-01".to_string(),
        generation: 2,
        outcome: telos_agent::types::FleetLeaseOutcome::Taken,
        cause: None,
        detail: "task `t-01` runs under lease generation 2".to_string(),
        session: None,
        reservation: None,
    })
    .expect("serialise");
    assert!(
        none_written.get("reservation").is_none(),
        "an absent id leaves no key at all: {none_written}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
