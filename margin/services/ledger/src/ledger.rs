//! The Ledger — event-sourced store enforcing all invariants at the append
//! boundary. Optional disk persistence via a hash-chained JSONL journal
//! (replay-on-boot recomputes the chain and re-validates every event);
//! consumers keep using the in-memory core exactly as before.
//! (Postgres event store + DuckDB views remain the later-cycle projection
//! per ARCHITECTURE.md.)

use crate::decimal::Dec;
use crate::event::{AccountId, Currency, Event, EventType, Realization};
use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The protected reserve floor. Money rule: after any action the treasury must
/// retain at least this much USDC. (Built from i64 parts — no float involved.)
pub fn protected_reserve() -> Dec {
    use std::sync::OnceLock;
    static R: OnceLock<Dec> = OnceLock::new();
    *R.get_or_init(|| Dec(rust_decimal::Decimal::new(10, 0).rescale_to_18dp()))
}

trait Rescale18 {
    fn rescale_to_18dp(self) -> Decimal;
}
impl Rescale18 for Decimal {
    fn rescale_to_18dp(mut self) -> Decimal {
        self.rescale(18);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerError {
    /// Invariant 2: a forecast-class event tried to post into a realized lane.
    ForecastPostedAsSettled,
    /// Invariant 4: payment event without an on-chain Arc reference.
    MissingArcReference,
    /// Invariant 7: no evidence attached.
    NoEvidence,
    /// Replay protection.
    DuplicateIdempotencyKey,
    /// Solvency: posting would take the treasury below the protected reserve.
    ProtectedReserveBreach { would_leave: Dec },
    /// Compensation target not found.
    UnknownEvent(Uuid),
    /// Journal/persistence layer: the on-disk event chain fails to verify —
    /// a line's recomputed hash does not match its recorded predecessor hash.
    ChainMismatch {
        /// The (1-based) journal line where recomputation diverged.
        line: usize,
    },
    /// Journal/persistence layer: a journal line is not valid UTF-8/JSON.
    CorruptJournalLine { line: usize },
    /// Journal/persistence layer: I/O failure on the journal file.
    JournalIo(String),
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Snapshot {
    pub tenant_id: Uuid,
    pub events: usize,
    pub cash_bootstrap: Dec,
    pub cash_earned: Dec,
    pub realized_pnl: Dec,
    /// Absolute posted expense (COGS) — the arm-A cost series for A/B metrics.
    pub expense: Dec,
    pub forecast_revenue: Dec,
    pub committed_revenue: Dec,
    pub total_debits: Dec,
    pub total_credits: Dec,
    pub budget_remaining: Dec,
    pub reserve_floor: Dec,
    pub solvent: bool,
}

/// Which accounts are debit-nature (increase on debit). Cash, expense, and
/// reserve-loss are debit-nature; revenue, capital, and AR are credit-nature.
fn is_debit_nature(a: AccountId) -> bool {
    matches!(
        a,
        AccountId::CashBootstrap
            | AccountId::CashEarned
            | AccountId::Expense
            | AccountId::ReserveLoss
    )
}

/// Append-only, hash-chained JSONL event journal. Each line is
/// `{"h":"<sha256 chain hash>","e":<canonical event JSON>}` where the chain
/// hash covers the previous line's hash and this event's canonical JSON —
/// the same chaining doctrine Formance uses for its log (`internal/log.go:146-178`)
/// and our receipts use (canonical hash anchored on Arc).
#[derive(Debug)]
pub struct Journal {
    path: PathBuf,
    file: File,
    /// Chain hash of the last committed line (genesis = all zeros).
    prev_hash: [u8; 32],
    lines: usize,
}

impl Journal {
    /// Create or open the journal at `path` (append mode). Existing lines are
    /// NOT verified here — use [`Ledger::open_journaled`], which replays and
    /// verifies the chain before the ledger is usable.
    pub fn create_or_open(path: &Path) -> Result<Journal, LedgerError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    LedgerError::JournalIo(format!("create journal dir {parent:?}: {e}"))
                })?;
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(path)
            .map_err(|e| LedgerError::JournalIo(format!("open journal {path:?}: {e}")))?;
        Ok(Journal {
            path: path.to_path_buf(),
            file,
            prev_hash: [0u8; 32],
            lines: 0,
        })
    }

    /// Journal path on disk.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Number of lines committed this session (not counting replayed ones).
    pub fn lines(&self) -> usize {
        self.lines
    }

    /// Append one event as a chained line, fsync'd before returning. Fails
    /// closed on any I/O problem — the ledger refuses to remember what it
    /// cannot durably write.
    fn commit(&mut self, e: &Event) -> Result<(), LedgerError> {
        // Round-trip through serde_json::Value so the bytes hashed here are
        // exactly the bytes the replay path re-serializes (Value maps are
        // BTreeMaps → alphabetical key order, deterministic on both sides;
        // hashing &Event directly emits declaration order and would never
        // match a re-serialized Value after restart).
        let canonical = serde_json::to_value(e)
            .and_then(|v| serde_json::to_string(&v))
            .map_err(|err| LedgerError::JournalIo(format!("serialize event: {err}")))?;
        let h = chain_hash(&self.prev_hash, &canonical);
        let line = format!("{{\"h\":\"{}\",\"e\":{}}}", hex32(&h), canonical);
        self.file
            .write_all(line.as_bytes())
            .and_then(|_| self.file.write_all(b"\n"))
            .and_then(|_| self.file.sync_data())
            .map_err(|e| {
                LedgerError::JournalIo(format!("journal write {}: {e}", self.path.display()))
            })?;
        self.prev_hash = h;
        self.lines += 1;
        Ok(())
    }
}

/// sha256(prev_hash ‖ canonical event JSON) — the chain step. Canonical JSON
/// is `serde_json::to_string` of the `Event` (serde emits struct fields in
/// declaration order — deterministic for a fixed struct).
fn chain_hash(prev: &[u8; 32], canonical_event_json: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(prev);
    hasher.update(canonical_event_json.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&hasher.finalize());
    out
}

/// Lowercase hex of a 32-byte hash (no external hex dependency).
fn hex32(b: &[u8; 32]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(64);
    for byte in b {
        let _ = write!(s, "{byte:02x}");
    }
    s
}

/// Parse a 64-char lowercase-hex string back into 32 bytes (journal replay).
fn parse_hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, chunk) in s.as_bytes().chunks(2).enumerate() {
        let hi = (chunk[0] as char).to_digit(16)?;
        let lo = (chunk[1] as char).to_digit(16)?;
        out[i] = ((hi << 4) | lo) as u8;
    }
    Some(out)
}

#[derive(Debug)]
pub struct Ledger {
    tenant_id: Uuid,
    events: Vec<Event>,
    balances: HashMap<AccountId, Dec>,
    debits: Dec,
    credits: Dec,
    /// Per-currency trial totals — Σdr==Σcr per tenant AND per currency
    /// (invariant 5). A USDC debit against an EURC credit must not net to a
    /// "balanced" book (ledger-evaluation gap #7).
    debits_by_currency: HashMap<Currency, Dec>,
    credits_by_currency: HashMap<Currency, Dec>,
    idempotency: HashMap<String, Uuid>,
    /// Disk persistence: append-only hash-chained JSONL journal. `None` until
    /// [`Ledger::open_journaled`] attaches one; pure-in-memory use is
    /// unchanged.
    journal: Option<Journal>,
}

impl Ledger {
    pub fn new(tenant_id: Uuid) -> Ledger {
        Ledger {
            tenant_id,
            events: Vec::new(),
            balances: HashMap::new(),
            debits: Dec::ZERO,
            credits: Dec::ZERO,
            debits_by_currency: HashMap::new(),
            credits_by_currency: HashMap::new(),
            idempotency: HashMap::new(),
            journal: None,
        }
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn get(&self, id: Uuid) -> Option<&Event> {
        self.events.iter().find(|e| e.event_id == id)
    }

    /// This ledger's tenant.
    pub fn tenant_id(&self) -> Uuid {
        self.tenant_id
    }

    /// Append an event after enforcing every invariant. This is the only way
    /// state ever changes.
    pub fn append(&mut self, e: Event) -> Result<(), LedgerError> {
        self.validate(&e)?;

        // Compute the posting and the would-be treasury balance BEFORE committing.
        // Proper signing: debit-nature accounts (cash, expense, reserve) increase on
        // debit and decrease on credit; credit-nature (revenue, capital, AR) invert.
        let (dr, cr) = self.posting_for(&e);
        let amt = e.amount;
        let dr_val = if is_debit_nature(dr) { amt } else { -amt };
        let cr_val = if is_debit_nature(cr) { -amt } else { amt };
        let mut trial = self.balances.clone();
        *trial.entry(dr).or_insert(Dec::ZERO) += dr_val;
        *trial.entry(cr).or_insert(Dec::ZERO) += cr_val;

        let treasury_after = *trial.get(&AccountId::CashBootstrap).unwrap_or(&Dec::ZERO)
            + *trial.get(&AccountId::CashEarned).unwrap_or(&Dec::ZERO);
        if e.realization == Realization::Realized && treasury_after < protected_reserve() {
            // Only enforce for genuine outflows (positive amounts). A compensating
            // reversal is negative and must never trip the reserve gate.
            let outflow = e.amount.is_positive()
                && matches!(
                    e.event_type,
                    EventType::PaymentSent | EventType::FeePaid | EventType::RefundIssued
                );
            if outflow {
                return Err(LedgerError::ProtectedReserveBreach {
                    would_leave: treasury_after,
                });
            }
        }

        // Disk-first commit order: the journal line is fsync'd BEFORE any
        // in-memory state moves. A crash can therefore lose a journaled
        // event's memory effects (replayed on next boot) but can never
        // produce a remembered-but-unwritten event. Fails closed: if the
        // journal refuses the write, the append never happened.
        if let Some(journal) = self.journal.as_mut() {
            journal.commit(&e)?;
        }

        // Commit: append-only event + balance moves + trial balance totals.
        // Trial balance tracks absolute posted value per leg (unsigned), so
        // Σ debits == Σ credits holds by construction — per currency as well,
        // since both legs of an event share its currency.
        self.balances = trial;
        let posted = dr_val.abs();
        self.debits += posted;
        self.credits += posted;
        *self
            .debits_by_currency
            .entry(e.currency)
            .or_insert(Dec::ZERO) += posted;
        *self
            .credits_by_currency
            .entry(e.currency)
            .or_insert(Dec::ZERO) += posted;
        self.idempotency
            .insert(e.idempotency_key.clone(), e.event_id);
        self.events.push(e);
        Ok(())
    }

    /// Open (or create) a hash-chained journal at `path` and replay it into
    /// this ledger, verifying the chain and re-validating every event against
    /// the invariants. Any tampering, corruption, or invalid replay event
    /// fails closed: the ledger is returned untouched and the error names the
    /// line.
    ///
    /// Safe against double-booking bootstrap-style events on restart: the
    /// replayed events repopulate the idempotency index, so re-appending
    /// `capital-bootstrap-{tenant}` after a replay returns
    /// `DuplicateIdempotencyKey` rather than a second posting (solvent's
    /// constructor already swallows exactly that error).
    pub fn open_journaled(tenant_id: Uuid, path: &Path) -> Result<Ledger, LedgerError> {
        let mut ledger = Ledger::new(tenant_id);
        let file = match File::open(path) {
            Ok(f) => f,
            // Fresh (not-yet-created) journal path: valid genesis state,
            // nothing to replay, chain starts at zeros.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let journal = Journal::create_or_open(path)?;
                ledger.journal = Some(journal);
                return Ok(ledger);
            }
            Err(e) => {
                return Err(LedgerError::JournalIo(format!(
                    "open for replay {path:?}: {e}"
                )))
            }
        };
        let reader = BufReader::new(file);
        let mut prev_hash = [0u8; 32];
        for (idx, line) in reader.lines().enumerate() {
            let line_no = idx + 1;
            let raw = line
                .map_err(|e| LedgerError::JournalIo(format!("read journal line {line_no}: {e}")))?;
            if raw.trim().is_empty() {
                continue;
            }
            let parsed: serde_json::Value = serde_json::from_str(&raw)
                .map_err(|_| LedgerError::CorruptJournalLine { line: line_no })?;
            let recorded_h = parsed
                .get("h")
                .and_then(|v| v.as_str())
                .and_then(parse_hex32)
                .ok_or(LedgerError::CorruptJournalLine { line: line_no })?;
            let event_json = parsed
                .get("e")
                .ok_or(LedgerError::CorruptJournalLine { line: line_no })?;
            let canonical = serde_json::to_string(event_json)
                .map_err(|_| LedgerError::CorruptJournalLine { line: line_no })?;
            let recomputed = chain_hash(&prev_hash, &canonical);
            if recomputed != recorded_h {
                return Err(LedgerError::ChainMismatch { line: line_no });
            }
            let event: Event = serde_json::from_value(event_json.clone())
                .map_err(|_| LedgerError::CorruptJournalLine { line: line_no })?;
            // Replay through append() — re-validates every invariant (tenant,
            // evidence, Arc refs, idempotency, reserve) rather than trusting
            // the journal. An empty in-memory ledger starts from genesis, so
            // bootstrap capital replays as the first event exactly once.
            ledger.append(event)?;
            prev_hash = recomputed;
        }
        let mut journal = Journal::create_or_open(path)?;
        journal.prev_hash = prev_hash;
        ledger.journal = Some(journal);
        Ok(ledger)
    }

    fn validate(&self, e: &Event) -> Result<(), LedgerError> {
        if e.tenant_id != self.tenant_id {
            return Err(LedgerError::UnknownEvent(e.tenant_id));
        }
        // Invariant 7 — evidence required.
        if e.evidence_ids.is_empty() {
            return Err(LedgerError::NoEvidence);
        }
        // Invariant 4 — settled/sent payments need an Arc reference.
        if e.event_type.requires_arc_reference() {
            let is_arc_hash = e.source_system == "arc"
                && e.source_reference.starts_with("0x")
                && e.source_reference.len() >= 10;
            if !is_arc_hash {
                return Err(LedgerError::MissingArcReference);
            }
        }
        // Invariant 2 — forecast can never ride a settled/sent event type.
        if e.realization == Realization::Forecast
            && matches!(
                e.event_type,
                EventType::PaymentSettled | EventType::PaymentSent | EventType::InvoiceCollected
            )
        {
            return Err(LedgerError::ForecastPostedAsSettled);
        }
        // Replay protection.
        if self.idempotency.contains_key(&e.idempotency_key) {
            return Err(LedgerError::DuplicateIdempotencyKey);
        }
        Ok(())
    }

    /// Double-entry routing per event type. Σ debits == Σ credits holds because
    /// every event debits one account and credits another for the same amount.
    fn posting_for(&self, e: &Event) -> (AccountId, AccountId) {
        match e.event_type {
            EventType::CapitalInjected => (AccountId::CashBootstrap, AccountId::CapitalAccount),
            EventType::YieldRealized | EventType::InvoiceCollected | EventType::PaymentSettled => {
                if e.realization == Realization::Forecast {
                    (AccountId::RevenueForecast, AccountId::CashEarned)
                } else {
                    (AccountId::CashEarned, AccountId::RevenueRealized)
                }
            }
            EventType::InvoiceIssued => (AccountId::ArForecast, AccountId::RevenueForecast),
            EventType::PaymentSent | EventType::FeePaid => {
                (AccountId::Expense, AccountId::CashBootstrap)
            }
            EventType::RefundIssued => (AccountId::Expense, AccountId::CashBootstrap),
            EventType::CostBaselineRemoved => (AccountId::CashEarned, AccountId::RevenueRealized),
            EventType::SubscriptionCancelled | EventType::ReserveLossBooked => {
                (AccountId::ReserveLoss, AccountId::RevenueRealized)
            }
        }
    }

    /// Current head hash of the journal chain ([0u8; 32] when no journal is
    /// attached). Two ledgers replayed from the same journal share a head.
    pub fn journal_head(&self) -> [u8; 32] {
        self.journal
            .as_ref()
            .map(|j| j.prev_hash)
            .unwrap_or([0u8; 32])
    }

    /// Per-currency trial balance: (Σ debits, Σ credits) per currency.
    /// Equal by construction — invariant 5 strengthened per currency.
    pub fn trial_balance_by_currency(&self) -> std::collections::HashMap<Currency, (Dec, Dec)> {
        let mut out = std::collections::HashMap::new();
        for (cur, dr) in &self.debits_by_currency {
            let cr = self
                .credits_by_currency
                .get(cur)
                .copied()
                .unwrap_or(Dec::ZERO);
            out.insert(*cur, (*dr, cr));
        }
        out
    }

    /// Invariant 3 — corrections append a compensating (negating) entry
    /// referencing the original. The original is never mutated.
    pub fn compensate(&mut self, original_id: Uuid, reason: &str) -> Result<Uuid, LedgerError> {
        let original = self
            .events
            .iter()
            .find(|e| e.event_id == original_id)
            .ok_or(LedgerError::UnknownEvent(original_id))?
            .clone();

        let negated = -original.amount;
        let mut comp = original;
        comp.event_id = Uuid::new_v4();
        comp.amount = negated;
        // Idempotency key must be unique per compensation — `comp-{id}-{len}`
        // collides whenever two corrections of the same event happen to have
        // equal-length reasons, silently dropping the second reversal.
        // Keyed by the new event id: unique by construction, and carries the
        // human reason for the audit trail (there is no free-text field on
        // Event; source_system/source_reference must stay the original's —
        // for payment events they hold the Arc tx hash and invariant 4
        // requires it on the compensating entry too, since the reversal
        // refers to the same on-chain transaction).
        comp.idempotency_key = format!("comp-{original_id}:{reason}:{}", comp.event_id);
        let comp_id = comp.event_id;
        self.append(comp)?;
        Ok(comp_id)
    }

    pub fn snapshot(&self) -> Snapshot {
        let bal = |id: AccountId| *self.balances.get(&id).unwrap_or(&Dec::ZERO);
        let cash_bootstrap = bal(AccountId::CashBootstrap);
        let cash_earned = bal(AccountId::CashEarned);
        let expense = bal(AccountId::Expense);
        let revenue_realized = bal(AccountId::RevenueRealized);
        let budget_remaining = cash_bootstrap + cash_earned;
        Snapshot {
            tenant_id: self.tenant_id,
            events: self.events.len(),
            cash_bootstrap,
            cash_earned,
            realized_pnl: revenue_realized - expense,
            expense,
            forecast_revenue: bal(AccountId::RevenueForecast),
            committed_revenue: Dec::ZERO,
            total_debits: self.debits,
            total_credits: self.credits,
            budget_remaining,
            reserve_floor: protected_reserve(),
            solvent: budget_remaining >= protected_reserve(),
        }
    }
}
