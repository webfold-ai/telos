//! `telos-runtime fork` — reconstruct a new session from a parent record at one
//! message, recording the lineage.
//!
//! The child is a fresh versioned log with its own digest chain, so it can
//! itself be resumed by `telos-runtime resume --last` or continued with `-c`. The
//! parent's chain is verified before any message is read, and the fork plan is
//! built by `telos_core::store::fork_plan` — this surface never reconstructs a
//! prefix itself.

use std::path::PathBuf;

use telos_agent::types::exit;

/// `telos-runtime fork --from N` — reconstruct a new session from the parent record
/// at message N, recording the lineage. Writes a fresh versioned log (with its
/// digest chain) so the child can itself be resumed. Exit 0 with the summary,
/// 1 on a typed refusal (bad/lost parent, missing message), 2 on usage.
pub fn run(args: &[String]) -> i32 {
    let mut from: Option<u64> = None;
    let mut events: Option<String> = None;
    let mut work: Option<String> = None;
    let mut out: Option<String> = None;
    let mut session_id: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            flag @ ("--from" | "--events" | "--work" | "--out" | "--session-id") => {
                let Some(value) = args.get(i + 1) else {
                    eprintln!("telos-runtime: missing value for {flag}");
                    return exit::USAGE;
                };
                if value.starts_with("--") {
                    eprintln!("telos-runtime: missing value for {flag}");
                    return exit::USAGE;
                }
                match flag {
                    "--from" => match value.parse::<u64>() {
                        Ok(n) if n > 0 => from = Some(n),
                        _ => {
                            eprintln!("telos-runtime: --from must be a positive message number");
                            return exit::USAGE;
                        }
                    },
                    "--events" => events = Some(value.clone()),
                    "--work" => work = Some(value.clone()),
                    "--out" => out = Some(value.clone()),
                    _ => session_id = Some(value.clone()),
                }
                i += 2;
            }
            other => {
                eprintln!("telos-runtime: unknown argument {other}");
                return exit::USAGE;
            }
        }
    }
    let Some(from) = from else {
        eprintln!("telos-runtime fork requires --from N");
        return exit::USAGE;
    };
    let work_dir = PathBuf::from(work.unwrap_or_else(|| ".".into()));
    let parent = match events {
        Some(p) => PathBuf::from(p),
        None => work_dir.join("events.jsonl"),
    };
    let child = match out {
        Some(p) => PathBuf::from(p),
        None => work_dir.join("fork.jsonl"),
    };
    let session = session_id.unwrap_or_else(|| format!("fork-{from}"));

    let replayed = match telos_agent::eventlog::replay(&parent) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    };
    if let Err(e) = replayed.chain.require_verified(&parent) {
        eprintln!("telos-runtime: {e}");
        return exit::FAILURE;
    }
    let values: Result<Vec<serde_json::Value>, _> =
        replayed.events.iter().map(serde_json::to_value).collect();
    let values = match values {
        Ok(v) => v,
        Err(e) => {
            eprintln!("telos-runtime: serialize parent events: {e}");
            return exit::FAILURE;
        }
    };
    let plan = match telos_core::store::fork_plan(&values, from, &session) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    };
    let mut log = match telos_agent::eventlog::EventLog::create(&child) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    };
    for value in &plan.events {
        let event: telos_agent::types::Event = match serde_json::from_value(value.clone()) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("telos-runtime: reconstruct fork event: {e}");
                return exit::FAILURE;
            }
        };
        if let Err(e) = log.append(event.kind) {
            eprintln!("telos-runtime: {e}");
            return exit::FAILURE;
        }
    }
    println!(
        "fork: from={} parent={} session={} boundary={} events={} fold={}",
        from,
        plan.parent_session,
        plan.session_id,
        plan.boundary.seq,
        plan.events.len(),
        plan.fold_hash,
    );
    exit::OK
}
