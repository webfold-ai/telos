//! INTENT-BUDGET-RESERVE — the monthly envelope as a typed state, and the fleet
//! lease bound to it (`docs/DIAGNOSTICS.md` §7.4).
//!
//! Gate: `cargo test -p telos-runtime --test budget_fleet`, alongside
//! `--test budget_state` and `cargo test -p intent-cli --test fleet`.
//!
//! | test | what it holds |
//! |---|---|
//! | V1 | the four terms are readings with provenance, a sampling time and a completeness class; `spendable` closes the identity |
//! | V2 | **a term that was not observed is `Unknown`, never `0`** — a discovery record and a missing file both refuse the read by name |
//! | V3 | an overspent account saturates the view at 0 and the mutation still refuses with no figure |
//! | L1 | reserve → allocate → launch → settle survives a fresh `EventLog::open` and a fresh account reopen |
//! | L2 | two supervisors' ticks compete for the last affordable allowance: exactly one launch, one grant, one named refusal |
//! | L3 | **a launch reached with no reservation is refused by name**, and a grant for another task does not authorise this one |
//! | L4 | a launch the account cannot afford reaches no route and keeps no lease |
//! | L5 | an integrated lease settles its reservation; `Usage::Unknown` settles nothing and leaves the commitment outstanding |
//! | L6 | `budget_refused: ` round-trips through the ledger fold as that cause, not as a malformed row |
//!
//! The durable reservation id and the settlement entry that reads it are
//! `--test budget_durable`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, SystemTime};

use telos_agent::eventlog::EventLog;
use telos_runtime::budget::{
    authority_record, instance_record, Account, Disposition, MicroUsd, RateCard, Usage,
};
use telos_runtime::budget_view::{BudgetState, NoFigures};
use telos_runtime::fleet::{
    budgeted_launch, require, settle_on_integration, tick_with_ledger, BlockerCause,
    BudgetedLaunch, FleetState, LaunchRequest, ReservationGrant, TaskState,
};
use telos_runtime::fleet_ledger::{fold_ledger, Ledger};
use telos_runtime::host::{Completeness, Source, Unknown};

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
        "intent-budget-fleet-{label}-{}-{n}",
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

/// The fleet population: `count` approved pending tasks with disjoint paths,
/// under the file name `name`. Two supervisors sharing one budget account get
/// DIFFERENT fleet state files, so the competition is over the money and not
/// over the lease.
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
// V1–V3 — the typed state.
// ---------------------------------------------------------------------------

/// V1 — the four terms are readings, and `spendable` closes the identity over
/// them. Every term carries a source, a sampling time and a completeness class,
/// and `spendable` is `Derived` from the four by name.
#[test]
fn budget_fleet_spendable_is_derived_from_four_provenanced_terms() {
    let dir = scratch("v1");
    let account = account(&dir);
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);

    let state = BudgetState::of(&account, at).expect("an authority record reads");
    for term in [
        &state.limit,
        &state.settled,
        &state.outstanding,
        &state.protected,
    ] {
        assert_eq!(term.completeness(), Some(Completeness::Complete));
        assert_eq!(term.sampled_at(), at, "one read, one sampling time");
        assert_eq!(term.reason(), None);
        assert!(
            matches!(term.source(), Source::File(_)),
            "a term read from the account names the file: {term:?}"
        );
    }
    assert_eq!(state.limit.value().map(|v| v.get()), Some(10_000_000));
    assert_eq!(state.settled.value().map(|v| v.get()), Some(0));
    assert_eq!(state.outstanding.value().map(|v| v.get()), Some(0));
    assert_eq!(state.protected.value().map(|v| v.get()), Some(1_000_000));

    let spendable = state.spendable();
    assert_eq!(spendable.value().map(|v| v.get()), Some(9_000_000));
    assert_eq!(
        spendable.source(),
        &Source::Derived(vec![
            "limit".to_string(),
            "settled".to_string(),
            "outstanding".to_string(),
            "protected".to_string(),
        ])
    );
    assert_eq!(
        state.balanced(),
        Some(true),
        "limit = settled + outstanding + protected + spendable"
    );
    assert!(
        state.affords(MicroUsd::new(9_000_000)),
        "exactly affordable"
    );
    assert!(!state.affords(MicroUsd::new(9_000_001)), "one µUSD past it");

    // A reservation moves `outstanding`, not `spendable`'s identity.
    let mut account = account;
    telos_runtime::budget::reserve(&mut account, "t-00", MicroUsd::new(3_000_000), card())
        .expect("reserve 3 USD");
    let held = BudgetState::of(&account, at).expect("re-read");
    assert_eq!(held.outstanding.value().map(|v| v.get()), Some(3_000_000));
    assert_eq!(held.spendable().value().map(|v| v.get()), Some(6_000_000));
    assert_eq!(held.balanced(), Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}

/// V2 — **Unknown is not zero.** A discovery record carries no figures and the
/// read is refused by name, where `Account::ledger` answers `spendable: 0`. The
/// two are different answers and the view must not collapse them: the ledger's
/// zero is asserted here precisely because it is what this slice stops a surface
/// from reporting.
#[test]
fn budget_fleet_a_term_that_was_not_observed_is_unknown_never_zero() {
    let dir = scratch("v2");
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    account(&dir);

    // (a) The discovery record. `ledger` reports a zero spendable, which is the
    // figure a real overspend gives; `BudgetState` refuses to answer at all.
    let instance_path = dir.join("instance.toml");
    let instance = instance_record(&instance_path, "acct-main", &account_path(&dir));
    instance.save().expect("write the discovery record");
    assert_eq!(
        instance.ledger().expect("the arithmetic closes").spendable,
        MicroUsd::ZERO,
        "the ledger answers zero for a record with no figures — the defect this view closes"
    );
    let refusal = BudgetState::of(&instance, at).expect_err("a discovery record refuses the read");
    assert!(
        matches!(refusal, NoFigures::NotTheAuthority { .. }),
        "refused by name: {refusal}"
    );
    assert!(
        refusal.to_string().contains("not a limit of zero"),
        "the refusal says what a zero would have meant: {refusal}"
    );

    // (b) The state a surface must render instead: four `Unknown` terms, and a
    // `spendable` that is `Unknown` rather than `Known(ZERO)`.
    let unread = BudgetState::unknown(&instance_path, at);
    assert!(!unread.limit.is_known());
    assert_eq!(unread.limit.value(), None);
    assert_eq!(unread.spendable().value(), None, "Unknown, not Some(0)");
    assert_eq!(unread.spendable().reason(), Some(&Unknown::Absent));
    assert_eq!(
        unread.balanced(),
        None,
        "an unobserved state has not closed"
    );
    assert!(
        !unread.affords(MicroUsd::ZERO),
        "an unknown figure is never an affordable one, not even at zero"
    );
    let lines = unread.lines();
    assert_eq!(lines.len(), 5);
    for line in &lines {
        assert!(line.contains("unknown"), "no unlabelled number: {line}");
        assert!(
            !line.contains("= 0") && !line.contains("= 0 ("),
            "a missing term is never rendered as a zero: {line}"
        );
    }

    // (c) A file that is not there at all: a named refusal, not a zero state.
    let missing = BudgetState::open(&dir.join("absent.toml"), at)
        .expect_err("a missing record is a named refusal");
    assert!(
        matches!(missing, NoFigures::Unreadable { .. }),
        "refused by name: {missing}"
    );

    // (d) The authority reads, which is the contrast that makes (a)–(c) mean
    // something: the same call on the real record answers with a figure.
    let known = BudgetState::open(&account_path(&dir), at).expect("the authority reads");
    assert_eq!(known.spendable().value().map(|v| v.get()), Some(9_000_000));
    let _ = std::fs::remove_dir_all(&dir);
}

/// V3 — saturation is the view's, refusal is the account's. An overspent account
/// saturates the view at `Known(ZERO)` (a display needs a figure) and the mutation
/// still raises [`Refusal::Overspent`](telos_runtime::budget::Refusal::Overspent)
/// with no spendable figure at all, so a clamped zero authorises nothing.
#[test]
fn budget_fleet_an_overspent_account_saturates_the_view_and_refuses_the_mutation() {
    let dir = scratch("v3");
    let mut account = account(&dir);
    // A doctored record: the protected reserve exceeds what is left. `validate`
    // reports it; the arithmetic refuses to produce a figure.
    account.header.protected_reserve = MicroUsd::new(20_000_000);
    account.save().expect("write the doctored account");
    let loaded = Account::load(&account_path(&dir)).expect("reopen the doctored account");

    let refusal = loaded.ledger().expect_err("no spendable figure exists");
    assert!(
        matches!(refusal, telos_runtime::budget::Refusal::Overspent { .. }),
        "the account refuses by name: {refusal}"
    );
    assert!(
        !refusal.to_string().contains("spendable 0"),
        "the refusal hands out no figure at all: {refusal}"
    );
    let problems = loaded.validate();
    assert!(!problems.is_empty(), "validate names the violation");

    // The view saturates, and a saturated zero affords nothing — including zero.
    let view = BudgetState::of(&loaded, SystemTime::now()).expect("the terms still read");
    assert_eq!(
        view.spendable().value(),
        Some(&MicroUsd::ZERO),
        "the view saturates rather than underflowing"
    );
    assert!(
        !view.affords(MicroUsd::ZERO),
        "a saturated zero affords nothing"
    );
    assert_eq!(
        view.balanced(),
        Some(false),
        "the identity does not close: the clamp hid 10 USD of overspend, so no figure here is \
         authoritative"
    );
    // And the mutation path still refuses, so the saturation authorises nothing.
    let mut handle = account;
    assert!(matches!(
        telos_runtime::budget::reserve(&mut handle, "t-00", MicroUsd::ZERO, card()),
        Err(telos_runtime::budget::Refusal::Overspent { .. })
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// L1 — reserve → allocate → launch → settle, durable.
// ---------------------------------------------------------------------------

/// L1 — the round trip survives a crash. The launch goes through a tick carrying
/// the ledger, the reservation settles, and then both records are reopened from
/// disk: a fresh `EventLog::open` reconstructs the taken launch, and a fresh
/// account reopen carries the settled charge and no held allowance.
#[test]
fn budget_fleet_reserve_to_settle_survives_a_fresh_log_open_and_reopen() {
    let dir = scratch("l1");
    let log_path = dir.join("events.jsonl");
    let (state_path, mut state) = population(&dir, "fleet", 1);
    let mut log = EventLog::create(&log_path).expect("create the log");
    let mut account = account(&dir);
    let outcome;
    let route_calls = Arc::new(AtomicU32::new(0));
    let taken: Option<ReservationGrant>;

    {
        let mut ledger = Ledger::new(&mut log);
        // The route opens its OWN handle on the account: the binding holds the
        // tick's handle, and a draw before the provider request is the same
        // operation from either handle because it re-reads under the lock.
        let counter = Arc::clone(&route_calls);
        let account_dir = dir.clone();
        let route = &mut move |request: &LaunchRequest, grant: &ReservationGrant| {
            counter.fetch_add(1, Ordering::Relaxed);
            assert_eq!(grant.task(), request.task);
            assert_eq!(grant.allowance(), MicroUsd::new(3_000_000));
            let mut drawn_account =
                Account::load(&account_path(&account_dir)).expect("the reservation is durable");
            assert_eq!(
                drawn_account.rows.len(),
                1,
                "the row is on disk before the route"
            );
            // Draw the charge before the provider request, as §7.4 requires.
            let drawn = telos_runtime::budget::allocate(
                &mut drawn_account,
                grant.id(),
                used(4, 10, 20),
                grant.price(),
            )
            .expect("allocate before the request");
            assert_eq!(drawn, MicroUsd::new(224_000));
            Ok(Some(format!("ses_{}", request.task)))
        };
        let mut budgeted =
            BudgetedLaunch::new(&mut account, MicroUsd::new(3_000_000), card(), route);
        {
            let mut launch = budgeted_launch(&mut budgeted);
            outcome = tick_with_ledger(&mut state, &mut launch, None, Some(&mut ledger))
                .expect("the tick runs");
        }
        assert_eq!(outcome.launched.len(), 1, "one launch: {outcome:?}");
        assert_eq!(route_calls.load(Ordering::Relaxed), 1, "the route ran once");
        assert_eq!(budgeted.grants().len(), 1, "one reservation was taken");
        taken = budgeted.grant_for("t-00").cloned();
    }

    // The lease integrated: settle the reservation it was taken under.
    let grant = taken.expect("the grant the launch was taken under");
    let settled = settle_on_integration(&mut account, &grant, used(4, 10, 20))
        .expect("an integrated lease settles");
    assert_eq!(
        settled,
        telos_runtime::budget::SettleOutcome::Settled {
            // 4 requests × 1 000 + 10 ktok in × 2 000 + 20 ktok out × 10 000.
            charge: MicroUsd::new(224_000),
            // 3 000 000 reserved − 224 000 drawn returns to spendable.
            released: MicroUsd::new(2_776_000),
        }
    );
    drop(log);

    // (a) A fresh `EventLog::open`: the fold runs on the replayed rows, so what
    // it reconstructs came off disk.
    let reopened = EventLog::open(&log_path).expect("the log reopens");
    let events: Vec<telos_agent::types::Event> = reopened.events().to_vec();
    drop(reopened);
    let fold = fold_ledger(&events);
    assert!(
        fold.malformed.is_empty(),
        "no malformed row: {:?}",
        fold.malformed
    );
    let record = fold.record("t-00").expect("the launch is in the fold");
    assert!(record.taken, "the launch was taken, durably");
    assert_eq!(record.session.as_deref(), Some("ses_t-00"));
    assert_eq!(
        fold.open_tasks(),
        Vec::<&str>::new(),
        "no request left open"
    );

    // (b) A fresh account reopen: the reservation is terminal, the charge is
    // settled, and nothing is held.
    let account_file = Account::load(&account_path(&dir)).expect("the account reopens");
    assert!(
        account_file.validate().is_empty(),
        "the account is sound: {:?}",
        account_file.validate()
    );
    assert_eq!(account_file.rows.len(), 1);
    let row = &account_file.rows[0];
    assert_eq!(row.disposition, Disposition::Settled);
    assert_eq!(row.settled, MicroUsd::new(224_000));
    assert_eq!(row.holds(), MicroUsd::ZERO, "a settled row holds nothing");
    let ledger = account_file.ledger().expect("the identity closes");
    assert!(ledger.balanced());
    assert_eq!(
        (
            ledger.settled.get(),
            ledger.reserved.get(),
            ledger.spendable.get()
        ),
        (224_000, 0, 8_776_000),
        "10 − 0.224 settled − 0 held − 1 protected = 8.776 USD spendable"
    );
    // The fleet state file says the lease is running and the launch is durable
    // there too, on its own reopen.
    let fleet_after = FleetState::load(&state_path).expect("the fleet state reopens");
    assert_eq!(
        fleet_after.task("t-00").expect("the task").state,
        TaskState::Running
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// L2 — the first economic control, at the fleet.
// ---------------------------------------------------------------------------

/// L2 — two supervisors, two fleet state files, two budget handles, one
/// allowance. Each asks for the whole spendable figure in one launch; exactly one
/// route call may happen between them, and the loser is refused by name.
#[test]
fn budget_fleet_two_supervisors_compete_for_the_last_allowance() {
    for round in 0..4u64 {
        let dir = scratch(&format!("l2r{round}"));
        let affordable = account(&dir).ledger().expect("identity").spendable;
        assert_eq!(affordable.get(), 9_000_000);

        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for supervisor in 0..2u32 {
            let dir = dir.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                let (_state_path, mut state) = population(&dir, &format!("fleet-{supervisor}"), 1);
                let mut account = Account::load(&account_path(&dir)).expect("open the account");
                let mut log_path = dir.clone();
                log_path.push(format!("events-{supervisor}.jsonl"));
                let mut log = EventLog::create(&log_path).expect("create the log");
                let route_calls = Arc::new(AtomicU32::new(0));
                let counter = Arc::clone(&route_calls);
                let route = &mut move |_request: &LaunchRequest, _grant: &ReservationGrant| {
                    counter.fetch_add(1, Ordering::Relaxed);
                    Ok(Some(format!("ses_{supervisor}")))
                };
                let mut budgeted = BudgetedLaunch::new(&mut account, affordable, card(), route);
                barrier.wait();
                let outcome = {
                    let mut ledger = Ledger::new(&mut log);
                    let mut launch = budgeted_launch(&mut budgeted);
                    tick_with_ledger(&mut state, &mut launch, None, Some(&mut ledger))
                        .expect("the tick runs")
                };
                drop(log);
                (
                    supervisor,
                    route_calls,
                    outcome,
                    budgeted.grants().to_vec(),
                    log_path.clone(),
                    account,
                )
            }));
        }

        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("supervisor thread"))
            .collect();
        let launched: Vec<_> = results
            .iter()
            .filter(|(_, _, outcome, _, _, _)| !outcome.launched.is_empty())
            .collect();
        let refused: Vec<_> = results
            .iter()
            .filter(|(_, _, outcome, _, _, _)| outcome.launched.is_empty())
            .collect();
        assert_eq!(
            launched.len(),
            1,
            "exactly one supervisor may spend the last allowance, round {round}"
        );
        assert_eq!(refused.len(), 1, "exactly one is refused, round {round}");
        let (_, calls, _, grants, _, _) = launched[0];
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "the winner reached its route once"
        );
        assert_eq!(grants.len(), 1, "the winner holds one reservation");
        let (_, calls, outcome, grants, loser_log, _) = refused[0];
        assert_eq!(
            calls.load(Ordering::Relaxed),
            0,
            "the loser's route was never reached"
        );
        assert!(grants.is_empty(), "the loser holds no reservation");
        assert_eq!(outcome.launched.len(), 0);
        let blocker = outcome.blockers.first().expect("the refusal is recorded");
        assert!(
            matches!(&blocker.cause, BlockerCause::BudgetRefused(_)),
            "refused by name: {}",
            blocker.line()
        );
        let text = blocker.line();
        assert!(
            text.contains("budget_refused:")
                && text.contains("9000000")
                && text.contains("0 spendable"),
            "the refusal names the request and the spendable figure: {text}"
        );

        // The loser's refusal is durable under its own name: a fresh open of ITS
        // log reconstructs the cause and the figures it was refused against.
        let loser = EventLog::open(loser_log).expect("the loser's log reopens");
        let loser_events: Vec<telos_agent::types::Event> = loser.events().to_vec();
        drop(loser);
        let loser_fold = fold_ledger(&loser_events);
        assert!(
            loser_fold.malformed.is_empty(),
            "{:?}",
            loser_fold.malformed
        );
        match loser_fold.blockers.first().map(|b| &b.cause) {
            Some(BlockerCause::BudgetRefused(message)) => {
                assert!(message.contains("9000000"), "{message}");
                assert!(message.contains("0 spendable"), "{message}");
            }
            other => panic!("the loser's refusal is not reconstructible: {other:?}"),
        }

        // Reopen: one reservation on the account, holding the whole allowance.
        let reopened = Account::load(&account_path(&dir)).expect("reopen after the race");
        assert!(
            reopened.validate().is_empty(),
            "the account is sound: {:?}",
            reopened.validate()
        );
        assert_eq!(reopened.rows.len(), 1, "one reservation, not two");
        assert_eq!(reopened.rows[0].held, affordable);
        assert_eq!(reopened.rows[0].disposition, Disposition::Open);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------------------------------------------------------------------------
// L3 — no route without a reservation.
// ---------------------------------------------------------------------------

/// L3 — the enforcement point. `require` refuses `None` by name, and a grant
/// taken for another task does not authorise this launch: a reservation belongs
/// to the task it was reserved for and to no other.
#[test]
fn budget_fleet_a_launch_without_a_reservation_is_refused_by_name() {
    let dir = scratch("l3");
    let mut account = account(&dir);
    let wanted = request("t-00", 1);

    let refusal = require(&wanted, None).expect_err("no reservation is refused");
    assert_eq!(
        refusal,
        telos_runtime::fleet::LeaseRefusal::NoReservation {
            task: "t-00".to_string()
        },
        "refused by name"
    );
    assert!(
        refusal.to_string().contains("no budget reservation"),
        "the refusal says what is missing: {refusal}"
    );
    assert_eq!(
        refusal.cause().as_str(),
        format!(
            "budget_refused: lease `t-00` was launched with no budget reservation: reserve before \
             launch (docs/DIAGNOSTICS.md §7.4)"
        )
    );

    // A grant for another task is the same refusal: the reservation is not a
    // bearer token.
    let granted = telos_runtime::fleet::reserve_for_launch(
        &mut account,
        &request("t-99", 1),
        MicroUsd::new(1_000_000),
        card(),
    )
    .expect("reserve for another task");
    assert_eq!(
        require(&wanted, Some(&granted)).expect_err("a foreign grant is refused"),
        telos_runtime::fleet::LeaseRefusal::NoReservation {
            task: "t-00".to_string()
        }
    );
    // And the matching grant is accepted, so the check is the task's identity and
    // not a blanket refusal.
    let mine = telos_runtime::fleet::reserve_for_launch(
        &mut account,
        &wanted,
        MicroUsd::new(1_000_000),
        card(),
    )
    .expect("reserve for the wanted task");
    assert_eq!(
        require(&wanted, Some(&mine))
            .expect("the matching grant binds")
            .id(),
        mine.id()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// L4 — a launch the account cannot afford reaches no route, keeps no lease and
/// records a named blocker. Spendable is one µUSD and the allowance is ten.
#[test]
fn budget_fleet_a_launch_the_account_cannot_afford_reaches_no_route() {
    let dir = scratch("l4");
    let (state_path, mut state) = population(&dir, "fleet", 1);
    let path = account_path(&dir);
    let mut opened = authority_record(&path, "acct-main");
    opened.header.monthly_limit = MicroUsd::new(1_000_000);
    opened.header.protected_reserve = MicroUsd::new(999_999);
    opened.save().expect("write the account");
    let mut account = Account::load(&path).expect("open the account");
    assert_eq!(
        account.ledger().expect("identity").spendable,
        MicroUsd::new(1)
    );

    let route_calls = Arc::new(AtomicU32::new(0));
    let counter = Arc::clone(&route_calls);
    let route = &mut move |_request: &LaunchRequest, _grant: &ReservationGrant| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(None)
    };
    let mut budgeted = BudgetedLaunch::new(&mut account, MicroUsd::new(10), card(), route);
    let outcome = {
        let mut launch = budgeted_launch(&mut budgeted);
        tick_with_ledger(&mut state, &mut launch, None, None).expect("the tick runs")
    };

    assert_eq!(
        route_calls.load(Ordering::Relaxed),
        0,
        "no route is reached without a reservation"
    );
    assert!(outcome.launched.is_empty(), "nothing launched: {outcome:?}");
    assert!(budgeted.grants().is_empty(), "no reservation was taken");
    let blocker = outcome.blockers.first().expect("the refusal is recorded");
    assert!(
        matches!(&blocker.cause, BlockerCause::BudgetRefused(_)),
        "refused by name: {}",
        blocker.line()
    );
    assert!(
        blocker.line().contains("with 1 spendable"),
        "{}",
        blocker.line()
    );

    // No lease is kept: the task is launchable again, exactly as it was.
    let after = FleetState::load(&state_path).expect("reopen the fleet state");
    let task = after.task("t-00").expect("the task");
    assert_eq!(
        task.state,
        TaskState::Pending,
        "a refused launch keeps no lease: the task is launchable again"
    );
    // And the account is untouched by the refusal.
    assert_eq!(Account::load(&path).expect("reopen").rows.len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// L5 — settle, and Unknown is not zero in the lifecycle either.
// ---------------------------------------------------------------------------

/// L5 — an integrated lease settles: the charge moves into the settled total and
/// the unused allowance returns. A settlement whose usage is unknown moves
/// nothing, marks the row `unresolved` and leaves the whole commitment standing
/// until a second settlement supplies the figure.
#[test]
fn budget_fleet_an_integrated_lease_settles_and_unknown_usage_does_not() {
    let dir = scratch("l5");
    let mut account = account(&dir);
    let request = request("t-00", 1);
    let grant = telos_runtime::fleet::reserve_for_launch(
        &mut account,
        &request,
        MicroUsd::new(3_000_000),
        card(),
    )
    .expect("reserve before the launch");

    telos_runtime::budget::allocate(&mut account, grant.id(), used(2, 5, 10), card())
        .expect("allocate before the request");

    // Unknown usage: nothing moves and the whole commitment stands.
    let unknown = settle_on_integration(&mut account, &grant, Usage::Unknown)
        .expect("an unknown settlement is not a refusal to record");
    assert_eq!(
        unknown,
        telos_runtime::budget::SettleOutcome::Unresolved {
            holds: MicroUsd::new(3_000_000)
        },
        "the whole allowance is still outstanding, not zero and not released"
    );
    let reopened = Account::load(&account_path(&dir)).expect("reopen: unresolved survives a crash");
    assert_eq!(reopened.rows[0].disposition, Disposition::Unresolved);
    assert_eq!(
        reopened.ledger().expect("identity").reserved.get(),
        3_000_000
    );
    assert_eq!(
        reopened.ledger().expect("identity").settled.get(),
        0,
        "an unknown usage is not a charge of zero — it is a charge not yet known"
    );

    // The reconciliation supplies the figure.
    let settled =
        settle_on_integration(&mut account, &grant, used(2, 5, 10)).expect("the reconciliation");
    assert_eq!(
        settled,
        telos_runtime::budget::SettleOutcome::Settled {
            // 2 requests × 1 000 + 5 ktok in × 2 000 + 10 ktok out × 10 000.
            charge: MicroUsd::new(112_000),
            released: MicroUsd::new(2_888_000),
        }
    );
    let final_account = Account::load(&account_path(&dir)).expect("reopen after settlement");
    assert!(
        final_account.validate().is_empty(),
        "{:?}",
        final_account.validate()
    );
    let ledger = final_account.ledger().expect("identity");
    assert!(ledger.balanced());
    assert_eq!(
        (
            ledger.settled.get(),
            ledger.reserved.get(),
            ledger.spendable.get()
        ),
        (112_000, 0, 8_888_000)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// L6 — the refusal is durable under its own name.
// ---------------------------------------------------------------------------

/// L6 — a budget refusal round-trips through the ledger. The fold reads
/// `budget_refused: ` back as [`BlockerCause::BudgetRefused`] with its message,
/// and the row is not `malformed`: a refusal that cannot be reconstructed from
/// the log alone has not been recorded.
#[test]
fn budget_fleet_a_budget_refusal_round_trips_through_the_ledger() {
    let dir = scratch("l6");
    let log_path = dir.join("events.jsonl");
    let (_state_path, mut state) = population(&dir, "fleet", 1);
    let path = account_path(&dir);
    let mut opened = authority_record(&path, "acct-main");
    opened.header.monthly_limit = MicroUsd::new(1_000);
    opened.header.protected_reserve = MicroUsd::new(1_000);
    opened.save().expect("write the account");
    let mut account = Account::load(&path).expect("open the account");

    let mut log = EventLog::create(&log_path).expect("create the log");
    {
        let mut ledger = Ledger::new(&mut log);
        let route = &mut |_request: &LaunchRequest, _grant: &ReservationGrant| Ok(None);
        let mut budgeted = BudgetedLaunch::new(&mut account, MicroUsd::new(10), card(), route);
        let _ = tick_with_ledger(
            &mut state,
            &mut budgeted_launch(&mut budgeted),
            None,
            Some(&mut ledger),
        )
        .expect("the tick runs");
    }
    drop(log);

    let reopened = EventLog::open(&log_path).expect("the log reopens");
    let events: Vec<telos_agent::types::Event> = reopened.events().to_vec();
    drop(reopened);
    let fold = fold_ledger(&events);
    assert!(fold.malformed.is_empty(), "{:?}", fold.malformed);
    let refused = fold
        .blockers
        .iter()
        .find(|blocker| blocker.task == "t-00")
        .expect("the refusal is reconstructed from the log alone");
    match &refused.cause {
        BlockerCause::BudgetRefused(message) => {
            assert!(message.contains("with 0 spendable"), "{message}");
            assert!(message.contains("t-00"), "{message}");
        }
        other => panic!("the fold must read the named cause back: {other:?}"),
    }
    assert_eq!(fold.blockers.len(), 1, "one refusal is one blocker row");
    let _ = std::fs::remove_dir_all(&dir);
}
