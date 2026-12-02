//! INT-LC-T4: the open's resume-admission budget.
//!
//! A restart can leave more unacked claims than one open should admit. The
//! first `RESUME_ADMISSION_BUDGET` are admitted for authorization; the excess
//! is refused with `RESUME_ADMISSION_EXCEEDED_REASON`, stays visible in
//! `refused_resumes()` and `DaemonStatus::refused_resumes`, is never driven (it
//! cannot even be authorized in this open), and a later open re-classifies it.
//! Never a silent drop.
//!
//! The fixture is five claims, deliberately independent of the constant: the
//! negative control raises `RESUME_ADMISSION_BUDGET` above five so the overflow
//! cannot fire, and
//! `a_record_beyond_the_budget_refuses_the_excess_with_a_named_reason` MUST
//! then redden by name. A fixture derived from the constant would move with the
//! control and hide the refusal.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::eventlog::pending_claims;
use telos_agent::providers::mock::{MockProvider, MockStep};
use telos_agent::providers::{
    retry::ProviderError, ChatProvider, ModelRef, TurnRequest, TurnResponse,
};
use telos_agent::types::TurnInput;
use telos_core::clock::{ClockSource, ClockTriad, FakeClock};
use telos_runtime::daemon::{RESUME_ADMISSION_BUDGET, RESUME_ADMISSION_EXCEEDED_REASON};
use telos_runtime::{Daemon, ModeProfile};

/// The fixture: five unacked claims a dead process left behind. Five exceeds
/// the budget of three, so two are refused.
const FIXTURE_CLAIMS: usize = 5;
/// The fixture at the budget's declared value: three admitted, two refused.
const FIXTURE_ADMITTED: usize = 3;
const FIXTURE_REFUSED: usize = 2;

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-lct4-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&p).expect("create temp dir");
    Dir(p)
}

fn model() -> ModelRef {
    ModelRef {
        provider: "mock".into(),
        model: "recorded".into(),
    }
}

fn clock(mono: i64) -> Box<dyn ClockSource> {
    Box::new(FakeClock::new(ClockTriad::new(
        mono,
        mono,
        1_700_000_000_000,
    )))
}

fn reply(text: &str) -> MockStep {
    MockStep {
        sse: format!(
            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}}}}]}}\n\n\
             data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}]}}\n\n\
             data: [DONE]\n\n"
        ),
        fail_after_bytes: None,
        fail_code: None,
    }
}

/// A provider that answers from real recorded fixtures and counts the dials, so
/// an over-admitted claim shows up as a dial count, not only as an error.
struct Tripwire {
    inner: MockProvider,
    dials: usize,
}

impl Tripwire {
    fn new(text: &str) -> Self {
        Self::with_texts(&[text])
    }

    fn with_texts(texts: &[&str]) -> Self {
        Self {
            inner: MockProvider::new(texts.iter().map(|t| reply(t)).collect()),
            dials: 0,
        }
    }
}

impl ChatProvider for Tripwire {
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        self.dials += 1;
        self.inner.stream_turn(req)
    }
}

fn open(log: &Path, work: &Path, mono: i64) -> Daemon {
    Daemon::open_with_clock(
        ModeProfile::companion(),
        telos_agent::approvals::NamedMode::default(),
        log,
        work,
        model(),
        "ses_daemon",
        clock(mono),
    )
    .expect("open daemon")
}

/// A record a dead process left behind: `count` deliveries claimed, never
/// acked, plus their claim ids and inputs in claim order.
fn crashed_log_with(work: &Path, count: usize) -> (PathBuf, Vec<(String, TurnInput)>) {
    let log = work.join("events.jsonl");
    let mut first = open(&log, work, 0);
    for i in 0..count {
        assert!(
            first
                .deliver(&TurnInput::User {
                    text: format!("unfinished work {i}")
                })
                .expect("deliver"),
            "each delivery with a new ordinal and text is a new claim"
        );
    }
    let claims: Vec<(String, TurnInput)> = pending_claims(first.events())
        .into_iter()
        .map(|c| (c.claim_id, c.input))
        .collect();
    assert_eq!(claims.len(), count, "the fixture wrote every claim");
    drop(first);
    (log, claims)
}

fn ids(claims: &[(String, TurnInput)]) -> Vec<String> {
    claims.iter().map(|(id, _)| id.clone()).collect()
}

fn proposal_ids(proposals: &[telos_runtime::PendingResume]) -> Vec<String> {
    proposals.iter().map(|p| p.claim_id.clone()).collect()
}

/// THE BUDGET CASE. A record with five unacked claims: three admitted, the two
/// beyond the budget refused with the named reason and still visible.
#[test]
fn a_record_beyond_the_budget_refuses_the_excess_with_a_named_reason() {
    let d = dir("open");
    let (log, claims) = crashed_log_with(&d.0, FIXTURE_CLAIMS);
    let before = std::fs::read_to_string(&log).expect("read log");
    let second = open(&log, &d.0, 1_000);

    let refused = second.refused_resumes();
    assert_eq!(
        refused.len(),
        FIXTURE_REFUSED,
        "the claims beyond the open's admission budget are refused, not silently dropped"
    );
    assert_eq!(
        second.pending_resumes().len(),
        RESUME_ADMISSION_BUDGET,
        "pending_resumes reports the admitted count, bounded by the budget"
    );
    assert_eq!(second.pending_resumes().len(), FIXTURE_ADMITTED);
    assert_eq!(
        proposal_ids(second.pending_resumes()),
        ids(&claims[..FIXTURE_ADMITTED]),
        "the admitted claims are the first in claim order"
    );
    for (proposal, (claim_id, input)) in refused.iter().zip(&claims[FIXTURE_ADMITTED..]) {
        assert_eq!(proposal.claim_id, *claim_id);
        assert_eq!(proposal.input, *input, "a refused claim keeps its input");
        assert_eq!(
            proposal.author, None,
            "no author can be named in this open for a refused claim"
        );
        assert_eq!(proposal.reason, RESUME_ADMISSION_EXCEEDED_REASON);
    }

    let status = second.status();
    assert_eq!(status.pending_resumes, second.pending_resumes());
    assert_eq!(status.refused_resumes, second.refused_resumes());
    assert_eq!(
        status.pending_inbox, FIXTURE_CLAIMS,
        "the inbox reports the record; admission reports the bound"
    );
    assert_eq!(
        std::fs::read_to_string(&log).expect("read log"),
        before,
        "an open that classifies MUST NOT rewrite the record"
    );
}

/// The refusal is durable and visible before work starts: the read-only status
/// applies the same budget without mutating the record.
#[test]
fn the_status_reports_the_refusal_before_work_starts() {
    let d = dir("status");
    let (log, claims) = crashed_log_with(&d.0, FIXTURE_CLAIMS);
    let before = std::fs::read_to_string(&log).expect("read log");

    let status = telos_runtime::read_status(&log).expect("read status");
    assert_eq!(status.pending_inbox, FIXTURE_CLAIMS);
    assert_eq!(status.pending_resumes.len(), FIXTURE_ADMITTED);
    assert_eq!(status.refused_resumes.len(), FIXTURE_REFUSED);
    assert_eq!(
        proposal_ids(&status.refused_resumes),
        ids(&claims[FIXTURE_ADMITTED..]),
        "the refused excess is named with its claim ids"
    );
    for proposal in &status.refused_resumes {
        assert_eq!(proposal.reason, RESUME_ADMISSION_EXCEEDED_REASON);
    }
    assert_eq!(
        std::fs::read_to_string(&log).expect("read log"),
        before,
        "status MUST NOT mutate the record"
    );
}

/// The tick that declines the excess names it: refused ids in `refused`, the
/// admitted but unauthorized ids in `withheld`, zero dials, an unchanged log.
#[test]
fn the_tick_names_the_refused_excess_and_never_dials_it() {
    let d = dir("tick");
    let (log, claims) = crashed_log_with(&d.0, FIXTURE_CLAIMS);
    let mut second = open(&log, &d.0, 1_000);
    let before = std::fs::read_to_string(&log).expect("read log");

    let mut provider = Tripwire::new("dialed");
    let outcome = second.tick(&mut provider, 1_000).expect("tick");

    assert_eq!(
        provider.dials, 0,
        "a refused claim MUST NOT dial a provider"
    );
    assert_eq!(
        outcome.refused,
        ids(&claims[FIXTURE_ADMITTED..]),
        "the refusal is visible at the tick that declined it"
    );
    assert_eq!(
        outcome.withheld,
        ids(&claims[..FIXTURE_ADMITTED]),
        "the admitted claims await authors"
    );
    assert_eq!(
        std::fs::read_to_string(&log).expect("read log"),
        before,
        "a refused claim MUST NOT write to the log"
    );
    assert_eq!(
        second.refused_resumes().len(),
        FIXTURE_REFUSED,
        "a refused claim stays pending, never dropped"
    );

    // A second tick is equally inert: the refusal is the budget, not a one-shot
    // skip.
    let outcome = second.tick(&mut provider, 2_000).expect("a second tick");
    assert_eq!(provider.dials, 0, "still no dial on a later tick");
    assert_eq!(outcome.refused, ids(&claims[FIXTURE_ADMITTED..]));
}

/// A refused claim is not authorizable in this open, with the named reason —
/// distinct from the unknown-claim refusal.
#[test]
fn a_refused_claim_cannot_be_authorized() {
    let d = dir("authorize");
    let (log, claims) = crashed_log_with(&d.0, FIXTURE_CLAIMS);
    let mut second = open(&log, &d.0, 1_000);

    for (claim_id, _) in &claims[..FIXTURE_ADMITTED] {
        second
            .authorize_resume(claim_id, "owner:telos-runtime resume")
            .expect("an admitted claim is authorizable");
    }
    let err = second
        .authorize_resume(&claims[FIXTURE_ADMITTED].0, "owner:telos-runtime resume")
        .expect_err("a refused claim is not authorizable in this open");
    let text = format!("{err:#}");
    assert!(
        text.contains("refused admission"),
        "the refusal names admission: {text}"
    );
    assert!(
        text.contains(RESUME_ADMISSION_EXCEEDED_REASON),
        "the refusal carries the named reason: {text}"
    );
    assert_eq!(second.refused_resumes()[0].author, None);

    let err = second
        .authorize_resume("claim-that-was-never-recovered", "owner")
        .expect_err("an unknown claim stays unknown");
    assert!(format!("{err:#}").contains("no pending resume"), "{err:#}");
}

/// The excess waits for a later open: the admitted claims drive and settle
/// (exactly once), the refused claims are never driven by this open, and the
/// next open re-classifies the survivors as admitted.
#[test]
fn the_excess_waits_for_a_later_open() {
    let d = dir("later");
    let (log, claims) = crashed_log_with(&d.0, FIXTURE_CLAIMS);
    let mut second = open(&log, &d.0, 1_000);
    for (claim_id, _) in &claims[..FIXTURE_ADMITTED] {
        second
            .authorize_resume(claim_id, "owner:telos-runtime resume")
            .expect("authorize");
    }

    let mut provider = Tripwire::with_texts(&["a", "b", "c"]);
    let outcome = second.tick(&mut provider, 1_000).expect("tick");
    assert_eq!(
        provider.dials, FIXTURE_ADMITTED,
        "exactly the admitted claims drive"
    );
    assert!(outcome.withheld.is_empty());
    assert_eq!(
        outcome.refused,
        ids(&claims[FIXTURE_ADMITTED..]),
        "the refused claims are still refused after the admitted ones settle"
    );

    // The refused claims are never driven by the same open.
    let outcome = second.tick(&mut provider, 2_000).expect("a second tick");
    assert_eq!(provider.dials, FIXTURE_ADMITTED);
    assert_eq!(outcome.refused, ids(&claims[FIXTURE_ADMITTED..]));
    assert_eq!(second.refused_resumes().len(), FIXTURE_REFUSED);
    drop(second);

    // The later open re-classifies: the two survivors are admitted now.
    let mut third = open(&log, &d.0, 3_000);
    assert_eq!(
        proposal_ids(third.pending_resumes()),
        ids(&claims[FIXTURE_ADMITTED..]),
        "the later open admits what the budget refused"
    );
    assert!(
        third.refused_resumes().is_empty(),
        "nothing is left beyond the budget"
    );
    for claim_id in proposal_ids(third.pending_resumes()) {
        third
            .authorize_resume(&claim_id, "owner:telos-runtime resume")
            .expect("admitted in the later open");
    }
    let mut provider = Tripwire::with_texts(&["d", "e"]);
    let outcome = third.tick(&mut provider, 3_000).expect("tick");
    assert_eq!(
        provider.dials, FIXTURE_REFUSED,
        "the re-classified claims drive"
    );
    assert!(outcome.withheld.is_empty());
    assert!(outcome.refused.is_empty());
    assert!(
        pending_claims(third.events()).is_empty(),
        "the record converges once every claim was admitted by some open"
    );
}

/// The budget bounds recovered claims, not deliveries: a live delivery this
/// process writes still drains, while the refused excess stays refused.
#[test]
fn a_live_delivery_drains_even_when_the_open_is_over_budget() {
    let d = dir("live");
    let (log, claims) = crashed_log_with(&d.0, FIXTURE_CLAIMS);
    let mut second = open(&log, &d.0, 1_000);

    assert!(
        second
            .deliver(&TurnInput::User {
                text: "live work".into()
            })
            .expect("deliver"),
        "a live delivery at a moved ordinal is a new claim"
    );
    let mut provider = Tripwire::new("live");
    let outcome = second.tick(&mut provider, 1_000).expect("tick");

    assert_eq!(
        provider.dials, 1,
        "the live delivery drives; the budget bounds recovered claims, not deliveries"
    );
    assert_eq!(
        outcome.refused,
        ids(&claims[FIXTURE_ADMITTED..]),
        "the excess is still refused"
    );
    assert_eq!(
        outcome.withheld.len(),
        FIXTURE_ADMITTED,
        "the admitted claims still await authors"
    );
    assert_eq!(
        second.refused_resumes().len(),
        FIXTURE_REFUSED,
        "the live drain admitted nothing beyond the budget"
    );
}
