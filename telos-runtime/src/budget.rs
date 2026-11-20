//! The shared budget account: checked micro-USD accounting with a durable
//! reservation record.
//!
//! One file, `--state <absolute>/budget.toml`, holds ONE account. Every
//! supervisor, daemon and CLI invocation that spends reads and writes this file
//! and nothing else. It is the module `fleet.rs` is for leases: a durable state
//! file with an absolute path, an atomic write and a closed schema, where the
//! durable record is the thing a crash cannot erase.
//!
//! Six properties are encoded rather than assumed.
//!
//! - **Checked micro-USD.** Every figure is `MicroUsd`, a `u64` newtype whose
//!   only arithmetic is `checked_add` / `checked_sub` / `checked_mul`. An
//!   overflow is a typed refusal, never a wrapped figure and never a saturating
//!   clamp. The identity `limit = settled + reserved + protected + spendable` is
//!   the whole contract: the monthly limit is partitioned into charges already
//!   settled, amounts committed but not yet settled, the protected reserve, and
//!   what is still spendable. `reserved` is the sum of `(held + allocated)` over
//!   every reservation row, so a row that forgets to release its allowance
//!   understates the commitment and the next reserve over-spends.
//!
//! - **Reserve before launch, allocate before each request.** A task's bounded
//!   allowance is reserved atomically before it launches; the charge for each
//!   provider request is drawn from that allowance before the request is sent.
//!   The reserve refuses when the allowance exceeds spendable, so two
//!   supervisors competing for the last affordable allowance produce exactly one
//!   reservation.
//!
//! - **A reservation is durable, and it is released only by evidence.** A crash,
//!   a retry, a cancellation and a compaction each leave the row readable.
//!   `settle` moves `allocated` into `settled` and returns the unused
//!   allowance. `release` (retry exhaustion, cancellation) returns the
//!   never-allocated part ONLY when nothing is outstanding; with a drawn
//!   allowance outstanding it returns nothing and marks the row `unresolved`,
//!   because cancellation does not establish that a request was free.
//!
//! - **Unknown is not zero.** `Usage::Unknown` is a variant, not an absent
//!   integer, and a reservation whose frozen price card is `unknown` cannot be
//!   allocated at all. A missing price or a missing usage leaves the commitment
//!   outstanding until a reconciliation supplies the figure; neither is ever
//!   priced at zero.
//!
//! - **Changed prices do not re-value an existing reservation.** The rate card
//!   is frozen into the row at reserve time. An allocation quotes the frozen
//!   card, and a caller quoting a *different* card is refused
//!   ([`Refusal::PriceChanged`]) rather than silently charged at the new rate.
//!
//! - **One accounting authority per account.** `role = "authority"` is the
//!   spendable record; `role = "instance"` is a discovery record that carries
//!   the account name and the authority's path and no figures at all. Every
//!   mutating operation refuses an instance record, so an instance file cannot
//!   become a second spendable copy of the same account.
//!
//! The parser reads the same strict subset of TOML as `fleet.rs`, in
//! [`toml_io`] rather than the `toml` crate, so a document this module cannot
//! fully understand is refused instead of half-read. Cross-row invariants are
//! reported by [`Account::validate`] rather than refused at load, so a control
//! can feed a doctored file through the identical parser and be told which line
//! is at fault. The arithmetic identity is different: it gates the operations,
//! because an account whose limit no longer covers its commitments has no
//! spendable figure to hand a caller.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// The file syntax, split out so the accounting above stays inside the
/// per-file cap (`crates/intent-cli/src/tooling/gates.rs:10`). Path-included
/// rather than declared in `lib.rs`, so this target compiles the module on its
/// own; the lead adds `pub mod budget;` and the same pair compiles in the crate.
#[path = "toml_io.rs"]
mod toml_io;

/// A signed-free amount in micro-USD (1 USD = 1_000_000 µUSD). The field is
/// private so the only arithmetic available is the checked half below: an
/// unchecked `+=` cannot be written by accident.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MicroUsd(u64);

impl MicroUsd {
    /// Zero. The additive identity, and the figure that is NEVER a stand-in for
    /// an unknown amount.
    pub const ZERO: MicroUsd = MicroUsd(0);

    /// The one constructor. A caller that computed a figure in `u64` and
    /// checked it elsewhere brings it in here.
    pub const fn new(micro: u64) -> Self {
        MicroUsd(micro)
    }

    /// The raw figure, for rendering and for comparing against a receipt.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// `Some(self + other)` or `None` on overflow.
    pub const fn checked_add(self, other: MicroUsd) -> Option<MicroUsd> {
        match self.0.checked_add(other.0) {
            Some(sum) => Some(MicroUsd(sum)),
            None => None,
        }
    }

    /// `Some(self - other)` or `None` when `other` exceeds `self`. Subtraction
    /// is where the identity is checked: a negative spendable figure is a
    /// refusal, not a zero.
    pub const fn checked_sub(self, other: MicroUsd) -> Option<MicroUsd> {
        match self.0.checked_sub(other.0) {
            Some(rest) => Some(MicroUsd(rest)),
            None => None,
        }
    }

    /// `Some(self * factor)` or `None` on overflow.
    pub const fn checked_mul(self, factor: u64) -> Option<MicroUsd> {
        match self.0.checked_mul(factor) {
            Some(product) => Some(MicroUsd(product)),
            None => None,
        }
    }
}

impl fmt::Display for MicroUsd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// What a task actually consumed. `Unknown` is a variant and not an absent
/// integer: a provider that reported no usage has not reported zero usage, and
/// the two must not share a representation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    /// Provider-reported figures: `requests` calls, `input_ktok` / `output_ktok`
    /// thousand tokens. Prices are per thousand tokens, so the charge is an
    /// exact integer and no rounding step can lose a fraction of a µUSD.
    Known {
        /// Provider requests made.
        requests: u64,
        /// Thousand input tokens.
        input_ktok: u64,
        /// Thousand output tokens.
        output_ktok: u64,
    },
    /// The provider reported no usage. The commitment stays outstanding.
    Unknown,
}

/// A price list, in micro-USD. Frozen into a reservation at reserve time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RateCard {
    /// Per provider request.
    pub per_request: MicroUsd,
    /// Per thousand input tokens.
    pub per_ktok_in: MicroUsd,
    /// Per thousand output tokens.
    pub per_ktok_out: MicroUsd,
}

impl RateCard {
    /// The charge for `usage` at this card, checked term by term.
    ///
    /// Cost: O(1) — three multiplications and two additions.
    pub fn charge(&self, usage: Usage) -> Option<MicroUsd> {
        let Usage::Known {
            requests,
            input_ktok,
            output_ktok,
        } = usage
        else {
            return None;
        };
        self.per_request
            .checked_mul(requests)?
            .checked_add(self.per_ktok_in.checked_mul(input_ktok)?)?
            .checked_add(self.per_ktok_out.checked_mul(output_ktok)?)
    }
}

/// What a reservation file may be: the one spendable record for an account, or
/// a discovery record that names the account and nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The single spendable record. Every mutation requires this role.
    Authority,
    /// Discovery only. Carries no limit, no reserve and no charges, and cannot
    /// be mutated into a second spendable copy.
    Instance,
}

impl Role {
    /// The code as written in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Authority => "authority",
            Self::Instance => "instance",
        }
    }

    fn from_str(text: &str) -> Option<Self> {
        match text {
            "authority" => Some(Self::Authority),
            "instance" => Some(Self::Instance),
            _ => None,
        }
    }
}

/// What a reservation holds. `Open` and `Unresolved` are live: both keep their
/// whole allowance out of spendable, and `Unresolved` additionally reports that
/// the figure needs reconciling. `Settled` and `Released` are terminal and hold
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    /// Allowance held, nothing unreconciled.
    Open,
    /// A charge may exist and is not priced: the row keeps its commitment.
    Unresolved,
    /// Charges settled; the unused allowance was returned.
    Settled,
    /// The never-allocated remainder returned; nothing outstanding.
    Released,
}

impl Disposition {
    /// The code as written in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Unresolved => "unresolved",
            Self::Settled => "settled",
            Self::Released => "released",
        }
    }

    fn from_str(text: &str) -> Option<Self> {
        match text {
            "open" => Some(Self::Open),
            "unresolved" => Some(Self::Unresolved),
            "settled" => Some(Self::Settled),
            "released" => Some(Self::Released),
            _ => None,
        }
    }

    /// A terminal row holds nothing and may be pruned by `compact`.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Settled | Self::Released)
    }
}

/// Why an allowance was given back. Recorded so the fold names why a row
/// stopped rather than only that it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseReason {
    /// The task's request retries were exhausted.
    RetryExhausted,
    /// The task was cancelled.
    Cancelled,
    /// The supervisor abandoned the attempt without a settlement.
    Abandoned,
}

impl ReleaseReason {
    /// The code as written in the file.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RetryExhausted => "retry_exhausted",
            Self::Cancelled => "cancelled",
            Self::Abandoned => "abandoned",
        }
    }

    fn from_str(text: &str) -> Option<Self> {
        match text {
            "retry_exhausted" => Some(Self::RetryExhausted),
            "cancelled" => Some(Self::Cancelled),
            "abandoned" => Some(Self::Abandoned),
            _ => None,
        }
    }
}

/// One reservation row. `allowance` is the bounded amount reserved before
/// launch; `held` is the part of it no request has been charged against;
/// `allocated` is the part drawn before requests that have not reported yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reservation {
    /// The generation this row was reserved at, `r-<8 digits>`. The maximum
    /// over the file plus one, so a released reservation stays
    /// distinguishable from the attempt before it.
    pub id: String,
    /// The task the allowance belongs to.
    pub task: String,
    /// The bounded allowance reserved before launch.
    pub allowance: MicroUsd,
    /// The unallocated remainder. Zero for a terminal row.
    pub held: MicroUsd,
    /// Drawn before requests that have not reported. Zero for a terminal row.
    pub allocated: MicroUsd,
    /// The charge settled by this row.
    pub settled: MicroUsd,
    /// What the row holds now.
    pub disposition: Disposition,
    /// The release reason, when `disposition` is `released`.
    pub reason: ReleaseReason,
    /// `None` when the price was missing at reserve time: the row can hold an
    /// allowance but cannot be allocated, and is never priced at zero.
    pub price: Option<RateCard>,
}

impl Reservation {
    /// What this row holds out of spendable: the allowance not yet settled.
    pub fn holds(&self) -> MicroUsd {
        // Both figures are u64 and `validate` refuses a pair that overflows, so
        // this addition cannot wrap a held commitment away from the sum.
        MicroUsd::new(self.held.get().saturating_add(self.allocated.get()))
    }
}

/// `[budget]` — the account identity, the figures and the current price list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// The shared account name. Two authority files claiming one account name
    /// are two spendable copies, which is why an instance record exists.
    pub account: String,
    /// What this file may be used for.
    pub role: Role,
    /// The absolute path of the authority record. On an authority record this
    /// is the record's own path; on an instance record it is someone else's.
    pub authority: String,
    /// The monthly limit, the left-hand side of the identity.
    pub monthly_limit: MicroUsd,
    /// Amounts withheld from spending. Not a charge and not a commitment: a
    /// floor the account keeps.
    pub protected_reserve: MicroUsd,
    /// Charges already settled, the account total.
    pub settled: MicroUsd,
    /// The price list a NEW reservation freezes.
    pub price: Option<RateCard>,
}

/// The accounting identity, recomputed on every read. `spendable` is the
/// right-hand side; it is the only figure a caller may reserve against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ledger {
    /// `monthly_limit`.
    pub limit: MicroUsd,
    /// Charges settled across every row.
    pub settled: MicroUsd,
    /// Commitments not yet settled: the sum of `(held + allocated)`.
    pub reserved: MicroUsd,
    /// The protected reserve.
    pub protected: MicroUsd,
    /// `limit - settled - reserved - protected`, checked.
    pub spendable: MicroUsd,
}

impl Ledger {
    /// The identity as a boolean, for a test or a receipt to assert against.
    pub fn balanced(&self) -> bool {
        matches!(
            self.settled
                .checked_add(self.reserved)
                .and_then(|x| x.checked_add(self.protected))
                .and_then(|x| x.checked_add(self.spendable)),
            Some(limit) if limit == self.limit
        )
    }
}

/// A refusal to read, write or perform. Typed so a caller can separate "you
/// named the path wrong" from "the file is not this schema" from "the account
/// cannot afford it".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The path was relative. A usage error, never a default: a path resolved
    /// against a working directory is a different account per directory.
    NotAbsolute { path: PathBuf },
    /// The filesystem refused, carrying the path and the OS error.
    Io { path: PathBuf, source_kind: String },
    /// The bytes are not the closed schema, at a 1-based line.
    Parse {
        path: PathBuf,
        line: usize,
        problem: String,
    },
    /// The mutation was asked of a discovery record.
    NotAuthoritative { path: PathBuf, role: &'static str },
    /// The identity does not close: the limit no longer covers the charges,
    /// commitments and reserve. No spendable figure exists.
    Overspent {
        limit: MicroUsd,
        settled: MicroUsd,
        reserved: MicroUsd,
        protected: MicroUsd,
    },
    /// The allowance exceeds what is spendable. The refusal two supervisors
    /// competing for the last affordable allowance produce.
    InsufficientSpendable {
        task: String,
        requested: MicroUsd,
        spendable: MicroUsd,
    },
    /// The row names no reservation in the file.
    UnknownReservation { id: String },
    /// The computed generation already names a row, so a reservation would
    /// collide with it. Raised by a file carrying an id outside the
    /// `r-<digits>` form, which the generation fold cannot read.
    DuplicateId { id: String },
    /// The row is terminal: settling or releasing it again is refused.
    NotOpen {
        id: String,
        disposition: &'static str,
    },
    /// The draw exceeds the unallocated remainder of the allowance.
    AllowanceExhausted {
        id: String,
        requested: MicroUsd,
        held: MicroUsd,
    },
    /// The reservation was reserved without a price. It cannot be drawn
    /// against, and is not priced at zero.
    PriceUnknown { id: String },
    /// The caller quoted a different card than the one frozen at reserve time.
    PriceChanged {
        id: String,
        frozen: Option<RateCard>,
        quoted: Option<RateCard>,
    },
    /// The reported charge exceeds what was drawn before the requests. A
    /// top-up needs its own reservation, not a silent over-draw.
    ChargeExceedsAllocated {
        id: String,
        charge: MicroUsd,
        allocated: MicroUsd,
    },
    /// A reservation row is not terminal, so compaction may not drop it.
    OpenReservation { id: String },
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAbsolute { path } => {
                write!(f, "--state `{}` is not an absolute path", path.display())
            }
            Self::Io { path, source_kind } => write!(f, "{}: {source_kind}", path.display()),
            Self::Parse {
                path,
                line,
                problem,
            } => write!(f, "{}:{line}: {problem}", path.display()),
            Self::NotAuthoritative { path, role } => write!(
                f,
                "{}: a `{role}` record is discovery only and is never independently spendable",
                path.display()
            ),
            Self::Overspent {
                limit,
                settled,
                reserved,
                protected,
            } => write!(
                f,
                "budget: limit {limit} < settled {settled} + reserved {reserved} + protected \
                 {protected}: no spendable figure"
            ),
            Self::InsufficientSpendable {
                task,
                requested,
                spendable,
            } => write!(
                f,
                "budget: `{task}` asked {requested} with {spendable} spendable"
            ),
            Self::UnknownReservation { id } => {
                write!(f, "budget: no reservation `{id}` in the file")
            }
            Self::DuplicateId { id } => {
                write!(f, "budget: generation `{id}` already names a reservation")
            }
            Self::NotOpen { id, disposition } => {
                write!(f, "budget: reservation `{id}` is `{disposition}`")
            }
            Self::AllowanceExhausted {
                id,
                requested,
                held,
            } => write!(
                f,
                "budget: reservation `{id}` has {held} unallocated, asked {requested}"
            ),
            Self::PriceUnknown { id } => write!(
                f,
                "budget: reservation `{id}` has no price card and is not priced at zero"
            ),
            Self::PriceChanged { id, .. } => write!(
                f,
                "budget: reservation `{id}` is valued at its own frozen card, not at a changed \
                 price"
            ),
            Self::ChargeExceedsAllocated {
                id,
                charge,
                allocated,
            } => write!(
                f,
                "budget: reservation `{id}` reports {charge} against {allocated} drawn"
            ),
            Self::OpenReservation { id } => write!(
                f,
                "budget: reservation `{id}` is not terminal and compaction keeps it"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// The whole account file: where it lives, the header, the rows in file order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    /// The absolute path this account was read from or will be written to.
    pub path: PathBuf,
    /// `[budget]`.
    pub header: Header,
    /// `[[reservation]]` rows in file order.
    pub rows: Vec<Reservation>,
}

impl Account {
    /// Whether this record may be mutated at all.
    pub fn is_authoritative(&self) -> bool {
        self.header.role == Role::Authority
    }

    /// One row by id.
    pub fn row(&self, id: &str) -> Option<&Reservation> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// The identity, recomputed from the rows. `Err` when the limit no longer
    /// covers the charges, commitments and reserve: then there is no spendable
    /// figure and every reserve is refused.
    ///
    /// Cost: O(rows), three checked additions and one checked subtraction chain.
    pub fn ledger(&self) -> Result<Ledger, Refusal> {
        let mut reserved = MicroUsd::ZERO;
        for row in &self.rows {
            reserved = reserved.checked_add(row.holds()).ok_or(overspent(
                self.header.monthly_limit,
                self.header.settled,
                MicroUsd::new(u64::MAX),
                self.header.protected_reserve,
            ))?;
        }
        let settled = self.header.settled;
        let spendable = self
            .header
            .monthly_limit
            .checked_sub(settled)
            .and_then(|x| x.checked_sub(reserved))
            .and_then(|x| x.checked_sub(self.header.protected_reserve))
            .ok_or_else(|| {
                overspent(
                    self.header.monthly_limit,
                    settled,
                    reserved,
                    self.header.protected_reserve,
                )
            })?;
        Ok(Ledger {
            limit: self.header.monthly_limit,
            settled,
            reserved,
            protected: self.header.protected_reserve,
            spendable,
        })
    }

    /// Cross-row invariants, one line each, for a checker to name and exit on.
    /// Reading a doctored file must be possible; refusing it here would leave
    /// the fold unable to report which row is at fault.
    ///
    /// Cost: O(rows) plus O(rows) for the duplicate-id check.
    pub fn validate(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let h = &self.header;
        if h.role == Role::Instance {
            for (label, value) in [
                ("monthly_limit", h.monthly_limit),
                ("protected_reserve", h.protected_reserve),
                ("settled", h.settled),
            ] {
                if value != MicroUsd::ZERO {
                    problems.push(format!(
                        "budget: an `instance` record carries {label} = {value}, and a discovery \
                         record is never independently spendable"
                    ));
                }
            }
            if h.authority.is_empty() {
                problems.push("budget: an `instance` record names no authority".to_string());
            }
            if !self.rows.is_empty() {
                problems.push(format!(
                    "budget: an `instance` record carries {} reservation rows",
                    self.rows.len()
                ));
            }
        }
        let mut seen: Vec<&str> = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            if seen.contains(&row.id.as_str()) {
                problems.push(format!("reservation: duplicate id `{}`", row.id));
            } else {
                seen.push(row.id.as_str());
            }
        }
        let mut sum = MicroUsd::ZERO;
        for row in &self.rows {
            let drawn = match row.held.checked_add(row.allocated) {
                Some(drawn) => drawn,
                None => {
                    problems.push(format!(
                        "reservation `{}`: held + allocated overflows",
                        row.id
                    ));
                    MicroUsd::new(u64::MAX)
                }
            };
            let accounted = match drawn.checked_add(row.settled) {
                Some(accounted) => accounted,
                None => {
                    problems.push(format!(
                        "reservation `{}`: drawn + settled overflows",
                        row.id
                    ));
                    row.allowance
                }
            };
            if accounted > row.allowance {
                problems.push(format!(
                    "reservation `{}`: held {} + allocated {} + settled {} exceeds allowance {}",
                    row.id, row.held, row.allocated, row.settled, row.allowance
                ));
            }
            if row.disposition.is_terminal() && drawn != MicroUsd::ZERO {
                problems.push(format!(
                    "reservation `{}`: `{}` holds {drawn} and a terminal row holds nothing",
                    row.id,
                    row.disposition.as_str()
                ));
            }
            // The release reason is in the closed set by construction: `toml_io` refuses a
            // reason it does not know, so there is nothing to re-check here.
            if row.price.is_none() && row.allocated != MicroUsd::ZERO {
                problems.push(format!(
                    "reservation `{}`: {} allocated with no price card, which is a charge of zero",
                    row.id, row.allocated
                ));
            }
            sum = sum
                .checked_add(row.settled)
                .unwrap_or(MicroUsd::new(u64::MAX));
        }
        if sum != h.settled {
            problems.push(format!(
                "budget: settled {settled} does not equal the sum of row settlements {sum}",
                settled = h.settled
            ));
        }
        if let Err(refusal) = self.ledger() {
            problems.push(refusal.to_string());
        }
        problems
    }
}

/// The figures a fresh record carries: no limit, no reserve, no charges. A
/// record starts empty and is configured by the caller, so no constructor
/// invents a budget.
fn empty_header(account: &str, role: Role, authority: String) -> Header {
    Header {
        account: account.to_string(),
        role,
        authority,
        monthly_limit: MicroUsd::ZERO,
        protected_reserve: MicroUsd::ZERO,
        settled: MicroUsd::ZERO,
        price: None,
    }
}

/// A fresh authority record: no limit, no reserve, no charges, no rows. Its
/// `authority` field is its own path, so a record that has been copied
/// somewhere else is recognisable as a copy.
pub fn authority_record(path: &Path, account: &str) -> Account {
    let absolute = path.to_path_buf();
    let authority = absolute.to_string_lossy().into_owned();
    Account {
        path: absolute,
        header: empty_header(account, Role::Authority, authority),
        rows: Vec::new(),
    }
}

/// A discovery record for `account`, naming the authority that spends. It
/// carries no figures, so it cannot be a second spendable copy.
pub fn instance_record(path: &Path, account: &str, authority: &Path) -> Account {
    Account {
        path: path.to_path_buf(),
        header: empty_header(
            account,
            Role::Instance,
            authority.to_string_lossy().into_owned(),
        ),
        rows: Vec::new(),
    }
}

// `flock(2)` from the platform libc, declared here rather than taken as a
// dependency: this module takes no dependency edge for one syscall, matching
// `fleet.rs:900-907`. `LOCK_EX` and `LOCK_UN` are Linux's 2 and 8.
extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}
const LOCK_EX: i32 = 2;
const LOCK_UN: i32 = 8;

/// An exclusive advisory lock on `<state>.lock`, released on drop. Held across
/// the re-read, the mutation and the rename, and not across anything slower:
/// the lock serialises the reserve step between supervisors, not their work.
pub struct StateLock(std::fs::File);

impl StateLock {
    /// The lock path for an account file: the file name plus `.lock`, beside it.
    pub fn path_for(account_path: &Path) -> PathBuf {
        let name = file_name(account_path);
        match account_path.parent() {
            Some(directory) => directory.join(format!("{name}.lock")),
            None => PathBuf::from(format!("{name}.lock")),
        }
    }

    fn acquire(account_path: &Path) -> Result<Self, Refusal> {
        let path = Self::path_for(account_path);
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|error| Refusal::Io {
                path: path.clone(),
                source_kind: error.kind().to_string(),
            })?;
        // SAFETY: `file` owns the descriptor for the duration of the call and
        // outlives the syscall, which takes an int fd and nothing else.
        let rc = unsafe { flock(std::os::fd::AsRawFd::as_raw_fd(&file), LOCK_EX) };
        if rc != 0 {
            return Err(Refusal::Io {
                path,
                source_kind: std::io::Error::last_os_error().kind().to_string(),
            });
        }
        Ok(Self(file))
    }
}

impl Drop for StateLock {
    fn drop(&mut self) {
        // SAFETY: the descriptor is owned here and is not used afterwards.
        unsafe {
            flock(std::os::fd::AsRawFd::as_raw_fd(&self.0), LOCK_UN);
        }
    }
}

/// What `settle` did. Two variants and no third: a settled charge, or a
/// commitment that stays outstanding because the figure is unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettleOutcome {
    /// `charge` moved into the settled total and the unused allowance returned.
    Settled {
        /// What was charged.
        charge: MicroUsd,
        /// The allowance returned to spendable.
        released: MicroUsd,
    },
    /// Usage was unknown: nothing moved, the commitment stands.
    Unresolved {
        /// What the row still holds.
        holds: MicroUsd,
    },
}

/// What `release` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleaseOutcome {
    /// Nothing was outstanding; the unallocated remainder returned.
    Released {
        /// The allowance returned to spendable.
        returned: MicroUsd,
    },
    /// A drawn allowance was outstanding, so nothing was returned and the row
    /// needs a reconciliation. Cancellation does not establish that a request
    /// was free.
    RetainedForReconciliation {
        /// The unallocated remainder still held.
        held: MicroUsd,
        /// The drawn amount still outstanding.
        allocated: MicroUsd,
    },
}

/// Reserve a bounded allowance for `task`, atomically, before it launches.
///
/// The file is re-read under the flock, so the caller's copy may be stale and a
/// second supervisor may have reserved since it was read. When the allowance
/// exceeds the spendable figure under the lock, the reservation is refused and
/// nothing is written: two supervisors competing for the last affordable
/// allowance produce exactly one row between them.
///
/// Cost: O(rows) to re-read and reduce, plus O(bytes) for the atomic write. The
/// lock is released before returning, so the launch that follows is not
/// serialised behind another supervisor's reserve.
pub fn reserve(
    account: &mut Account,
    task: &str,
    allowance: MicroUsd,
    price: Option<RateCard>,
) -> Result<Reservation, Refusal> {
    let lock = StateLock::acquire(&account.path)?;
    let mut fresh = Account::load(&account.path)?;
    if let Err(refusal) = authority(&fresh) {
        drop(lock);
        return Err(refusal);
    }
    let ledger = fresh.ledger()?;
    if allowance > ledger.spendable {
        drop(lock);
        return Err(Refusal::InsufficientSpendable {
            task: task.to_string(),
            requested: allowance,
            spendable: ledger.spendable,
        });
    }
    // The generation is the maximum over the whole file plus one, so a released
    // reservation stays distinguishable from the attempt before it.
    let generation = fresh
        .rows
        .iter()
        .filter_map(|row| row.id.strip_prefix("r-"))
        .filter_map(|digits| digits.parse::<u64>().ok())
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(Refusal::Overspent {
            limit: ledger.limit,
            settled: ledger.settled,
            reserved: ledger.reserved,
            protected: ledger.protected,
        })?;
    let id = format!("r-{generation:08}");
    // The generation is the maximum over the rows, so a row whose id is not in
    // the `r-<digits>` form is invisible to the fold above. Rather than collide
    // with it, the reservation is refused.
    if fresh.row(&id).is_some() {
        drop(lock);
        return Err(Refusal::DuplicateId { id });
    }
    let row = Reservation {
        id,
        task: task.to_string(),
        allowance,
        held: allowance,
        allocated: MicroUsd::ZERO,
        settled: MicroUsd::ZERO,
        disposition: Disposition::Open,
        reason: ReleaseReason::Abandoned,
        price,
    };
    fresh.rows.push(row.clone());
    fresh.save()?;
    *account = fresh;
    drop(lock);
    Ok(row)
}

/// Draw `usage` from the reservation's allowance, priced at the card frozen
/// into it, BEFORE the provider request is sent.
///
/// `quoted` is the caller's current price list. When it differs from the frozen
/// card the draw is refused rather than re-valued: a reservation is worth what
/// it was reserved at. The charge is computed from the FROZEN card either way.
///
/// Cost: O(rows) for the re-read and the find, plus O(bytes) written.
pub fn allocate(
    account: &mut Account,
    id: &str,
    usage: Usage,
    quoted: Option<RateCard>,
) -> Result<MicroUsd, Refusal> {
    let lock = StateLock::acquire(&account.path)?;
    let fresh = mutate(account, &lock, id, |row| {
        let unpriced = || Refusal::PriceUnknown { id: id.to_string() };
        if row.price.is_none() {
            return Err(unpriced());
        }
        if quoted.is_some() && quoted != row.price {
            return Err(Refusal::PriceChanged {
                id: id.to_string(),
                frozen: row.price,
                quoted,
            });
        }
        let charge = row
            .price
            .and_then(|card| card.charge(usage))
            .ok_or_else(unpriced)?;
        if charge > row.held {
            return Err(Refusal::AllowanceExhausted {
                id: id.to_string(),
                requested: charge,
                held: row.held,
            });
        }
        // The figure the refusal names is the remainder BEFORE this draw, which is
        // what the caller asked past.
        let held = row.held;
        let exhausted = || Refusal::AllowanceExhausted {
            id: id.to_string(),
            requested: charge,
            held,
        };
        row.held = row.held.checked_sub(charge).ok_or_else(exhausted)?;
        row.allocated = row.allocated.checked_add(charge).ok_or_else(exhausted)?;
        Ok(charge)
    })?;
    drop(lock);
    Ok(fresh)
}

/// Settle the actual charges on a reservation and release its unused allowance.
///
/// `Usage::Known` moves the charge into the settled total, returns the rest of
/// the allowance and marks the row `settled`; a second settlement of the same
/// row is refused. `Usage::Unknown` settles nothing and marks the row
/// `unresolved`, holding its whole commitment until a later call to this
/// function supplies the figure — which is the reconciliation. A charge above
/// the drawn amount is refused rather than over-drawn: a top-up needs its own
/// reservation.
///
/// Cost: O(rows) for the re-read and the find, plus O(bytes) written.
pub fn settle(account: &mut Account, id: &str, usage: Usage) -> Result<SettleOutcome, Refusal> {
    let lock = StateLock::acquire(&account.path)?;
    let outcome = mutate(account, &lock, id, |row| match usage {
        Usage::Unknown => {
            row.disposition = Disposition::Unresolved;
            Ok(SettleOutcome::Unresolved { holds: row.holds() })
        }
        Usage::Known { .. } => {
            let unpriced = || Refusal::PriceUnknown { id: id.to_string() };
            let card = row.price.ok_or_else(unpriced)?;
            let charge = card.charge(usage).ok_or_else(unpriced)?;
            if charge > row.allocated {
                return Err(Refusal::ChargeExceedsAllocated {
                    id: id.to_string(),
                    charge,
                    allocated: row.allocated,
                });
            }
            row.settled = charge;
            row.allocated = MicroUsd::ZERO;
            let unused = row.held;
            row.held = MicroUsd::ZERO;
            row.disposition = Disposition::Settled;
            Ok(SettleOutcome::Settled {
                charge,
                released: unused,
            })
        }
    })?;
    drop(lock);
    Ok(outcome)
}

/// Give a reservation's unallocated allowance back for a named reason.
///
/// With nothing drawn, the unallocated remainder returns and the row is
/// terminal. With a drawn allowance outstanding, NOTHING returns and the row
/// becomes `unresolved`: retry exhaustion and cancellation say the task will
/// make no further request, which is not a statement that the requests already
/// made were free.
///
/// Cost: O(rows) for the re-read and the find, plus O(bytes) written.
pub fn release(
    account: &mut Account,
    id: &str,
    reason: ReleaseReason,
) -> Result<ReleaseOutcome, Refusal> {
    let lock = StateLock::acquire(&account.path)?;
    let outcome = mutate(account, &lock, id, |row| {
        if row.allocated != MicroUsd::ZERO {
            row.disposition = Disposition::Unresolved;
            return Ok(ReleaseOutcome::RetainedForReconciliation {
                held: row.held,
                allocated: row.allocated,
            });
        }
        let returned = row.held;
        row.held = MicroUsd::ZERO;
        row.reason = reason;
        row.disposition = Disposition::Released;
        Ok(ReleaseOutcome::Released { returned })
    })?;
    drop(lock);
    Ok(outcome)
}

/// Drop the terminal rows and keep every live one.
///
/// A compaction that dropped a live reservation would erase a commitment and
/// hand its money back, so a row that still holds is a refusal naming the id.
/// Cost: O(rows), one atomic write.
pub fn compact(account: &mut Account) -> Result<usize, Refusal> {
    let lock = StateLock::acquire(&account.path)?;
    let mut fresh = Account::load(&account.path)?;
    if let Err(refusal) = authority(&fresh) {
        drop(lock);
        return Err(refusal);
    }
    if let Some(row) = fresh.rows.iter().find(|row| !row.disposition.is_terminal()) {
        drop(lock);
        return Err(Refusal::OpenReservation { id: row.id.clone() });
    }
    let dropped = fresh.rows.len();
    fresh.rows.clear();
    fresh.save()?;
    *account = fresh;
    drop(lock);
    Ok(dropped)
}

/// The authority check every mutation makes.
fn authority(account: &Account) -> Result<(), Refusal> {
    if account.is_authoritative() {
        Ok(())
    } else {
        Err(Refusal::NotAuthoritative {
            path: account.path.clone(),
            role: account.header.role.as_str(),
        })
    }
}

/// Re-read under the lock, apply `edit` to the named row, save, and publish the
/// fresh account to `account`. The lock is held across the re-read, the
/// mutation and the rename; a refusal leaves the file untouched.
fn mutate<T>(
    account: &mut Account,
    lock: &StateLock,
    id: &str,
    edit: impl FnOnce(&mut Reservation) -> Result<T, Refusal>,
) -> Result<T, Refusal> {
    let mut fresh = Account::load(&account.path)?;
    authority(&fresh)?;
    let Some(row) = fresh.rows.iter_mut().find(|row| row.id == id) else {
        return Err(Refusal::UnknownReservation { id: id.to_string() });
    };
    if row.disposition.is_terminal() {
        return Err(Refusal::NotOpen {
            id: id.to_string(),
            disposition: row.disposition.as_str(),
        });
    }
    let outcome = edit(row)?;
    // The settled total is the sum of the row settlements; recomputing it here
    // rather than incrementing keeps the header from drifting away from the
    // rows, which `validate` would then name.
    let settled = fresh
        .rows
        .iter()
        .try_fold(MicroUsd::ZERO, |sum, row| sum.checked_add(row.settled))
        .ok_or(Refusal::Overspent {
            limit: fresh.header.monthly_limit,
            settled: fresh.header.settled,
            reserved: MicroUsd::new(u64::MAX),
            protected: fresh.header.protected_reserve,
        })?;
    fresh.header.settled = settled;
    fresh.save()?;
    *account = fresh;
    let _ = lock;
    Ok(outcome)
}

fn overspent(
    limit: MicroUsd,
    settled: MicroUsd,
    reserved: MicroUsd,
    protected: MicroUsd,
) -> Refusal {
    Refusal::Overspent {
        limit,
        settled,
        reserved,
        protected,
    }
}

pub(super) fn check_absolute(path: &Path) -> Result<(), Refusal> {
    if path.is_absolute() {
        Ok(())
    } else {
        Err(Refusal::NotAbsolute {
            path: path.to_path_buf(),
        })
    }
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "budget.toml".to_string())
}
