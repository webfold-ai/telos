//! `telos-runtime resume` — the two read/authorize surfaces over a session record.
//!
//! `--last` is the W04 store surface: replay, digest chain, canonical fold. It
//! authorizes nothing; a recorded author is REPORTED on its pending line.
//! `--authorize <claim-id> --author <who>` is the consent action of
//! `docs/reviews/opencode-lifecycle-postmortem.md` §3 rule 2 and the only route
//! that records an author for a claim a dead process left unacked.

use std::path::{Path, PathBuf};

use telos_agent::types::exit;
use telos_runtime::daemon::record_resume_authorization;

use crate::verify_record;

/// `telos-runtime resume` — dispatch.
///
/// This is the W04 store surface: it replays the record, enforces the digest
/// chain, and folds to the canonical recovery (acked inputs, pending claims,
/// fold hash) through [`verify_record`] — the same check the `-c` / `--session`
/// re-drive makes before it appends. It does not re-drive the model —
/// `telos-runtime agent -c` is the re-driving half. It also authorizes nothing: a
/// recorded author is REPORTED on its pending line and grants no drive, so the
/// read-only fold can never be read as a consent.
///
/// Exit codes: `0` with the recovered summary — a *torn* trailing line is
/// recovered and reported, because it was never acked and dropping it cannot
/// double-apply; `1` on a typed refusal — a *lost* or *diverged* digest chain,
/// i.e. ack evidence is missing or altered; `2` on a usage error.
pub fn run(args: &[String]) -> i32 {
    let mut last = false;
    let mut authorize: Option<String> = None;
    let mut author: Option<String> = None;
    let mut events: Option<String> = None;
    let mut work: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--last" => {
                last = true;
                i += 1;
            }
            "--authorize" | "--author" | "--events" | "--work" => {
                let flag = args[i].as_str();
                match args.get(i + 1) {
                    Some(v) if !v.starts_with("--") => {
                        match flag {
                            "--authorize" => authorize = Some(v.clone()),
                            "--author" => author = Some(v.clone()),
                            "--events" => events = Some(v.clone()),
                            _ => work = Some(v.clone()),
                        }
                        i += 2;
                    }
                    _ => {
                        eprintln!("telos-runtime: missing value for {flag}");
                        return exit::USAGE;
                    }
                }
            }
            other => {
                eprintln!("telos-runtime: unknown argument {other}");
                return exit::USAGE;
            }
        }
    }
    let path = match events {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(work.unwrap_or_else(|| ".".into())).join("events.jsonl"),
    };
    if authorize.is_some() || author.is_some() {
        if authorize.is_none() || author.is_none() {
            eprintln!(
                "telos-runtime: --authorize names the claim and --author names who authorized it; pass both"
            );
            return exit::USAGE;
        }
        if last {
            eprintln!(
                "telos-runtime: --last is the read-only fold and authorizes nothing; drop it, or drop \
                 --authorize to record an author"
            );
            return exit::USAGE;
        }
        let claim_id = authorize.expect("checked Some above");
        let author = author.expect("checked Some above");
        return authorize_resume_cmd(&path, &claim_id, &author);
    }
    if !last {
        eprintln!("telos-runtime resume requires --last or --authorize <claim-id> --author <who>");
        return exit::USAGE;
    }
    match verify_record(&path) {
        Ok(resumed) => {
            let recovered = &resumed.recovered;
            // One fold over the events this replay already produced: the author
            // each pending claim carries in the record. Reported, never granted.
            let proposals = telos_runtime::daemon::pending_resumes_of(&resumed.events);
            println!(
                "resume: events={} inputs={} pending={} fold={}",
                resumed.events.len(),
                recovered.fold.acked.len(),
                recovered.fold.pending.len(),
                recovered.fold_hash,
            );
            if let Some(reason) = &recovered.torn_tail {
                println!("resume: dropped torn tail ({reason})");
            }
            for p in &recovered.fold.pending {
                let author = proposals
                    .iter()
                    .find(|r| r.claim_id == p.claim_id)
                    .and_then(|r| r.author.as_deref());
                println!(
                    "pending {} {} author={}",
                    p.claim_id,
                    p.input,
                    author.unwrap_or("<none>")
                );
            }
            exit::OK
        }
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            exit::FAILURE
        }
    }
}

/// `telos-runtime resume --authorize <claim-id> --author <who>` — record the author of
/// ONE recovered claim, durably, before any dial. This is the first-class
/// consent action of `docs/reviews/opencode-lifecycle-postmortem.md` §3 rule 2.
///
/// The write goes through [`telos_runtime::daemon::record_resume_authorization`],
/// the one route every author takes: it re-opens the record for append (never
/// truncates), which replays it and requires a verified digest chain and a
/// verifying claim set — so a lost, diverged or double-claimed record refuses
/// with a reason and costs no row — and then applies the shared authorization
/// rule. It opens no daemon, folds no job and dials no provider.
///
/// Exit codes: `0` with the recorded row; `1` on a typed refusal (no record,
/// unverifiable chain, claim not pending, claim not the one a turn would
/// consume); `2` on a usage error (the flags are handled by the caller).
fn authorize_resume_cmd(path: &Path, claim_id: &str, author: &str) -> i32 {
    if !path.exists() {
        eprintln!(
            "telos-runtime: {} has no record to authorize; a recovery is authorized on the record that \
             holds the claim",
            path.display()
        );
        return exit::FAILURE;
    }
    match record_resume_authorization(path, claim_id, author) {
        Ok(row) => {
            println!(
                "resume authorized: claim={} seq={} author={} reason={}",
                row.claim_id, row.claim_seq, row.author, row.reason
            );
            exit::OK
        }
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            exit::FAILURE
        }
    }
}
