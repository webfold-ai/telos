//! G5-T3 — a model switch a surface admits goes through the ONE seam.
//!
//! `parity.md` §4 G5-T3 wants a `:model` plate "priced through the same
//! `BreakPricer` the CLI uses, refused during eval". This binary is the
//! admission half and nothing else: it proves that
//! [`telos_agent::seam::admit_recorded_switch`] and the `TurnInput::ModelSwitch`
//! route are one admission, that `old` is the **record's** model for the role and
//! never the caller's, that the price is the CLI's `RegistryPricer` output, that
//! the evaluation freeze refuses a policy switch while a critic switch passes,
//! and that a refused switch closes its turn.
//!
//! It owns no render path. The admitted `model_switch` event is exactly the row
//! `SessionView::tail_follow` folds (G5-T2: `Entry::ModelSwitch` +
//! `render::switch_line`), so one case asserts the payload off the written JSONL
//! the bytes a surface reads — and nothing here writes a `view.notice`.
//!
//! # Why the cases are split the way they are
//!
//! The eval job is process-global state ([`telos_agent::model_switch::EvalGuard`]),
//! so ONE test in this binary touches it, and no other test may admit a **policy**
//! switch — a `Guarded`-style freeze would otherwise reach into their threads and
//! fail them for the wrong reason. Every case below therefore uses the `critic`
//! role, which the freeze is policy-only about, and the policy role appears only
//! in [`the_route_admits_unfrozen_refuses_frozen_and_always_closes_its_turn`]
//! (the same discipline as `w25_eval_freeze.rs`).

use std::path::PathBuf;

use telos_agent::eventlog::EventLog;
use telos_agent::model_loop::{run_session, LoopLimits, RunConfig};
use telos_agent::model_switch::{self, EvalGuard, POLICY_ROLE};
use telos_agent::providers::{
    retry::ProviderError, ChatProvider, ModelRef, TurnRequest, TurnResponse,
};
use telos_agent::seam::{self, SwitchRefusal};
use telos_agent::types::{
    AgentError, ApprovalMode, Event, EventKind, Host, ToolCall, ToolResult, ToolSpec, Toolset,
    TurnFinish, TurnInput,
};
use telos_agent::SessionHost;

/// The seeded session's base model. `SessionHost::open` writes it into the
/// `session_started` row, which is the provenance every admitted switch reads
/// `old` from.
const BASE: &str = "mock/recorded";
/// A non-policy role, so a case below never meets the freeze no matter when the
/// one `EvalGuard` case is running.
const ROLE: &str = "critic";
/// Two distinct switch targets: `old == new` is not a break and would be admitted
/// unpriced, so a two-switch chain needs two targets.
const FIRST: &str = "deepseek/deepseek-reasoner";
const SECOND: &str = "openai/gpt-5-mini";
/// The tables' own `rate_version`, which each event must carry through verbatim.
const RATE_VERSION: &str = "g5t3-fixture-v1";
/// Micro-USD per 1M cache-write / cache-read tokens. Local rates chosen for exact
/// integer arithmetic at the break suffix size; not vendor claims.
const CACHE_WRITE_PER_1M: i64 = 140_000;
const CACHE_READ_PER_1M: i64 = 14_000;
/// `model_switch::DEFAULT_BREAK_SUFFIX_TOKENS`, restated so the expected price
/// is derived by the test rather than read from the code under test.
const BREAK_SUFFIX_TOKENS: u64 = 1_000;
/// `telos_core::stats::rates::RATE_UNIT_TOKENS`: rate tables quote micro-USD
/// per 1M tokens.
const RATE_UNIT_TOKENS: i128 = 1_000_000;

/// `telos_core::stats::rates::round_div`: half away from zero in `i128`, then
/// narrowed to `i64`. Mirrored, not called, so a change to the engine's rounding
/// shows up here as a difference rather than being assumed.
fn round_div(num: i128, den: i128) -> i64 {
    debug_assert!(den > 0);
    let neg = num < 0;
    let n = num.unsigned_abs();
    let d = den as u128;
    let q = (n + d / 2) / d;
    let signed = if neg {
        i128::try_from(q).unwrap().wrapping_neg()
    } else {
        i128::try_from(q).unwrap()
    };
    i64::try_from(signed).unwrap()
}

/// `cost_write` over a fixture table at the break suffix size.
fn expected_write_micro_usd() -> i64 {
    round_div(
        i128::from(BREAK_SUFFIX_TOKENS) * i128::from(CACHE_WRITE_PER_1M),
        RATE_UNIT_TOKENS,
    )
}

/// `cost_read` over a fixture table at the break suffix size.
fn expected_read_micro_usd() -> i64 {
    round_div(
        i128::from(BREAK_SUFFIX_TOKENS) * i128::from(CACHE_READ_PER_1M),
        RATE_UNIT_TOKENS,
    )
}

/// The labelled counterfactual the event must carry: `write − read`, never a
/// bare number read back off the code under test.
fn expected_break_micro_usd() -> i64 {
    expected_write_micro_usd() - expected_read_micro_usd()
}

/// One temp root per case, removed on drop — the same `std::env::temp_dir()`
/// convention every other `telos-agent` fixture uses.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("intent-w25surface-{tag}-{n}"));
        std::fs::create_dir_all(&path).expect("temp root");
        Temp(path)
    }

    fn work(&self) -> PathBuf {
        self.0.join("work")
    }

    fn events(&self) -> PathBuf {
        self.work().join("events.jsonl")
    }

    fn one_table(&self, provider: &str, model: &str, body: &str) {
        let dir = self.0.join("rates").join(provider);
        std::fs::create_dir_all(&dir).expect("rate dir");
        std::fs::write(dir.join(format!("{model}.json")), body).expect("rate table");
    }

    /// A rate-table directory holding one table per model that can appear as
    /// `old`: `rates/<provider>/<model>.json` (`RateRegistry::load_dir` takes the
    /// provider from the parent directory and the model from the file stem).
    fn rates(&self) -> PathBuf {
        let table = format!(
            "{{\n  \"version\": \"{RATE_VERSION}\",\n  \"currency\": \"USD\",\n  \
             \"input\": 140000,\n  \"output\": 280000,\n  \"reasoning\": 280000,\n  \
             \"cache_read\": {CACHE_READ_PER_1M},\n  \"cache_write\": {CACHE_WRITE_PER_1M},\n  \
             \"tiers\": [],\n  \"effective_from\": \"2026-10-02\"\n}}\n"
        );
        for (provider, model) in [
            ("mock", "recorded"),
            ("deepseek", "deepseek-reasoner"),
            ("openai", "gpt-5-mini"),
        ] {
            self.one_table(provider, model, &table);
        }
        self.0.join("rates")
    }

    /// A rate-table directory whose one table is unparseable: the refusal
    /// direction of a broken rate set.
    fn broken_rates(&self) -> PathBuf {
        self.one_table("mock", "recorded", "{ this is not a rate table ");
        self.0.join("rates")
    }

    /// A rate-table directory that exists and holds no table at all: the registry
    /// is empty, so every break is **unpriced** (never zero-priced).
    fn empty_rates(&self) -> PathBuf {
        let dir = self.0.join("norates");
        std::fs::create_dir_all(&dir).expect("empty rate dir");
        dir
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `SessionHost` on `temp`'s work dir, seeded with the `session_started` row
/// every admitted switch reads `old` from.
fn host_in(temp: &Temp) -> SessionHost {
    std::fs::create_dir_all(temp.work()).expect("work dir");
    SessionHost::open(
        &temp.events(),
        &temp.work(),
        BASE,
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "ses-g5t3",
        None,
    )
    .expect("open session host")
}

/// Every `model_switch` on the host's record.
fn switches(host: &SessionHost) -> Vec<model_switch::ModelSwitchEvent> {
    host.events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ModelSwitch(m) => Some(m.clone()),
            _ => None,
        })
        .collect()
}

fn config() -> RunConfig {
    RunConfig {
        model: ModelRef::parse(BASE).expect("valid base ref"),
        system_prompt: None,
    }
}

/// A provider that records the model of every request. A switch turn MUST NOT
/// dial it: the arm returns before any request.
#[derive(Default)]
struct RecordingProvider {
    requested: Vec<String>,
}

impl ChatProvider for RecordingProvider {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.requested
            .push(format!("{}/{}", req.model.provider, req.model.model));
        Ok(TurnResponse {
            content: "ok".into(),
            ..TurnResponse::default()
        })
    }
}

/// Every `turn_started` turn number with no `turn_finished` after it.
///
/// The TUI's `steerable` IS this emptiness: `FoldState::turn_open` is set by
/// `turn_started` and cleared only by `turn_finished`/`session_finished`, and
/// `LiveDriver::drain_inbox` admits nothing while it holds. A record with an
/// unterminated turn therefore refuses every later prompt.
fn open_turns(host: &SessionHost) -> Vec<u64> {
    let mut started: Vec<u64> = Vec::new();
    let mut closed: Vec<u64> = Vec::new();
    for event in host.events() {
        match &event.kind {
            EventKind::TurnStarted(t) => started.push(t.turn),
            EventKind::TurnFinished(t) => closed.push(t.turn),
            _ => {}
        }
    }
    started
        .into_iter()
        .filter(|t| !closed.contains(t))
        .collect()
}

// ═══════════════════════════════════════════
// The admission
// ═══════════════════════════════════════════

/// The row's acceptance: an admitted switch is one `model_switch` on the
/// record, carrying the record's `old`, the role, the reason and the CLI's
/// price — and nothing else is appended.
///
/// `old` is provenance, not a caller assertion: the second switch names a
/// `configured` model that contradicts the record, and the record wins.
///
/// Mutation that MUST redden it: reading `current` from `configured` instead of
/// from `host.events()`, or appending the event without the price.
#[test]
fn an_admitted_switch_is_one_recorded_event_with_the_records_old_and_the_clis_price() {
    let temp = Temp::new("admitted");
    let rates = temp.rates();
    let mut host = host_in(&temp);

    let first = seam::admit_recorded_switch(
        &mut host,
        ROLE,
        FIRST,
        "operator plate row",
        BASE,
        Some(&rates),
    )
    .expect("a critic switch is never frozen");
    let second = seam::admit_recorded_switch(
        &mut host,
        ROLE,
        SECOND,
        "operator plate row",
        // Contradicts the record's critic model (`FIRST`). It MUST NOT reach the
        // event: `old` is read off the log, never asserted by the caller.
        "mock/stale",
        Some(&rates),
    )
    .expect("the second critic switch is admitted");

    assert_eq!(
        first.old, BASE,
        "`old` is the role's configured first model"
    );
    assert_eq!(first.new, FIRST);
    assert_eq!(first.role, ROLE);
    assert_eq!(first.reason, "operator plate row");
    assert_eq!(
        second.old, FIRST,
        "`old` is the record's model for the role, never the caller's"
    );
    assert_eq!(second.new, SECOND);

    for event in [&first, &second] {
        let price = event.price.as_ref().expect("a table prices the break");
        assert_eq!(price.suffix_tokens, BREAK_SUFFIX_TOKENS);
        assert_eq!(price.write_micro_usd, expected_write_micro_usd());
        assert_eq!(price.read_micro_usd, expected_read_micro_usd());
        assert_eq!(price.micro_usd(), expected_break_micro_usd());
        assert_eq!(
            price.rate_version, RATE_VERSION,
            "the vendor table's own version, not a local label"
        );
        assert_eq!(event.price_micro_usd(), Some(expected_break_micro_usd()));
    }

    assert_eq!(
        switches(&host),
        vec![first.clone(), second.clone()],
        "one event per admission, in order, and the record carries what was returned"
    );
    assert_eq!(
        model_switch::current_model_for_role(host.events(), ROLE).as_deref(),
        Some(SECOND)
    );
    assert_eq!(
        model_switch::current_model_for_role(host.events(), POLICY_ROLE).as_deref(),
        Some(BASE),
        "`session_started.model` is the policy baseline: a critic switch never moves it"
    );
}

/// The record reaches the surface as the written log: the admitted event is
/// byte-identical after a JSONL round-trip, so the fold G5-T2 owns reads exactly
/// these five fields. This is the handoff assertion — a surface parses
/// `runs/**/events.jsonl`, not an in-memory host.
#[test]
fn the_admitted_event_survives_the_written_log_the_surface_reads() {
    let temp = Temp::new("jsonl");
    let rates = temp.rates();
    let mut host = host_in(&temp);
    seam::admit_recorded_switch(
        &mut host,
        ROLE,
        FIRST,
        "operator plate row",
        BASE,
        Some(&rates),
    )
    .expect("admitted");

    let reread = EventLog::open(&temp.events()).expect("the written log reopens");
    let folded = reread
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::ModelSwitch(m) => Some(m.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(folded.len(), 1, "one switch on the written log");
    let m = &folded[0];
    // The five fields `SessionView`'s `EventKind::ModelSwitch` arm reads.
    assert_eq!(m.old, BASE);
    assert_eq!(m.new, FIRST);
    assert_eq!(m.role, ROLE);
    assert_eq!(m.reason, "operator plate row");
    assert_eq!(m.price_micro_usd(), Some(expected_break_micro_usd()));
}

/// Unknown ≠ zero, and unknown ≠ absent: a named directory holding no table
/// admits the switch UNPRICED (`price: None`), never at a zero price. A surface
/// renders `—` for a price that was not measured.
#[test]
fn an_unmeasured_break_is_admitted_unpriced_and_never_at_zero() {
    let temp = Temp::new("unpriced");
    let rates = temp.empty_rates();
    let mut host = host_in(&temp);

    let event = seam::admit_recorded_switch(
        &mut host,
        ROLE,
        FIRST,
        "operator plate row",
        BASE,
        Some(&rates),
    )
    .expect("an unpriceable break still admits the switch");

    assert_eq!(event.price, None, "no table is no price, not a zero price");
    assert_eq!(event.price_micro_usd(), None);
    assert_ne!(event.price_micro_usd(), Some(0));
    assert_eq!(
        switches(&host).len(),
        1,
        "the switch itself is still recorded"
    );
}

/// A broken rate set is an error the operator must see, never a silently empty
/// registry — so the switch is refused and NOTHING is appended.
#[test]
fn a_broken_rate_table_directory_refuses_the_switch_and_writes_nothing() {
    let temp = Temp::new("broken");
    let rates = temp.broken_rates();
    let mut host = host_in(&temp);
    let before = host.events().len();

    let refusal = seam::admit_recorded_switch(
        &mut host,
        ROLE,
        FIRST,
        "operator plate row",
        BASE,
        Some(&rates),
    )
    .expect_err("an unreadable rate set is an error");

    assert!(
        matches!(refusal, SwitchRefusal::Rates(_)),
        "{refusal:?} names the rate tables"
    );
    assert!(
        refusal.to_string().contains("rate tables"),
        "the refusal names what failed: {refusal}"
    );
    assert_eq!(
        host.events().len(),
        before,
        "a refused switch appends nothing"
    );
    assert!(switches(&host).is_empty());
}

/// An unknown role is refused as an unknown role, BEFORE the record is read, so
/// the message carries the finite role list rather than a provenance complaint.
#[test]
fn an_unknown_role_is_refused_by_name_and_writes_nothing() {
    let temp = Temp::new("unknownrole");
    let rates = temp.rates();
    let mut host = host_in(&temp);

    let refusal = seam::admit_recorded_switch(
        &mut host,
        "not-a-role",
        FIRST,
        "operator plate row",
        BASE,
        Some(&rates),
    )
    .expect_err("an unknown role is refused");

    let SwitchRefusal::Switch(inner) = &refusal else {
        panic!("{refusal:?} is the seam's own typed refusal");
    };
    assert!(
        matches!(inner, model_switch::SwitchError::UnknownRole(_)),
        "{inner:?}"
    );
    assert!(
        inner.to_string().contains("critic"),
        "the refusal carries the known list: {inner}"
    );
    assert!(switches(&host).is_empty());
}

/// The dangling-record rule: `current_model_for_role` folds a `model_switch`, so
/// a log whose ONLY model row is a switch would otherwise be switched from. This
/// needs a host with no `session_started` — `SessionHost::open` always writes one
/// which is exactly the corrupt or hand-edited record the rule names (and what
/// the registered control `ctrl-w25-dangling-switch` guards on the CLI side).
#[test]
fn a_record_with_no_session_started_refuses_the_switch_and_writes_nothing() {
    let mut host = DanglingHost::new();
    let before = host.events().len();

    let refusal =
        seam::admit_recorded_switch(&mut host, ROLE, FIRST, "operator plate row", BASE, None)
            .expect_err("a record with no session to switch from is refused");

    assert!(
        matches!(refusal, SwitchRefusal::NoSessionStart),
        "{refusal:?}"
    );
    assert!(
        refusal.to_string().contains("session_started"),
        "the refusal names the missing row: {refusal}"
    );
    assert_eq!(
        host.events().len(),
        before,
        "a refused switch appends nothing"
    );
    assert_eq!(
        model_switch::current_model_for_role(&host.events, ROLE).as_deref(),
        Some("mock/dangling"),
        "the dangling switch still folds, which is exactly why this refuses"
    );
}

/// A host whose record has a `model_switch` and no `session_started`. In memory,
/// because `SessionHost::open` always writes the session row.
struct DanglingHost {
    events: Vec<Event>,
}

impl DanglingHost {
    fn new() -> Self {
        let mut host = Self { events: Vec::new() };
        host.append(EventKind::ModelSwitch(model_switch::ModelSwitchEvent {
            old: "mock/previous".into(),
            new: "mock/dangling".into(),
            reason: "hand-edited".into(),
            role: ROLE.into(),
            price: None,
        }))
        .expect("seed the dangling switch");
        host
    }
}

impl Host for DanglingHost {
    fn approval_mode(&self) -> ApprovalMode {
        ApprovalMode::Sovereign
    }
    fn toolset(&self) -> Toolset {
        Toolset::Coding
    }
    fn tool_specs(&self) -> &[ToolSpec] {
        &[]
    }
    fn cancelled(&self) -> bool {
        false
    }
    fn append(&mut self, kind: EventKind) -> Result<Event, AgentError> {
        let event = Event::new(self.events.len() as u64, kind);
        self.events.push(event.clone());
        Ok(event)
    }
    fn execute(&mut self, call: &ToolCall) -> ToolResult {
        ToolResult::denied(&call.call_id, "no executor in this host")
    }
    fn events(&self) -> &[Event] {
        &self.events
    }
}

/// The seam's surface entry and its primitive are ONE admission: a host that
/// reaches [`seam::admit_model_switch`] directly (the CLI does, spelling out
/// `current` and the pricer) and one that reaches
/// [`seam::admit_recorded_switch`] (a surface does) append the SAME event for the
/// same switch.
#[test]
fn the_surface_entry_and_the_primitive_are_one_admission() {
    let direct = Temp::new("primitive");
    let via_surface = Temp::new("surface");
    let direct_rates = direct.rates();
    let surface_rates = via_surface.rates();

    // The primitive, spelled exactly as `telos-runtime model switch` spells it:
    // `current` the caller read off the record, the role's `SwitchCtx`, the
    // CLI's `--rates` pricer.
    let mut direct_host = host_in(&direct);
    let pricer = model_switch::RegistryPricer::from_rates_dir(Some(&direct_rates))
        .expect("the fixture rate set loads");
    let via_primitive = seam::admit_model_switch(
        &mut direct_host,
        BASE,
        FIRST,
        &model_switch::SwitchCtx::new(ROLE, "operator plate row"),
        &pricer,
    )
    .expect("the primitive admits the switch");

    let mut surface_host = host_in(&via_surface);
    let via_entry = seam::admit_recorded_switch(
        &mut surface_host,
        ROLE,
        FIRST,
        "operator plate row",
        BASE,
        Some(&surface_rates),
    )
    .expect("the surface entry admits the same switch");

    assert_eq!(
        via_entry, via_primitive,
        "one admission: both entries produce the same event from the same record"
    );
    assert_eq!(switches(&direct_host), vec![via_primitive]);
    assert_eq!(switches(&surface_host), vec![via_entry]);
}

// ═══════════════════════════════════════════
// The route, and the one process-global case
// ═══════════════════════════════════════════

/// The route a surface actually reaches, and the freeze — ONE test, because the
/// eval job is process-global state and the policy role is what it freezes.
///
/// 1. With no job active the route admits the switch through the seam, dials no
///    model, takes `old` from the record (not from `RunConfig::model`), and
///    closes its turn.
/// 2. While the job is active the seam refuses a **policy** switch from a
///    surface, names the job, and appends nothing.
/// 3. The route's refusal closes its turn. Before this task the arm propagated
///    the refusal with `?` and never reached `finish`, leaving `turn_started`
///    with no `turn_finished` — the fold's `turn_open`, and so its `steerable`,
///    and so `LiveDriver::drain_inbox`'s quiescence gate, stayed held for the life
///    of the session and refused every later prompt.
/// 4. The freeze is policy-only: a critic switch is admitted while the job runs,
///    and dropping the guard releases the policy model.
#[test]
fn the_route_admits_unfrozen_refuses_frozen_and_always_closes_its_turn() {
    let temp = Temp::new("route");
    let mut host = host_in(&temp);
    let mut provider = RecordingProvider::default();

    assert!(
        model_switch::active_eval_job().is_none(),
        "the process-owned state starts clear"
    );

    // 1. Unfrozen: admitted, no model call, `old` from the record, turn closed.
    let result = run_session(
        &mut host,
        &mut provider,
        TurnInput::ModelSwitch {
            model: FIRST.into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect("an unfrozen policy switch is admitted through the route");
    assert_eq!(
        result.outcome,
        telos_agent::types::SessionOutcome::Complete
    );
    assert!(
        provider.requested.is_empty(),
        "a switch turn dials no model: {:?}",
        provider.requested
    );
    let recorded = switches(&host);
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].role, POLICY_ROLE);
    assert_eq!(recorded[0].new, FIRST);
    assert_eq!(
        model_switch::current_model_for_role(host.events(), POLICY_ROLE).as_deref(),
        Some(FIRST),
        "the NEXT request consumes the recorded policy switch"
    );
    assert!(
        host.events().iter().any(|e| matches!(
            &e.kind,
            EventKind::TurnFinished(t) if t.reason == TurnFinish::Complete
        )),
        "an admitted switch is a complete turn, not an error"
    );
    assert_eq!(open_turns(&host), Vec::<u64>::new());

    // 2. Frozen: the seam refuses a policy switch from a surface.
    let job = EvalGuard::begin("eval-g5t3").expect("no job is active");
    let refusal = seam::admit_recorded_switch(
        &mut host,
        POLICY_ROLE,
        SECOND,
        "operator plate row",
        BASE,
        None,
    )
    .expect_err("a frozen policy model MUST refuse the switch");
    assert!(
        matches!(refusal, SwitchRefusal::Switch(_)),
        "{refusal:?} is the seam's own refusal"
    );
    assert!(
        refusal.to_string().contains("eval-g5t3"),
        "the refusal names the job: {refusal}"
    );
    assert_eq!(switches(&host).len(), 1, "a refused switch appends nothing");

    // 3. The route's refusal must close the turn.
    let routed = run_session(
        &mut host,
        &mut provider,
        TurnInput::ModelSwitch {
            model: SECOND.into(),
        },
        &config(),
        &LoopLimits::default(),
    )
    .expect_err("the frozen policy model refuses through the route too");
    assert!(
        routed.to_string().contains("eval-g5t3"),
        "the routed refusal names the job: {routed}"
    );
    assert!(provider.requested.is_empty(), "no request while frozen");
    assert_eq!(switches(&host).len(), 1, "still nothing recorded");
    assert!(
        host.events().iter().any(|e| matches!(
            &e.kind,
            EventKind::TurnFinished(t) if t.reason == TurnFinish::Error
        )),
        "a REFUSED switch closes its turn"
    );
    assert_eq!(
        open_turns(&host),
        Vec::<u64>::new(),
        "no turn is left open, so admission is not wedged behind it"
    );

    // 4. The freeze is policy-only, and the guard releases the policy model.
    let critic =
        seam::admit_recorded_switch(&mut host, ROLE, SECOND, "operator plate row", FIRST, None)
            .expect("a critic switch is not frozen");
    assert_eq!(critic.role, ROLE);
    assert_eq!(
        model_switch::current_model_for_role(host.events(), POLICY_ROLE).as_deref(),
        Some(FIRST),
        "the critic switch did not move the policy model"
    );

    drop(job);
    assert!(model_switch::active_eval_job().is_none());
    let after = seam::admit_recorded_switch(
        &mut host,
        POLICY_ROLE,
        SECOND,
        "operator plate row",
        BASE,
        None,
    )
    .expect("an unfrozen policy switch is admitted");
    assert_eq!(
        model_switch::current_model_for_role(host.events(), POLICY_ROLE).as_deref(),
        Some(after.new.as_str()),
        "and it is the record's model, not the caller's `configured`"
    );
}
