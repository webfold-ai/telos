// ---------------------------------------------------------------------------
// INTENT-SUP-W2-T2 — the ledger: fleet rows in the `EventLog`.
//
// The state file is a file a supervisor may rewrite; a row that must survive a
// crash belongs in the `EventLog`, which appends and never truncates
// (`telos-agent/src/eventlog.rs:195-199`: the line is flushed before the
// digest sidecar moves, so every acked row is chain-covered). Three additive
// kinds carry the fleet's decisions there — `FleetTaskEvent` (the launch
// request, written *before* the launch), `FleetLeaseEvent` (its outcome, taken
// or refused with the closed-set cause) and `FleetReceiptEvent` (a receipt or a
// blocker) — declared at `telos-core/src/payloads.rs` and added to the
// union at `telos-agent/src/types.rs:642-654`.
//
// [`fold_ledger`] is the reader: a pure fold over `&[Event]` that reconstructs
// the blocker list, the taken leases and the receipts, so a supervisor that
// died mid-tick can rebuild what happened from the log alone.
//
// Two properties the fold encodes rather than assumes.
//
// - **A request with no outcome is an open task, not a dropped one.** A crash
//   between the state write and the receipt leaves a `fleet_task` row with no
//   `fleet_lease`. The fold reports it in [`LedgerFold::open`] with the
//   generation and paths it reserved, so the slot is visible instead of
//   silently lost.
// - **A refused row without a cause is a refusal, not a success.** The cause is
//   required on `refused` and on `blocker`; a row that omits it is recorded in
//   [`LedgerFold::malformed`] and never counted as a clean outcome. The closed
//   set is enforced on the read as well as on the write.

use std::collections::BTreeMap;

use telos_agent::eventlog::EventLog;
use telos_agent::types::{
    Event, EventKind, FleetLeaseEvent, FleetLeaseOutcome, FleetReceiptEvent, FleetRecordKind,
    FleetTaskEvent,
};

use crate::fleet::{Blocker, BlockerCause, LaunchRequest};

/// Appends the fleet's rows to an [`EventLog`]. Every method is a `Result`: a
/// ledger that cannot be written is a refused tick, never a silent drop.
pub struct Ledger<'a> {
    log: &'a mut EventLog,
}

impl<'a> Ledger<'a> {
    /// Borrow an open log. The log is the caller's: this borrows it for the
    /// tick's duration and writes nothing until a row is asked for.
    pub fn new(log: &'a mut EventLog) -> Self {
        Self { log }
    }

    fn io(context: &str) -> crate::fleet::StateError {
        crate::fleet::StateError::Ledger {
            problem: format!("{context}: the fleet ledger refused the append"),
        }
    }

    /// The launch request, written after the reservation is durable and BEFORE
    /// the launch is called.
    pub fn request(&mut self, request: &LaunchRequest) -> Result<(), crate::fleet::StateError> {
        self.log
            .append(EventKind::FleetTask(Box::new(FleetTaskEvent {
                task: request.task.clone(),
                generation: request.generation,
                paths: request
                    .paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect(),
                base_revision: request.base_revision.clone(),
            })))
            .map(|_| ())
            .map_err(|_| Self::io("fleet_task"))
    }

    /// The outcome of a launch that ran. `session` is the OpenCode session the
    /// dispatch resolved or created for the task (`docs/SWARM.md` §8), when the
    /// route names one; it is the durable task↔session correlation, absent for a
    /// route that dispatched without naming a session.
    ///
    /// A launch that took no reservation has no id to name: this writes the row
    /// without one and the fold surfaces `None`. Use
    /// [`Ledger::taken_reserved`] when the launch was taken under a reservation
    /// row — that id is the only durable link from the task to its `r-<digits>`.
    pub fn taken(
        &mut self,
        task: &str,
        generation: u64,
        session: Option<&str>,
    ) -> Result<(), crate::fleet::StateError> {
        self.taken_reserved(task, generation, session, None)
    }

    /// [`Ledger::taken`] with the reservation row the launch was taken under.
    ///
    /// `reservation` is the grant's `r-<digits>` id. It is recorded on the
    /// `taken` outcome only, because that is the outcome where something is
    /// held: [`settle_reserved`](crate::fleet::settle_reserved) resolves it
    /// against the loaded account, so a reader holding nothing but the log and
    /// the account file can settle the row — and can refuse a mismatched task.
    ///
    /// Cost: one append, unchanged from [`Ledger::taken`]; the id only lengthens
    /// the detail line it is written with.
    pub fn taken_reserved(
        &mut self,
        task: &str,
        generation: u64,
        session: Option<&str>,
        reservation: Option<&str>,
    ) -> Result<(), crate::fleet::StateError> {
        let detail = match (session, reservation) {
            (Some(session), Some(reservation)) => format!(
                "task `{task}` runs under lease generation {generation} in session `{session}` \
                 holding reservation `{reservation}`"
            ),
            (Some(session), None) => format!(
                "task `{task}` runs under lease generation {generation} in session `{session}`"
            ),
            (None, Some(reservation)) => format!(
                "task `{task}` runs under lease generation {generation} holding reservation \
                 `{reservation}`"
            ),
            (None, None) => {
                format!("task `{task}` runs under lease generation {generation}")
            }
        };
        self.log
            .append(EventKind::FleetLease(Box::new(FleetLeaseEvent {
                task: task.to_string(),
                generation,
                outcome: FleetLeaseOutcome::Taken,
                cause: None,
                detail,
                session: session.map(str::to_string),
                reservation: reservation.map(str::to_string),
            })))
            .map(|_| ())
            .map_err(|_| Self::io("fleet_lease taken"))
    }

    /// The outcome of a launch that was refused, with the closed-set cause.
    pub fn refused(
        &mut self,
        task: &str,
        generation: u64,
        cause: &BlockerCause,
        detail: &str,
    ) -> Result<(), crate::fleet::StateError> {
        self.log
            .append(EventKind::FleetLease(Box::new(FleetLeaseEvent {
                task: task.to_string(),
                generation,
                outcome: FleetLeaseOutcome::Refused,
                cause: Some(cause.as_str()),
                detail: detail.to_string(),
                // Nothing ran, so there is no session to correlate.
                session: None,
                // Nothing ran, so nothing is held and there is no row to settle.
                reservation: None,
            })))
            .map(|_| ())
            .map_err(|_| Self::io("fleet_lease refused"))
    }

    /// A returned task's receipt, naming its artifact.
    ///
    /// The row carries BOTH the path the receipt was read from and the
    /// artifact's integrity column — telos's content address over the receipt
    /// body ([`telos_core::receipt::receipt_integrity_of_file`]). The path is
    /// provenance; the address is what a verifier checks. A receipt whose body
    /// cannot be read gets no address: the address of unreadable bytes is not
    /// a claim anyone can check.
    pub fn receipt(
        &mut self,
        task: &str,
        generation: u64,
        receipt: &str,
    ) -> Result<(), crate::fleet::StateError> {
        let integrity =
            telos_core::receipt::receipt_integrity_of_file(std::path::Path::new(receipt));
        self.log
            .append(EventKind::FleetReceipt(Box::new(FleetReceiptEvent {
                task: task.to_string(),
                generation,
                kind: FleetRecordKind::Receipt,
                cause: None,
                receipt: Some(receipt.to_string()),
                integrity,
                detail: format!("task `{task}` returned and named its receipt"),
            })))
            .map(|_| ())
            .map_err(|_| Self::io("fleet_receipt"))
    }

    /// Work that did not launch, with the closed-set cause. One row per
    /// blocker, so the fold reconstructs the same list the tick reported.
    pub fn blocker(&mut self, blocker: &Blocker) -> Result<(), crate::fleet::StateError> {
        self.log
            .append(EventKind::FleetReceipt(Box::new(FleetReceiptEvent {
                task: blocker.task.clone(),
                generation: 0,
                kind: FleetRecordKind::Blocker,
                cause: Some(blocker.cause.as_str()),
                receipt: None,
                // A blocker has no receipt, so it has no integrity column either.
                integrity: None,
                detail: blocker.detail.clone(),
            })))
            .map(|_| ())
            .map_err(|_| Self::io("fleet_receipt blocker"))
    }
}

/// One task's reconstructed ledger record: what it reserved, whether a writer
/// took it, and whether it returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerRecord {
    /// The task id.
    pub task: String,
    /// The generation most recently requested for it.
    pub generation: u64,
    /// The paths that generation reserved.
    pub paths: Vec<String>,
    /// The revision the task was approved against.
    pub base_revision: String,
    /// Whether a launch took this generation.
    pub taken: bool,
    /// The closed-set cause when a launch was refused, for the most recent
    /// request that was refused.
    pub refused: Option<BlockerCause>,
    /// The refusal's detail, for the most recent refusal.
    pub refused_detail: Option<String>,
    /// The receipt path, when the task returned.
    pub receipt: Option<String>,
    /// The OpenCode session the taken launch dispatched through, when the route
    /// named one: the durable task↔session correlation (`docs/SWARM.md` §8).
    pub session: Option<String>,
    /// The `r-<digits>` budget row the taken launch was taken under, when the
    /// route reserved one. The durable task↔reservation correlation, and the only
    /// way a reader holding no [`ReservationGrant`](crate::fleet::ReservationGrant)
    /// settles that row: pass it to
    /// [`settle_reserved`](crate::fleet::settle_reserved) with the task and the
    /// loaded account.
    pub reservation: Option<String>,
}

impl LedgerRecord {
    /// A fresh, outcome-free record for `task`. Every field an outcome can set is
    /// `None` or `false`, so a newer request cannot inherit the previous
    /// attempt's session or reservation.
    fn requested(task: &str, generation: u64, paths: Vec<String>, base_revision: &str) -> Self {
        Self {
            task: task.to_string(),
            generation,
            paths,
            base_revision: base_revision.to_string(),
            taken: false,
            refused: None,
            refused_detail: None,
            receipt: None,
            session: None,
            reservation: None,
        }
    }
}

/// The fold of a log into the fleet's durable record.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct LedgerFold {
    /// Per-task records in first-request order.
    pub records: Vec<LedgerRecord>,
    /// Requests with no outcome row: a crash between the reservation and the
    /// launch's outcome. Each names the generation and paths it reserved, so
    /// the slot is visible rather than lost.
    pub open: Vec<LedgerRecord>,
    /// Blockers, reconstructed with their closed-set cause.
    pub blockers: Vec<Blocker>,
    /// Rows that do not satisfy their own contract: a `refused` lease with no
    /// cause, a blocker with no cause, a receipt with no path, or a `taken`
    /// lease carrying a cause. Reported, never silently accepted.
    pub malformed: Vec<String>,
}

impl LedgerFold {
    /// One record by task id.
    pub fn record(&self, task: &str) -> Option<&LedgerRecord> {
        self.records.iter().find(|record| record.task == task)
    }

    /// Task ids with an open request — a launch cut before its outcome.
    pub fn open_tasks(&self) -> Vec<&str> {
        self.open
            .iter()
            .map(|record| record.task.as_str())
            .collect()
    }
}

/// Parse a cause string back into the closed set. The two carrying codes are
/// `dispatch_error: <e>` and `host_refused: <reason_name>`; any other string
/// outside the set is `None`, and the caller records it as malformed rather
/// than guessing: the closed set is enforced on the read as well as the write.
/// Parse a cause string back into the closed set. The carrying codes are
/// `dispatch_error: <e>`, `host_refused: <reason_name>` and `budget_refused:
/// <message>`; any other string outside the set is `None`, and the caller
/// records it as malformed rather than guessing: the closed set is enforced on
/// the read as well as on the write.
fn parse_cause(text: &str) -> Option<BlockerCause> {
    Some(match text {
        "lease_conflict" => BlockerCause::LeaseConflict,
        "previous_writer_alive" => BlockerCause::PreviousWriterAlive,
        "dependency_unverified" => BlockerCause::DependencyUnverified,
        "integrator_unavailable" => BlockerCause::IntegratorUnavailable,
        "opencode_unavailable" => BlockerCause::OpencodeUnavailable,
        "dispatch_disabled" => BlockerCause::DispatchDisabled,
        other => {
            if let Some(reason) = other.strip_prefix("host_refused: ") {
                BlockerCause::HostRefused(reason.to_string())
            } else if let Some(message) = other.strip_prefix("budget_refused: ") {
                BlockerCause::BudgetRefused(message.to_string())
            } else if let Some(error) = other.strip_prefix("dispatch_error: ") {
                BlockerCause::DispatchError(error.to_string())
            } else {
                return None;
            }
        }
    })
}

/// Fold a log into the fleet's durable record. Pure: no read, no write, no
/// clock, and a log with no fleet rows folds to the default.
///
/// Cost: one pass over `events` with a BTreeMap index of records by task, so
/// each row is O(1) amortised and the pass is O(rows). The output is O(rows).
pub fn fold_ledger(events: &[Event]) -> LedgerFold {
    let mut fold = LedgerFold::default();
    let mut by_task: BTreeMap<String, usize> = BTreeMap::new();
    for event in events {
        match &event.kind {
            EventKind::FleetTask(request) => {
                let record = LedgerRecord::requested(
                    &request.task,
                    request.generation,
                    request.paths.clone(),
                    &request.base_revision,
                );
                match by_task.get(&request.task) {
                    Some(&at) => {
                        // A newer request for a task already in the fold: reset
                        // the outcome so a stale `taken` cannot outlive the
                        // attempt it described. The session and the reservation
                        // go with it: neither belongs to an attempt that has not
                        // launched.
                        let mut previous = std::mem::replace(&mut fold.records[at], record);
                        previous.taken = false;
                        previous.refused = None;
                        previous.refused_detail = None;
                        previous.receipt = None;
                        previous.session = None;
                        previous.reservation = None;
                        fold.open.retain(|open| open.task != previous.task);
                    }
                    None => {
                        by_task.insert(request.task.clone(), fold.records.len());
                        fold.records.push(record);
                    }
                }
            }
            EventKind::FleetLease(lease) => {
                let Some(&at) = by_task.get(&lease.task) else {
                    fold.malformed.push(format!(
                        "fleet_lease for `{}` generation {} names no fleet_task row",
                        lease.task, lease.generation
                    ));
                    continue;
                };
                fold.open.retain(|open| open.task != lease.task);
                let record = &mut fold.records[at];
                match lease.outcome {
                    FleetLeaseOutcome::Taken => {
                        if let Some(cause) = &lease.cause {
                            fold.malformed.push(format!(
                                "fleet_lease `{}` is taken but carries cause `{cause}`",
                                lease.task
                            ));
                        }
                        record.taken = true;
                        // The task↔session correlation, when the route named one.
                        record.session = lease.session.clone();
                        // The task↔reservation correlation, when the launch was
                        // taken under a budget row. Absent for a route that
                        // reserves nothing — an id is never invented.
                        record.reservation = lease.reservation.clone();
                    }
                    FleetLeaseOutcome::Refused => {
                        record.taken = false;
                        if lease.session.is_some() {
                            fold.malformed.push(format!(
                                "fleet_lease `{}` is refused but names session {:?}: nothing ran",
                                lease.task, lease.session
                            ));
                        }
                        if lease.reservation.is_some() {
                            fold.malformed.push(format!(
                                "fleet_lease `{}` is refused but names reservation {:?}: nothing \
                                 ran, so nothing is held",
                                lease.task, lease.reservation
                            ));
                        }
                        match lease.cause.as_deref().and_then(parse_cause) {
                            Some(cause) => {
                                record.refused = Some(cause);
                                record.refused_detail = Some(lease.detail.clone());
                            }
                            None => fold.malformed.push(format!(
                                "fleet_lease `{}` is refused with no cause in the closed set: {:?}",
                                lease.task, lease.cause
                            )),
                        }
                    }
                }
            }
            EventKind::FleetReceipt(record_row) => match record_row.kind {
                FleetRecordKind::Receipt => {
                    // A receipt whose request is not in THIS log is not
                    // malformed: a task that returned under a previous
                    // supervisor, or under an earlier run of this log, has a
                    // receipt and no request row here. The receipt is the
                    // durable fact; the request is the local trace.
                    let at = match by_task.get(&record_row.task) {
                        Some(&at) => at,
                        None => {
                            let at = fold.records.len();
                            by_task.insert(record_row.task.clone(), at);
                            let mut adopted = LedgerRecord::requested(
                                &record_row.task,
                                record_row.generation,
                                Vec::new(),
                                "",
                            );
                            // A receipt is proof a launch ran, so the adopted
                            // record is `taken` — with no session and no
                            // reservation, because neither was in this log.
                            adopted.taken = true;
                            fold.records.push(adopted);
                            at
                        }
                    };
                    match &record_row.receipt {
                        Some(path) => fold.records[at].receipt = Some(path.clone()),
                        None => fold.malformed.push(format!(
                            "fleet_receipt for `{}` is a receipt with no path",
                            record_row.task
                        )),
                    }
                }
                FleetRecordKind::Blocker => {
                    match record_row.cause.as_deref().and_then(parse_cause) {
                        Some(cause) => fold.blockers.push(Blocker {
                            task: record_row.task.clone(),
                            cause,
                            detail: record_row.detail.clone(),
                        }),
                        None => fold.malformed.push(format!(
                            "fleet_receipt for `{}` is a blocker with no cause in the closed \
                             set: {:?}",
                            record_row.task, record_row.cause
                        )),
                    }
                }
            },
            _ => {}
        }
    }
    // Every request with no outcome is open. Computed after the pass so the
    // order is first-request order and a resolved attempt never appears.
    fold.open = fold
        .records
        .iter()
        .filter(|record| !record.taken && record.refused.is_none())
        .cloned()
        .collect();
    fold
}
