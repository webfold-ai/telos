//! The typed budget state: the four terms of the monthly envelope, each a
//! reading that carries its provenance, its sampling time and its completeness
//! class (`docs/DIAGNOSTICS.md` §7.2 and §7.4).
//!
//! [`crate::budget`] holds the accounting and the durable reservation record.
//! This module holds the *state* a surface reads, and it is a different thing
//! from the ledger for one reason: **a figure that could not be read is not a
//! zero.** The account record is authoritative, so a limit read from it is
//! `Complete` by construction; `Unknown` arises exactly where the reader has
//! nothing — a file that is not there or not readable, and an `instance`
//! discovery record, whose empty figures are a *missing* limit rather than a
//! limit of zero.
//!
//! Before this module, `Account::ledger` answered `spendable: 0` for an
//! `instance` record, because [`crate::budget::instance_record`] writes empty
//! headers and `ledger` did not consult the role. A caller asking "what may I
//! spend" was told "nothing", which is the same figure a real overspend gives
//! and a different one from "I do not know". The refusal it belongs to,
//! [`crate::budget::Refusal::NotAuthoritative`], was only reachable through a
//! mutation. Here the read is refused by name too, and the four terms are
//! [`Field`]s so no accessor can hand a caller a bare number for a term that
//! was not observed.
//!
//! **Saturation is the view's; refusal is the account's.** [`BudgetState::spendable`]
//! saturates at zero, because a display and a pre-flight check need a figure
//! and an overspent account has exactly none to give. It authorises nothing:
//! [`BudgetState::affords`] is false for a saturated zero, and
//! [`crate::budget::reserve`] re-reads the file under the account's `flock` and
//! raises [`crate::budget::Refusal::Overspent`] with no spendable figure at
//! all, so the identity `limit = settled + reserved + protected + spendable`
//! never closes on a clamped number.
//!
//! Cost: O(rows) to reduce the reservation rows, three checked additions for
//! `settled` and `outstanding`, and one saturating subtraction chain for
//! `spendable`. No read and no write: a `BudgetState` is built from an
//! already-loaded [`Account`](crate::budget::Account).

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::budget::{Account, MicroUsd, Refusal};
use crate::host::{Completeness, Field, Source, Unknown};

/// Why a budget state carries no figures at all. Every variant is a named
/// refusal of the *read*, so "the surface showed nothing" and "the surface
/// showed zero" cannot be the same line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoFigures {
    /// The record names an account but is not the authority for it: the figures
    /// are in the file `authority` names, and this one carries none.
    NotTheAuthority {
        /// The record that was read.
        path: PathBuf,
        /// The authority record the reader must open instead.
        authority: String,
    },
    /// The file is not there or could not be read. `kind` is the OS error kind,
    /// the same figure [`Refusal::Io`] carries.
    Unreadable {
        /// The record that was named.
        path: PathBuf,
        /// The OS error kind, never an invented `errno`.
        kind: String,
    },
    /// The bytes are not the closed schema, at a 1-based line.
    Malformed {
        /// The record that was read.
        path: PathBuf,
        /// The 1-based line at fault.
        line: usize,
        /// What the reader expected and what it found.
        problem: String,
    },
}

impl fmt::Display for NoFigures {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotTheAuthority { path, authority } => write!(
                f,
                "budget: `{}` is a discovery record; its figures are in `{authority}` and a \
                 missing limit is not a limit of zero",
                path.display()
            ),
            Self::Unreadable { path, kind } => {
                write!(f, "budget: `{}` could not be read ({kind})", path.display())
            }
            Self::Malformed {
                path,
                line,
                problem,
            } => write!(f, "budget: {}:{line}: {problem}", path.display()),
        }
    }
}

impl std::error::Error for NoFigures {}

impl From<Refusal> for NoFigures {
    fn from(refusal: Refusal) -> Self {
        Self::from(&refusal)
    }
}

impl From<&Refusal> for NoFigures {
    fn from(refusal: &Refusal) -> Self {
        match refusal {
            Refusal::Io { path, source_kind } => Self::Unreadable {
                path: path.clone(),
                kind: source_kind.clone(),
            },
            Refusal::NotAuthoritative { path, role } => Self::NotTheAuthority {
                path: path.clone(),
                authority: if *role == "instance" {
                    format!("{} (an `instance` record names it)", path.display())
                } else {
                    format!("a `{role}` record")
                },
            },
            Refusal::Parse {
                path,
                line,
                problem,
            } => Self::Malformed {
                path: path.clone(),
                line: *line,
                problem: problem.clone(),
            },
            other => Self::Malformed {
                path: PathBuf::from("<account>"),
                line: 0,
                problem: other.to_string(),
            },
        }
    }
}

/// The monthly envelope as four readings.
///
/// `limit`, `settled`, `outstanding` and `protected` are
/// [`crate::host::Field`]s rather than `MicroUsd` for one reason: a term that
/// could not be observed must have no number a caller can mistake for an
/// observation. [`BudgetState::unknown`] builds the state a reader has when it
/// has nothing, and its `spendable` is `Unknown` — never `Known(ZERO)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BudgetState {
    /// The monthly limit: the left-hand side of the identity.
    pub limit: Field<MicroUsd>,
    /// Charges already settled, the account total.
    pub settled: Field<MicroUsd>,
    /// Commitments not yet settled: `Σ (held + allocated)` over the rows.
    pub outstanding: Field<MicroUsd>,
    /// The protected reserve: withheld, neither a charge nor a commitment.
    pub protected: Field<MicroUsd>,
}

impl BudgetState {
    /// The four terms of one loaded account, read at `sampled_at`.
    ///
    /// Refuses a record that is not the authority, so the read and the mutation
    /// refuse the same files for the same reason. `sampled_at` is when the
    /// account was read, which is the sampling time of every term here: the
    /// terms are read from one file in one read.
    pub fn of(account: &Account, sampled_at: SystemTime) -> Result<Self, NoFigures> {
        if !account.is_authoritative() {
            return Err(NoFigures::from(&Refusal::NotAuthoritative {
                path: account.path.clone(),
                role: account.header.role.as_str(),
            }));
        }
        let source = Source::File(account.path.to_string_lossy().into_owned());
        let mut outstanding = MicroUsd::ZERO;
        for row in &account.rows {
            outstanding = outstanding
                .checked_add(row.holds())
                .unwrap_or(MicroUsd::new(u64::MAX));
        }
        let settled = account.header.settled;
        Ok(Self {
            limit: Field::known(
                account.header.monthly_limit,
                Completeness::Complete,
                source.clone(),
                sampled_at,
            ),
            settled: Field::known(settled, Completeness::Complete, source.clone(), sampled_at),
            outstanding: Field::known(
                outstanding,
                Completeness::Complete,
                source.clone(),
                sampled_at,
            ),
            protected: Field::known(
                account.header.protected_reserve,
                Completeness::Complete,
                source,
                sampled_at,
            ),
        })
    }

    /// The state a reader has when it could not observe the account at all: four
    /// `Unknown` terms, each naming the file that was tried and the time of the
    /// attempt.
    ///
    /// This is the constructor that makes "the field is missing" and "the field
    /// is zero" different values. Nothing here returns a `MicroUsd`.
    pub fn unknown(path: &Path, sampled_at: SystemTime) -> Self {
        let source = Source::File(path.to_string_lossy().into_owned());
        let term = || Field::unknown(Unknown::Absent, source.clone(), sampled_at);
        Self {
            limit: term(),
            settled: term(),
            outstanding: term(),
            protected: term(),
        }
    }

    /// Load the account at `path` and read its four terms.
    ///
    /// Every failure — a missing file, an unreadable one, a malformed one, a
    /// discovery record — is a [`NoFigures`] refusal that names the file. It is
    /// never a state with zeros in it.
    pub fn open(path: &Path, sampled_at: SystemTime) -> Result<Self, NoFigures> {
        Self::of(&Account::load(path)?, sampled_at)
    }

    /// `limit - settled - outstanding - protected`, saturating at zero, with its
    /// own provenance.
    ///
    /// `Unknown` if any term is `Unknown`: a spendable figure derived from a
    /// term that was not observed is not a figure. Otherwise the figure is
    /// `Known`, `Complete` (all four inputs were read) and `Derived` from the
    /// four terms by name.
    ///
    /// Saturating, not checking, and this does not weaken the accounting: an
    /// overspent account saturates to `Known(ZERO)`, [`affords`](Self::affords)
    /// is false for it, and [`crate::budget::reserve`] raises
    /// [`Refusal::Overspent`] rather than handing out a number.
    pub fn spendable(&self) -> Field<MicroUsd> {
        let (Some(limit), Some(settled), Some(outstanding), Some(protected)) = (
            self.limit.value(),
            self.settled.value(),
            self.outstanding.value(),
            self.protected.value(),
        ) else {
            // The first unobserved term names the file and the attempt time; the
            // figure does not exist, so no source is claimed for it.
            let first = [
                &self.limit,
                &self.settled,
                &self.outstanding,
                &self.protected,
            ]
            .into_iter()
            .find(|field| !field.is_known())
            .expect("a missing term was found above");
            return Field::unknown(Unknown::Absent, first.source().clone(), first.sampled_at());
        };
        let spendable = limit
            .get()
            .saturating_sub(settled.get())
            .saturating_sub(outstanding.get())
            .saturating_sub(protected.get());
        Field::known(
            MicroUsd::new(spendable),
            Completeness::Complete,
            Source::Derived(vec![
                "limit".to_string(),
                "settled".to_string(),
                "outstanding".to_string(),
                "protected".to_string(),
            ]),
            self.limit.sampled_at(),
        )
    }

    /// Whether this reading affords `allowance`, decided from the reading alone.
    ///
    /// `false` when `spendable` is `Unknown`, when the identity does not close —
    /// the account is overspent and no figure here is authoritative, saturated or
    /// not — and when the figure is below the allowance. A zero allowance is
    /// afforded only by an account whose identity closes with room to spare.
    ///
    /// This is a pre-flight reading, not the reservation —
    /// [`crate::budget::reserve`] is the authority and re-reads under the lock.
    pub fn affords(&self, allowance: MicroUsd) -> bool {
        self.balanced() == Some(true)
            && matches!(self.spendable().value(), Some(spendable) if *spendable >= allowance)
    }

    /// The identity as `Some(ok)` when every term was observed, and `None` when
    /// one was not. `None` is not `true`: an unobserved state has not closed.
    ///
    /// `Some(false)` is the overspent account: `saturating_sub` clamped the
    /// figure, so the four terms no longer add back to the limit and no spendable
    /// number is authoritative. That is the state in which
    /// [`crate::budget::Refusal::Overspent`] is raised by every mutation.
    pub fn balanced(&self) -> Option<bool> {
        let (limit, settled, outstanding, protected) = (
            self.limit.value()?,
            self.settled.value()?,
            self.outstanding.value()?,
            self.protected.value()?,
        );
        Some(
            limit
                .checked_sub(*settled)
                .and_then(|x| x.checked_sub(*outstanding))
                .and_then(|x| x.checked_sub(*protected))
                == Some(*self.spendable().value()?),
        )
    }

    /// Every term with its provenance, one line each, for a surface that must
    /// not print an unlabelled number.
    ///
    /// Cost: O(1) — four renders and one.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![
            format!("budget.limit = {}", self.limit.render()),
            format!("budget.settled = {}", self.settled.render()),
            format!("budget.outstanding = {}", self.outstanding.render()),
            format!("budget.protected = {}", self.protected.render()),
        ];
        out.push(format!("budget.spendable = {}", self.spendable().render()));
        out
    }
}
