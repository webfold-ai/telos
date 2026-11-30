//! INT-LC-T1: recovery is fold-and-classify, never a dial.
//!
//! A daemon re-opened after a death inherits the claims the dead process left
//! unacked. Those are proposals, not turns: each surfaces in
//! `PendingResume` with `author: None`, and the tick withholds it — no provider
//! dial, no turn, no log row — until a caller names an author for its claim id.
//! A claim this process delivered is the delivering action's own record and
//! drains as before.
//!
//! The negative control is restoring the unconditional `run_input` drive of a
//! recovered claim in `daemon.rs`. `recovery_never_dials_a_provider_before_an_author`
//! MUST then red on its first assertion (`dials == 0`), by name.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::eventlog::pending_claims;
use telos_agent::providers::mock::{MockProvider, MockStep};
use telos_agent::providers::{
    retry::ProviderError, ChatProvider, ModelRef, TurnRequest, TurnResponse,
};
use telos_agent::types::{Event, EventKind, InboxClaimed, TurnInput};
use telos_core::clock::{ClockSource, ClockTriad, FakeClock};
use telos_runtime::{Daemon, ModeProfile, RECOVERED_CLAIM_REASON};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-lct1-{label}-{}-{n}", std::process::id()));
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

/// A provider that answers every turn from a real recorded fixture and counts
/// the dials. A dial is therefore observable as a count AND as a row in the
/// log, rather than only as a provider error, so a control that restores the
/// drive fails on an assertion that names the dial.
struct Tripwire {
    inner: MockProvider,
    dials: usize,
}

impl Tripwire {
    fn new(text: &str) -> Self {
        Self {
            inner: MockProvider::new(vec![reply(text)]),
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

/// A log a dead process left behind: one delivery claimed, never acked. The
/// claim is the write-ahead row; the `TurnStarted` that acks it never lands.
fn crashed_log(work: &Path) -> (PathBuf, String) {
    let log = work.join("events.jsonl");
    let mut first = open(&log, work, 0);
    first
        .deliver(&TurnInput::User {
            text: "unfinished work".into(),
        })
        .expect("deliver");
    let claim_id = pending_claims(first.events())[0].claim_id.clone();
    drop(first);
    (log, claim_id)
}

fn assistant_texts(daemon: &Daemon) -> Vec<String> {
    daemon
        .events()
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::AssistantMessage(m) => Some(m.content.clone()),
            _ => None,
        })
        .collect()
}

/// The refusal an open returns, as text. `Daemon` is not `Debug`, so the two
/// refusal cases below cannot use `expect_err`.
fn open_refusal(log: &Path, work: &Path, mono: i64, session: &str) -> String {
    match Daemon::open_with_clock(
        ModeProfile::companion(),
        telos_agent::approvals::NamedMode::default(),
        log,
        work,
        model(),
        session,
        clock(mono),
    ) {
        Ok(_) => panic!("the open MUST be refused"),
        Err(e) => format!("{e:#}"),
    }
}

/// A recovered claim is classified as a proposal and carries no author.
#[test]
fn a_recovered_claim_is_a_proposal_with_no_author() {
    let d = dir("proposal");
    let (log, claim_id) = crashed_log(&d.0);
    let second = open(&log, &d.0, 1_000);

    let proposals = second.pending_resumes();
    assert_eq!(proposals.len(), 1, "one unacked claim is one proposal");
    assert_eq!(proposals[0].claim_id, claim_id);
    assert_eq!(
        proposals[0].input,
        TurnInput::User {
            text: "unfinished work".into()
        }
    );
    assert_eq!(
        proposals[0].author, None,
        "a recovered claim awaits an author"
    );
    assert_eq!(proposals[0].reason, RECOVERED_CLAIM_REASON);
    assert_eq!(
        second.status().pending_resumes,
        second.pending_resumes(),
        "the status surface reports the same proposals"
    );
    assert_eq!(second.status().pending_inbox, 1);
}

/// THE NO-DIAL CASE. The tick withholds the recovered claim: zero dials, no turn
/// row, a byte-identical log, the claim still pending, and the refusal named in
/// the outcome.
#[test]
fn recovery_never_dials_a_provider_before_an_author() {
    let d = dir("no-dial");
    let (log, claim_id) = crashed_log(&d.0);
    let mut second = open(&log, &d.0, 1_000);
    let before = std::fs::read_to_string(&log).expect("read log");

    let mut provider = Tripwire::new("dialed");
    let outcome = second
        .tick(&mut provider, 1_000)
        .expect("a tick with a withheld claim");

    assert_eq!(
        provider.dials, 0,
        "a recovered claim MUST NOT dial a provider before an author names it"
    );
    assert_eq!(
        outcome.withheld,
        vec![claim_id.clone()],
        "the withheld claim is named in the outcome"
    );
    assert!(outcome.completed.is_empty(), "no job settled");
    assert!(outcome.admitted.is_empty(), "nothing was admitted");
    assert!(
        assistant_texts(&second).is_empty(),
        "no assistant turn was written: {:?}",
        assistant_texts(&second)
    );
    assert_eq!(
        std::fs::read_to_string(&log).expect("read log"),
        before,
        "a withheld claim MUST NOT write to the log"
    );
    assert_eq!(
        second.pending_resumes().len(),
        1,
        "a withheld claim stays pending, never dropped"
    );
    assert_eq!(second.pending_resumes()[0].author, None);

    // A second tick is equally inert: the decision is the missing author, not a
    // one-shot skip.
    let outcome = second.tick(&mut provider, 2_000).expect("a second tick");
    assert_eq!(provider.dials, 0, "still no dial on a later tick");
    assert_eq!(outcome.withheld, vec![claim_id]);
}

/// HALF 2: naming an author authorizes exactly one drive, and the proposal is
/// then settled rather than re-proposed.
#[test]
fn an_authorized_recovered_claim_is_driven_once() {
    let d = dir("authorized");
    let (log, claim_id) = crashed_log(&d.0);
    let mut second = open(&log, &d.0, 1_000);

    second
        .authorize_resume(&claim_id, "owner:telos-runtime resume --authorize")
        .expect("authorize");
    assert_eq!(
        second.pending_resumes()[0].author.as_deref(),
        Some("owner:telos-runtime resume --authorize")
    );

    let mut provider = Tripwire::new("resumed");
    let outcome = second.tick(&mut provider, 1_000).expect("tick");
    assert_eq!(provider.dials, 1, "an authorized claim drives one turn");
    assert!(
        outcome.withheld.is_empty(),
        "nothing is withheld once authorized"
    );
    assert_eq!(
        assistant_texts(&second),
        vec!["resumed".to_string()],
        "the authorized turn is in the log"
    );
    assert!(
        second.pending_resumes().is_empty(),
        "a driven claim is settled, not left as a proposal"
    );
    assert!(
        pending_claims(second.events()).is_empty(),
        "the loop's `TurnStarted` acked the claim"
    );

    // Exactly once: the ack is durable, so a later tick re-drives nothing.
    second.tick(&mut provider, 2_000).expect("a later tick");
    assert_eq!(provider.dials, 1, "an acked claim is never re-driven");
}

/// An authorization must name an author, and only a recovered claim can carry
/// one.
#[test]
fn a_resume_authorization_must_name_an_author() {
    let d = dir("author");
    let (log, claim_id) = crashed_log(&d.0);
    let mut second = open(&log, &d.0, 1_000);

    let err = second
        .authorize_resume(&claim_id, "   ")
        .expect_err("a blank author is not an author");
    assert!(
        format!("{err:#}").contains("MUST name an author"),
        "{err:#}"
    );
    assert_eq!(second.pending_resumes()[0].author, None);

    let err = second
        .authorize_resume("claim-that-was-never-recovered", "owner")
        .expect_err("only a recovered claim is authorizable");
    assert!(format!("{err:#}").contains("no pending resume"), "{err:#}");

    let mut provider = Tripwire::new("dialed");
    second.tick(&mut provider, 1_000).expect("tick");
    assert_eq!(provider.dials, 0, "a refused authorization dials nothing");
}

/// Idempotence is not consent, and the boundary is per claim. INT-LC-T3 closed
/// the hole this case documented: a redelivery of the recovered input after the
/// reopen is REFUSED by [`Daemon::deliver`], because the ack pairs positionally
/// over inputs — the inherited claim is the one the next matching `TurnStarted`
/// settles — so the claim a replay writes could never be the one a turn consumes,
/// and a process replaying its queue after a restart is not a consenting actor.
///
/// Before that rule the inherited claim was withheld and its input got a turn
/// anyway, because a live claim carried the same text. `dials` is now `0` and
/// no claim row is written. The remaining half of the hazard — that an
/// authorization must not attach to a claim a turn did not consume — is
/// `resume_auth.rs::an_authorization_never_attaches_to_a_claim_the_turn_did_not_consume`
/// in `intent-cli`.
#[test]
fn a_replayed_delivery_is_refused_and_authorizes_nothing() {
    let d = dir("redelivery");
    let (log, claim_id) = crashed_log(&d.0);
    let mut second = open(&log, &d.0, 1_000);
    let before = std::fs::read_to_string(&log).expect("read log");
    let claim_rows = |d: &Daemon| -> usize {
        d.events()
            .iter()
            .filter(|e| e.kind.tag() == "inbox_claimed")
            .count()
    };
    assert_eq!(
        claim_rows(&second),
        1,
        "the inherited claim is the only one"
    );

    // The supervisor's replay: same input, new ordinal, no consent behind it.
    let err = second
        .deliver(&TurnInput::User {
            text: "unfinished work".into(),
        })
        .expect_err("a redelivery of recovered work MUST be refused");
    let message = format!("{err:#}");
    assert!(
        message.contains("delivery refused") && message.contains(&claim_id),
        "the refusal names the rule and the claim it belongs to: {message}"
    );
    assert!(
        !message.contains("resume authorization not recorded"),
        "the refusal is the delivery rule, not a log write failure: {message}"
    );
    assert_eq!(
        claim_rows(&second),
        1,
        "a refused delivery writes no claim row"
    );
    assert_eq!(
        std::fs::read_to_string(&log).expect("read log"),
        before,
        "a refused delivery MUST NOT write to the log"
    );

    let mut provider = Tripwire::new("dialed");
    let outcome = second.tick(&mut provider, 1_000).expect("tick");
    assert_eq!(
        outcome.withheld,
        vec![claim_id.clone()],
        "the inherited claim is withheld at the tick that saw it"
    );
    assert_eq!(
        provider.dials, 0,
        "no turn at all: the work is authorized or it does not run"
    );
    assert_eq!(
        second.pending_resumes()[0].author,
        None,
        "a refused delivery is not an authorization"
    );
    assert!(pending_claims(second.events()).len() == 1);
}

/// Pending state is visible and durable before work starts: the read-only status
/// reports the proposal and does not mutate the record.
#[test]
fn status_reports_a_pending_resume_without_mutating_the_log() {
    let d = dir("status");
    let (log, claim_id) = crashed_log(&d.0);
    let before = std::fs::read_to_string(&log).expect("read log");

    let status = telos_runtime::read_status(&log).expect("read status");
    assert_eq!(status.pending_inbox, 1);
    assert_eq!(status.pending_resumes.len(), 1);
    assert_eq!(status.pending_resumes[0].claim_id, claim_id);
    assert_eq!(
        status.pending_resumes[0].author, None,
        "a read-only status has authorized nothing"
    );
    assert_eq!(status.pending_resumes[0].reason, RECOVERED_CLAIM_REASON);
    assert!(
        std::fs::read_to_string(&log).expect("read log") == before,
        "status MUST NOT mutate the log"
    );
}

/// The refuse half of recovery: a record whose write-ahead claims do not verify
/// is refused at open, before any classification or drive. The claim-structure
/// verdict is `EventLog::open`'s (it runs `verify_claims` before a host
/// exists), so this case pins the end-to-end refusal, not the classify half's
/// re-check.
#[test]
fn a_record_whose_claims_do_not_verify_is_refused() {
    let d = dir("double-claim");
    let log = d.0.join("events.jsonl");
    let claim = |seq: u64| {
        Event::new(
            seq,
            EventKind::InboxClaimed(InboxClaimed {
                claim_id: "claim-double".into(),
                input: TurnInput::User {
                    text: "written twice".into(),
                },
            }),
        )
    };
    let lines = [
        r#"{"v":1,"seq":0,"type":"session_started","session_id":"ses_dup","model":"mock/recorded","approval":"sovereign","toolset":"companion"}"#,
        &serde_json::to_string(&claim(1)).expect("claim row"),
        &serde_json::to_string(&claim(2)).expect("claim row"),
    ];
    std::fs::write(&log, lines.join("\n") + "\n").expect("write log");

    let message = open_refusal(&log, &d.0, 0, "ses_dup");
    assert!(
        message.contains("double claim"),
        "the refusal names the defect: {message}"
    );
}

/// The other refuse condition: a record edited after it was written. The claim
/// structure is intact, so only the digest chain catches it — the refusal is
/// still at open, so no recovered claim is ever classified from a changed record.
#[test]
fn a_record_whose_digest_chain_does_not_verify_is_refused() {
    let d = dir("diverged");
    let (log, _claim_id) = crashed_log(&d.0);
    let before = std::fs::read_to_string(&log).expect("read log");
    assert!(before.contains("unfinished work"));
    let edited = before.replace("unfinished work", "rewritten work");
    assert_ne!(edited, before, "the record was edited");
    std::fs::write(&log, edited).expect("write edited log");

    let message = open_refusal(&log, &d.0, 2_000, "ses_daemon");
    assert!(
        message.contains("chain diverged"),
        "the refusal names the digest verdict: {message}"
    );
}
