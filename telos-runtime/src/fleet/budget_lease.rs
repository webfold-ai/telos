//! A fleet lease bound to a budget reservation (`docs/DIAGNOSTICS.md` §7.4).
//!
//! [`crate::budget`] owns the money and [`super::tick`] owns the lease. This
//! module is the seam between them, and it is one direction only: a launch
//! *route* — the thing that spends — is reached through [`BudgetedLaunch`],
//! and that type cannot call the route without a [`ReservationGrant`].
//!
//! - **Reserve before launch.** [`reserve_for_launch`] calls
//!   [`crate::budget::reserve`] under the account's `flock`, so the allowance is
//!   durable before any route is reached. Two supervisors racing for the last
//!   affordable allowance produce one grant between them and one named refusal
//!   for the other.
//! - **No route without a reservation.** [`require`] is the enforcement point:
//!   `None` is [`LeaseRefusal::NoReservation`], naming the task. [`BudgetedLaunch`]
//!   calls it before the route and turns the refusal into
//!   [`LaunchError::Budget`], which the tick records as
//!   [`BlockerCause::BudgetRefused`] and which releases the lease — so a launch
//!   that could not be afforded keeps no lease and reaches no route.
//! - **An integrated lease settles.** [`settle_on_integration`] moves the charge
//!   into the settled total and returns the unused allowance;
//!   [`release_after_refusal`] returns what was never drawn, for a named reason.
//!   Neither is reachable by silence: both are named calls a caller makes with a
//!   grant in hand.
//! - **A settlement outlives its grant.** A grant lives in the tick that reserved
//!   it, so [`settle_reserved`] settles by the durable `r-<digits>` id a later
//!   process reads off the `taken` ledger row — the integrator, or a supervisor
//!   restarted after a crash. It adds no way to *take* a reservation: a grant
//!   still comes only from [`reserve_for_launch`], and the row's task is checked
//!   before it is charged.
//! - **Unknown is not zero.** `Usage::Unknown` through [`settle_on_integration`]
//!   or [`settle_reserved`] settles nothing and leaves the whole commitment
//!   standing, exactly as [`crate::budget::settle`] does for a direct caller.
//!
//! Cost: one `flock` + one re-read + one atomic write per [`reserve_for_launch`],
//! [`settle_on_integration`] and [`release_after_refusal`] — the same O(rows)
//! reduce plus O(bytes) write the account module documents. [`BudgetedLaunch`]
//! holds one [`Account`] and one grant set, so a tick's cost is linear in the
//! number of launches it took.

use std::fmt;
use std::path::PathBuf;

use crate::budget::{
    self, Account, MicroUsd, RateCard, Refusal, ReleaseOutcome, SettleOutcome, Usage,
};
use crate::budget_view::NoFigures;

use super::tick::{BlockerCause, LaunchError, LaunchRequest};

/// A reservation that exists on disk and authorises exactly one launch of
/// exactly one task.
///
/// There is no public constructor. The only value of this type is the one
/// [`reserve_for_launch`] returns after [`crate::budget::reserve`] has written
/// the row, so a caller cannot hand a launch a reservation it did not take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReservationGrant {
    /// The account record holding the reservation.
    account: PathBuf,
    /// The reservation row id, `r-<digits>`.
    id: String,
    /// The task the allowance belongs to.
    task: String,
    /// The bounded amount reserved before the launch.
    allowance: MicroUsd,
    /// The card frozen into the row, `None` when the price was missing.
    price: Option<RateCard>,
}

impl ReservationGrant {
    /// The account record holding this reservation.
    pub fn account(&self) -> &PathBuf {
        &self.account
    }

    /// The reservation row id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The task the allowance belongs to.
    pub fn task(&self) -> &str {
        &self.task
    }

    /// The bounded amount reserved before the launch.
    pub fn allowance(&self) -> MicroUsd {
        self.allowance
    }

    /// The card frozen into the row. `None` means the price was missing at
    /// reserve time, and the reservation cannot be allocated against — it is not
    /// priced at zero.
    pub fn price(&self) -> Option<RateCard> {
        self.price
    }
}

/// Why a lease could not be bound to a reservation. Every variant names the
/// task or the account and the figure it was refused against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeaseRefusal {
    /// A launch route was reached with no reservation bound to it. The task is
    /// named: this is the refusal a launch without a reservation gets.
    NoReservation {
        /// The task whose route was reached.
        task: String,
    },
    /// The account refused the reservation or the settlement. The inner
    /// [`Refusal`] names the figures.
    Budget(Refusal),
    /// The account record could not be read as a budget: a discovery record, an
    /// unreadable file or a malformed one. Never read as zero spendable.
    State(NoFigures),
}

impl LeaseRefusal {
    /// The closed-set blocker cause this refusal records: `budget_refused:
    /// <message>`, read back by [`crate::fleet_ledger::fold_ledger`].
    pub fn cause(&self) -> BlockerCause {
        BlockerCause::BudgetRefused(self.to_string())
    }
}

impl fmt::Display for LeaseRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoReservation { task } => write!(
                f,
                "lease `{task}` was launched with no budget reservation: reserve before launch \
                 (docs/DIAGNOSTICS.md §7.4)"
            ),
            Self::Budget(refusal) => write!(f, "{refusal}"),
            Self::State(refusal) => write!(f, "{refusal}"),
        }
    }
}

impl std::error::Error for LeaseRefusal {}

impl From<Refusal> for LeaseRefusal {
    fn from(refusal: Refusal) -> Self {
        Self::Budget(refusal)
    }
}

impl From<NoFigures> for LeaseRefusal {
    fn from(refusal: NoFigures) -> Self {
        Self::State(refusal)
    }
}

impl From<LeaseRefusal> for LaunchError {
    fn from(refusal: LeaseRefusal) -> Self {
        Self::Budget(refusal)
    }
}

/// Reserve `request`'s bounded allowance, durably, before its launch route is
/// reached.
///
/// The account is re-read under its own `flock`, so the caller's copy may be
/// stale and a second supervisor may have reserved since. When the allowance
/// exceeds the spendable figure under the lock the reservation is refused and
/// nothing is written: [`Refusal::InsufficientSpendable`] names the requested
/// figure and the spendable figure observed under the lock.
pub fn reserve_for_launch(
    account: &mut Account,
    request: &LaunchRequest,
    allowance: MicroUsd,
    price: Option<RateCard>,
) -> Result<ReservationGrant, LeaseRefusal> {
    let row = budget::reserve(account, &request.task, allowance, price)?;
    Ok(ReservationGrant {
        account: account.path.clone(),
        id: row.id,
        task: row.task,
        allowance: row.allowance,
        price: row.price,
    })
}

/// The enforcement point: a launch route is reached only with a reservation.
///
/// `None` is [`LeaseRefusal::NoReservation`] naming the task, and a grant for a
/// different task is refused the same way — a reservation belongs to the task it
/// was reserved for and to no other.
pub fn require<'a>(
    request: &LaunchRequest,
    reservation: Option<&'a ReservationGrant>,
) -> Result<&'a ReservationGrant, LeaseRefusal> {
    match reservation {
        Some(grant) if grant.task == request.task => Ok(grant),
        _ => Err(LeaseRefusal::NoReservation {
            task: request.task.clone(),
        }),
    }
}

/// Settle an integrated lease: the charge moves into the settled total and the
/// unused allowance returns to spendable.
///
/// `Usage::Unknown` settles nothing, marks the row `unresolved` and leaves the
/// whole commitment standing until a later call supplies the figure. It is not
/// released by silence and it is never priced at zero.
pub fn settle_on_integration(
    account: &mut Account,
    grant: &ReservationGrant,
    usage: Usage,
) -> Result<SettleOutcome, LeaseRefusal> {
    budget::settle(bind(account, grant)?, &grant.id, usage).map_err(LeaseRefusal::Budget)
}

/// Settle a reservation named by its durable `r-<digits>` id, with no grant in
/// hand.
///
/// [`settle_on_integration`] needs a [`ReservationGrant`], and the only value of
/// that type is the one [`reserve_for_launch`] returned inside the tick that
/// reserved — so it is gone when the tick returns, and no public constructor can
/// bring it back. This is the settlement entry for everything that runs in a
/// *later* process: the integrator, and a supervisor restarted after a crash. It
/// resolves `id` against `account` as loaded, checks that the row belongs to
/// `task`, then calls [`crate::budget::settle`] — the same primitive
/// `settle_on_integration` calls, so every refusal below is inherited rather than
/// re-derived:
///
/// | condition | refusal |
/// |---|---|
/// | the row exists and was reserved for another task | [`LeaseRefusal::NoReservation`] naming `task` |
/// | no row carries `id` | [`LeaseRefusal::Budget`]([`Refusal::UnknownReservation`]) naming `id` |
/// | the row is terminal | [`LeaseRefusal::Budget`]([`Refusal::NotOpen`]) naming the disposition |
/// | `Usage::Known` at a card the row does not hold | [`LeaseRefusal::Budget`]([`Refusal::PriceUnknown`]) |
/// | `Usage::Known` above what was drawn | [`LeaseRefusal::Budget`]([`Refusal::ChargeExceedsAllocated`]) |
/// | the record may not be mutated | [`LeaseRefusal::Budget`]([`Refusal::NotAuthoritative`]) |
///
/// `Usage::Unknown` moves nothing and leaves the whole commitment outstanding,
/// exactly as it does for [`settle_on_integration`]: an unreported figure is not a
/// figure of zero and is never released by silence. A later call with the figure
/// is the reconciliation.
///
/// The attribution check reads the caller's copy, which [`crate::budget::settle`]
/// then re-reads under its `flock`. That is not a stale read: `reserve` is the
/// only operation that writes a row's `task` and it only appends, so a row's task
/// cannot change between the check and the mutation. `disposition` *can* change
/// under the lock, and a concurrent settlement of the same row is refused there
/// by [`Refusal::NotOpen`] — settlement is idempotent by refusal, so a duplicated
/// integrate cannot double-charge.
///
/// Cost: one O(rows) find on the caller's copy, then the O(rows) re-read, find
/// and O(bytes) write [`crate::budget::settle`] documents — one `flock` and one
/// atomic write, twice the arithmetic of [`settle_on_integration`] and the same
/// IO.
pub fn settle_reserved(
    account: &mut Account,
    task: &str,
    id: &str,
    usage: Usage,
) -> Result<SettleOutcome, LeaseRefusal> {
    // The row the caller claims, and the task it was reserved for. A row for
    // another task is refused here rather than settled: a reservation is not a
    // bearer token, exactly as in `require`.
    if let Some(row) = account.row(id) {
        if row.task != task {
            return Err(LeaseRefusal::NoReservation {
                task: task.to_string(),
            });
        }
    }
    // Every other refusal — unknown id, terminal row, unpriced, above allocated,
    // not authoritative — comes from `budget::settle` unchanged.
    budget::settle(account, id, usage).map_err(LeaseRefusal::Budget)
}

/// Return what a reservation never drew, for a named reason.
///
/// With nothing drawn the unallocated remainder returns. With a drawn allowance
/// outstanding, [`crate::budget::release`] returns nothing and marks the row
/// `unresolved`: a refused launch says the route was not taken, which is not a
/// statement that the requests already made were free.
pub fn release_after_refusal(
    account: &mut Account,
    grant: &ReservationGrant,
    reason: budget::ReleaseReason,
) -> Result<ReleaseOutcome, LeaseRefusal> {
    budget::release(bind(account, grant)?, &grant.id, reason).map_err(LeaseRefusal::Budget)
}

/// The launch route a [`BudgetedLaunch`] reaches: the one step that can spend,
/// and the one that can reach the provider. It is handed the reservation that
/// authorises the launch, so a route cannot be handed a launch it did not pay
/// for.
pub type Route<'a> =
    dyn FnMut(&LaunchRequest, &ReservationGrant) -> Result<Option<String>, LaunchError> + 'a;

/// The launch path with the budget bound in: reserve, require, then the route.
///
/// `call` has the signature [`crate::fleet::tick_with_ledger`] asks of its
/// launch closure, so `&mut BudgetedLaunch` *is* the launch parameter of a tick
/// and no wrapper is needed. The order is fixed:
///
/// 1. [`reserve_for_launch`] — the allowance is durable, or the launch is
///    refused by name and no route is called;
/// 2. [`require`] — the grant is checked against the request, so a grant for
///    another task cannot authorise this one;
/// 3. the route — the only step that can spend, and the only step that can
///    reach the provider.
///
/// A refused step returns [`LaunchError::Budget`], which the tick records as a
/// named blocker and which releases the lease. Every grant taken is kept, so a
/// caller settles or releases them by name afterwards.
pub struct BudgetedLaunch<'a> {
    account: &'a mut Account,
    allowance: MicroUsd,
    price: Option<RateCard>,
    route: &'a mut Route<'a>,
    grants: Vec<ReservationGrant>,
}

impl<'a> BudgetedLaunch<'a> {
    /// Bind `account` and a per-launch allowance to a launch route.
    pub fn new(
        account: &'a mut Account,
        allowance: MicroUsd,
        price: Option<RateCard>,
        route: &'a mut Route<'a>,
    ) -> Self {
        Self {
            account,
            allowance,
            price,
            route,
            grants: Vec::new(),
        }
    }

    /// One launch: reserve, require, then call the route.
    pub fn call(&mut self, request: &LaunchRequest) -> Result<Option<String>, LaunchError> {
        let grant = reserve_for_launch(self.account, request, self.allowance, self.price)?;
        // A grant that does not bind this task is released rather than left
        // outstanding: it was taken for a launch that is not happening.
        if let Err(refusal) = require(request, Some(&grant)) {
            let _ = release_after_refusal(self.account, &grant, budget::ReleaseReason::Abandoned);
            return Err(LaunchError::Budget(refusal));
        }
        let session = (self.route)(request, &grant);
        self.grants.push(grant);
        session
    }

    /// Every grant taken, in launch order. The caller settles or releases these
    /// by name; none is released by silence.
    pub fn grants(&self) -> &[ReservationGrant] {
        &self.grants
    }

    /// The grant for `task`, when this path took one.
    pub fn grant_for(&self, task: &str) -> Option<&ReservationGrant> {
        self.grants.iter().find(|grant| grant.task == task)
    }

    /// The account every grant was taken against.
    pub fn account(&mut self) -> &mut Account {
        self.account
    }
}

/// The tick-facing launch closure over `binding`: exactly
/// [`BudgetedLaunch::call`], with the signature
/// [`crate::fleet::tick_with_ledger`] asks of its launch parameter.
///
/// It borrows the binding for the tick's duration, so a caller that also wants
/// the grants afterwards ends that borrow — a scope, or a drop — before reading
/// [`BudgetedLaunch::grants`].
pub fn budgeted_launch<'s, 'a>(
    binding: &'s mut BudgetedLaunch<'a>,
) -> impl FnMut(&LaunchRequest) -> Result<Option<String>, LaunchError> + use<'s, 'a> {
    move |request| binding.call(request)
}

/// A grant is only spendable against the account it was taken on. A handle
/// loaded from a different path is refused by name rather than charged against
/// the account the caller happens to hold.
fn bind<'a>(
    account: &'a mut Account,
    grant: &ReservationGrant,
) -> Result<&'a mut Account, LeaseRefusal> {
    if account.path == grant.account {
        Ok(account)
    } else {
        Err(LeaseRefusal::State(NoFigures::NotTheAuthority {
            path: account.path.clone(),
            authority: grant.account.to_string_lossy().into_owned(),
        }))
    }
}
