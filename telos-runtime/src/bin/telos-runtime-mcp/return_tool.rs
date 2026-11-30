use telos_agent::eventlog::EventLog;
use telos_agent::types::EventKind;
use telos_runtime::fleet::StateError;
use telos_runtime::fleet_ledger::{fold_ledger, Ledger};
use serde_json::{json, Value};

use crate::options::Options;

/// The fleet's own refusal for "the ledger would not record this", rendered
/// through its `Display` so a caller parses the fleet's string
/// (`fleet.rs:271`) rather than a sentence minted here.
///
/// [`Ledger::receipt`] never produces this variant on its own: it maps an
/// append failure to `Ledger::io`, and appends unconditionally otherwise
/// (`fleet_ledger.rs:129-146`). The decision is taken below, from the fold, and
/// carried in the variant the fleet already reserves for a refused append
/// (`fleet.rs:247-250`).
fn ledger_refusal(problem: String) -> String {
    StateError::Ledger { problem }.to_string()
}

/// `intent_return` — append one `fleet_receipt` row naming a returned task's
/// receipt. The only tool on this surface that writes.
///
/// **The gate is the ledger's own `taken` row.** [`Ledger::receipt`] is a bare
/// append that checks nothing, and the fold does not reject the row either: a
/// `fleet_receipt` for a task the log has no record for causes `fold_ledger` to
/// *manufacture* one, with `taken: true` and no paths and no base revision
/// (`fleet_ledger.rs:344-361`). That is a durable claim that a run happened,
/// written by a surface that ran nothing, and no reader downstream can tell it
/// from a real one. So the decision to refuse is taken here, against
/// `LedgerRecord::taken`, before anything is appended.
///
/// **The reader is deliberately more lenient than the writer.**
/// `fold_ledger` tolerates a receipt with no request row on purpose — "a task
/// that returned under a previous supervisor, or under an earlier run of this
/// log, has a receipt and no request row here. The receipt is the durable fact;
/// the request is the local trace" (`fleet_ledger.rs:339-343`) — so a
/// supervisor that died mid-run can rebuild what happened from the log alone.
/// That tolerance is for reconstruction. A writer must not manufacture the
/// evidence a reader is being lenient about.
///
/// **No idempotency is claimed, because the ledger has none.**
/// [`EventLog::write_at`] assigns `seq`, writes, flushes and moves the sidecar;
/// it deduplicates nothing (`eventlog.rs:176-203`), and `Ledger::receipt` takes
/// no claim id — unlike `EventLog::claim`, which *is* idempotent by claim id
/// (`eventlog.rs:297-303`). So a second identical call appends a second
/// identical row unless a precondition refuses it first. The rule that fires is
/// the fold's own `LedgerRecord::receipt`: a record that already names a
/// receipt describes a task that has returned, and one return is one receipt.
/// The refusal is identical whether the second return repeats the first
/// receipt or names a different one; the ledger has no notion of superseding.
///
/// **The generation is the ledger's, not the caller's.** It is
/// `LedgerRecord::generation`, which the fold sets from the `fleet_task`
/// request row and does not overwrite on the outcome row
/// (`fleet_ledger.rs:266-273,294-315`). It is the right number because
/// `tick_with_ledger` writes the request and the outcome under one `generation`
/// (`tick.rs:734,747`), so for any row a real supervisor wrote, the request
/// generation and the taken generation are the same. This tool takes no
/// generation argument, so a caller cannot name one.
///
/// **The state file is not read.** `intent_return`'s authority is the ledger,
/// which is the record that survives a crash; the state file is a file a
/// supervisor may rewrite (`fleet_ledger.rs:3-12`). Requiring a task to appear
/// in `fleet.toml` would refuse the legitimate case the fold calls out above — a
/// task that returned under a previous supervisor — so the approval check stays
/// on the read tool where it belongs.
///
/// Cost: O(rows) time and O(rows) resident, in rows of the ledger. Three passes
/// over the rows close it: `EventLog::open` replays and re-verifies the digest
/// chain (`eventlog.rs:231-233`), the gate folds once (`fold_ledger` is one
/// pass with a BTreeMap index, `fleet_ledger.rs:256-259`), and the answer folds
/// the appended log again to report the record as it now reads. The append
/// itself is O(1) amortised in rows plus one sidecar write. No pass is nested,
/// so the whole call is linear in the ledger's size.
pub(crate) fn intent_return(options: &Options, arguments: &Value) -> Result<Value, String> {
    let task = argument(arguments, "task")?;
    let receipt = argument(arguments, "receipt")?;

    // `EventLog::open`, never `create`: an existing record is re-verified and
    // appended to, and a truncating `create` here would erase every decision the
    // fleet recorded before this call (`fleet_cmd.rs:574-592` is the same rule
    // for the tick). An absent ledger is refused rather than created — see the
    // module header.
    if !options.events.exists() {
        return Err(ledger_refusal(format!(
            "fleet_receipt: no ledger at {} to append to; this tool creates no fleet record",
            options.events.display()
        )));
    }
    let mut log = EventLog::open(&options.events)
        .map_err(|error| format!("fleet ledger {}: {error}", options.events.display()))?;
    let rows_before = log.events().len();
    let fold = fold_ledger(log.events());
    let Some(record) = fold.record(&task) else {
        return Err(ledger_refusal(format!(
            "fleet_receipt: no ledger record for `{task}` in {}; {} row(s) read",
            options.events.display(),
            rows_before
        )));
    };
    if !record.taken {
        let reason = match &record.refused {
            Some(cause) => format!(
                "its request at generation {} was refused, not taken ({})",
                record.generation,
                cause.as_str()
            ),
            None => format!(
                "its request at generation {} has no outcome row",
                record.generation
            ),
        };
        return Err(ledger_refusal(format!(
            "fleet_receipt: `{task}` never ran: {reason} in {}",
            options.events.display()
        )));
    }
    // The rule that fires on a second return. See the doc comment: this is the
    // fold's `receipt` field, not a dedup key — the ledger has none.
    if let Some(already) = &record.receipt {
        return Err(ledger_refusal(format!(
            "fleet_receipt: `{task}` already returned at generation {} with receipt `{already}` \
             in {}; one return is one receipt and this ledger does not supersede them",
            record.generation,
            options.events.display()
        )));
    }

    let generation = record.generation;
    let session = record.session.clone();
    {
        let mut ledger = Ledger::new(&mut log);
        ledger
            .receipt(&task, generation, &receipt)
            .map_err(|error| format!("{error}"))?;
    }
    let rows_after = log.events().len();

    // What this call actually wrote, by kind. [`EventLog::append`] writes the
    // run's `clock_anchor` lazily on the first append after an open
    // (`eventlog.rs:151-162`), so the first return a fresh process makes also
    // writes that marker — a row `EventLog` owns, not this tool, and not one per
    // return. Counting kinds is what keeps "exactly one receipt row" a statement
    // about the receipt rather than about the total.
    let appended = &log.events()[rows_before.min(rows_after)..];
    let receipt_rows = appended
        .iter()
        .filter(|event| matches!(event.kind, EventKind::FleetReceipt(_)))
        .count();
    let anchor_rows = appended
        .iter()
        .filter(|event| matches!(event.kind, EventKind::ClockAnchor(_)))
        .count();

    let folded = fold_ledger(log.events());
    let record = folded.record(&task).ok_or_else(|| {
        ledger_refusal(format!(
            "fleet_receipt: `{task}` has no record after the append in {}",
            options.events.display()
        ))
    })?;
    Ok(json!({
        "events_path": options.events.display().to_string(),
        "task": task,
        "generation": generation,
        "receipt": receipt,
        // The task↔session correlation the ledger already held, reported rather
        // than accepted from the caller: `LedgerRecord::session`, which is
        // `None` for a route that dispatched without naming a session.
        "session": session,
        "rows_before": rows_before,
        "rows_after": rows_after,
        "rows_appended": rows_after.saturating_sub(rows_before),
        "receipt_rows_appended": receipt_rows,
        "clock_anchor_rows_appended": anchor_rows,
        "record": {
            "task": record.task,
            "generation": record.generation,
            "taken": record.taken,
            "session": record.session,
            "receipt": record.receipt,
            "paths": record.paths,
            "base_revision": record.base_revision,
        },
        "state_file_written": false,
    }))
}

/// One required string argument. Absent, non-string and blank are three distinct
/// refusals naming the argument, so a caller that sent the wrong shape is told
/// which field and which shape.
///
/// A blank `receipt` is refused rather than stored: `fold_ledger` rejects a
/// receipt row whose path is `None` (`fleet_ledger.rs:364-368`) and accepts
/// `Some("")` silently, so a blank would put a row in the record that no reader
/// can reject.
///
/// **An argument the catalog does not declare is refused, not ignored.** This
/// surface appends durable rows, and a caller that sent `generation` believing
/// it was honoured — when the generation is the ledger's own — would get a
/// record that disagrees with what it asked for, and no indication of it. The
/// catalog declares the closed set with `"additionalProperties": false`.
fn argument(arguments: &Value, name: &str) -> Result<String, String> {
    let Some(object) = arguments.as_object() else {
        return Err("intent_return arguments must be a JSON object".to_string());
    };
    for key in object.keys() {
        if key != "task" && key != "receipt" {
            return Err(format!(
                "intent_return takes only `task` and `receipt`; `{key}` is not an argument of this \
                 tool, and this tool does not ignore arguments it was sent"
            ));
        }
    }
    let Some(value) = object.get(name) else {
        return Err(format!("intent_return needs `{name}`"));
    };
    let Some(text) = value.as_str() else {
        return Err(format!(
            "intent_return `{name}` must be a string, got {value}"
        ));
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(format!("intent_return `{name}` must not be empty"));
    }
    Ok(trimmed.to_string())
}
