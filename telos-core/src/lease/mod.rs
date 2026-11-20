//! Resource leases and the one reaper (`docs/ARCHITECTURE.md` §16,
//! `docs/DIRECTION.md` #15).
//!
//! Every lane artefact — a `worktree`, `target`, `scratch`, `spill` or
//! `snapshot` — is leased before it is created and reclaimed by one reaper on
//! owner death or TTL. This module is the *pure* half: the record and the
//! decisions taken over it. It reads no clock, touches no filesystem and probes
//! no process; the caller supplies `created`, `ttl_secs`, the measured `bytes`
//! and the audit `now`. The durable state file and the calls that `stat` and
//! remove a tree are host concerns beside `telos_runtime::budget` and the fleet
//! ledger, not here (`docs/ARCHITECTURE.md` §2).
//!
//! ## The one seam
//!
//! [`Ledger::admit`] is the only constructor of a [`Lease`]. A request whose
//! owner declared no [`LaneBudget`] is an unbounded lane, and a request whose
//! path lies outside its lane's declared root is an artefact created off the
//! seam; both are refused [`Refusal::ResourceUnbounded`], exactly as an off-seam
//! tool call is. A request that would cross the lane's declared `disk_ceiling`
//! suspends with [`Refusal::DiskBudgetExpired`] — the disk sibling of the token
//! budget, never read as success. Two live leases naming one path are refused
//! [`Refusal::LeaseConflict`].
//!
//! ## The reaper
//!
//! [`Ledger::reclaim`] records one reclamation and the bytes it freed.
//! [`Ledger::totals`] reports `allocated_bytes`, `reclaimed_bytes` and
//! `leaked_bytes`; a lease past its TTL and still unreclaimed is a leak, and
//! [`Ledger::audit`] refuses it by name ([`Refusal::Leaked`]) rather than
//! dropping the figure. [`Ledger::unleased`] names observed paths no live lease
//! covers — the detection half of off-seam creation.
//!
//! ## Grade
//!
//! `tested` (the tests below). The admission and byte-accounting functions are
//! an owed `#[pure_core]` candidate; no marker is written yet, because a marker
//! without a `proof/register.toml` row and its control would redden the register
//! gate (`docs/PROOF.md` §2).

use serde::{Deserialize, Serialize};

use crate::store::sha256_hex;

/// The closed set of leased artefacts (`docs/ARCHITECTURE.md` §16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LeaseKind {
    Worktree,
    Target,
    Scratch,
    Spill,
    Snapshot,
}

impl LeaseKind {
    /// The kind as it is recorded and printed.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::Target => "target",
            Self::Scratch => "scratch",
            Self::Spill => "spill",
            Self::Snapshot => "snapshot",
        }
    }
}

/// What the reaper does to release a lease. `Release` frees no bytes of its own
/// (a build slot, a snapshot pointer); `RemoveTree`/`RemoveFile` do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reclaim {
    RemoveTree,
    RemoveFile,
    Release,
}

impl Reclaim {
    /// The action as it is recorded and printed.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RemoveTree => "remove_tree",
            Self::RemoveFile => "remove_file",
            Self::Release => "release",
        }
    }
}

/// A lane's declared disk budget: the root it may lease under and its ceiling in
/// bytes (`docs/ARCHITECTURE.md` §16). A lane with no row here is unbounded and
/// leases nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneBudget {
    /// The session or lane id that owns the budget.
    pub owner: String,
    /// The declared root; a lease path MUST lie under it.
    pub root: String,
    /// The declared ceiling in bytes; crossing it is [`Refusal::DiskBudgetExpired`].
    pub disk_ceiling: u64,
}

/// A request to create one artefact, before it is granted. Pure data: the caller
/// supplies the clock (`created`), the TTL, and the measured (or estimated)
/// `bytes`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseRequest {
    pub owner: String,
    pub kind: LeaseKind,
    pub path: String,
    pub created: u64,
    pub ttl_secs: u64,
    pub reclaim: Reclaim,
    pub bytes: u64,
}

/// A granted lease. Only [`Ledger::admit`] builds one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    /// Content identity of `(owner, kind, path)`.
    pub id: String,
    pub owner: String,
    pub kind: LeaseKind,
    pub path: String,
    pub created: u64,
    pub ttl_secs: u64,
    pub reclaim: Reclaim,
    /// Bytes the caller measured at creation.
    pub allocated: u64,
    /// The creation receipt: a digest over the record above.
    pub receipt: String,
    /// Bytes the reaper freed, once reclaimed.
    pub reclaimed: Option<u64>,
}

impl Lease {
    /// Whether this lease is past its TTL and still unreclaimed at `now`.
    pub const fn due(&self, now: u64) -> bool {
        self.reclaimed.is_none() && now >= self.created.saturating_add(self.ttl_secs)
    }
}

/// The receipt of one reclamation, returned by [`Ledger::reclaim`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReclaimReceipt {
    pub lease: String,
    pub owner: String,
    pub path: String,
    pub kind: LeaseKind,
    /// Bytes freed; a measurement the host supplied, recorded as observed.
    pub bytes: u64,
}

/// The ledger byte figures, loop-visible per `docs/ARCHITECTURE.md` §13. A
/// leak is a figure [`Ledger::audit`] refuses, never a silently dropped one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub allocated_bytes: u64,
    pub reclaimed_bytes: u64,
    pub leaked_bytes: u64,
}

/// A typed refusal. The closed set the lease seam reports, by name, mirroring
/// the fleet fold's `Cause`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// An unbounded lane, or a path outside the lane's declared root: off-seam
    /// creation (`docs/ARCHITECTURE.md` §16).
    ResourceUnbounded { owner: String, path: String },
    /// The request would cross the owner's declared `disk_ceiling`.
    DiskBudgetExpired {
        owner: String,
        ceiling: u64,
        allocated: u64,
        requested: u64,
    },
    /// A live lease already names this path.
    LeaseConflict {
        path: String,
        owner: String,
        holder: String,
    },
    /// No lease with this id.
    NotLeased { id: String },
    /// The lease was already reclaimed.
    AlreadyReclaimed { id: String },
    /// An expired lease the reaper has not reclaimed: a leak, named.
    Leaked { bytes: u64, leases: Vec<String> },
}

impl Refusal {
    /// The machine-readable code, as printed and as carried in `--json`.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ResourceUnbounded { .. } => "resource_unbounded",
            Self::DiskBudgetExpired { .. } => "disk_budget_expired",
            Self::LeaseConflict { .. } => "lease_conflict",
            Self::NotLeased { .. } => "not_leased",
            Self::AlreadyReclaimed { .. } => "already_reclaimed",
            Self::Leaked { .. } => "leaked",
        }
    }
}

/// The lease ledger: declared lane budgets and granted leases. Pure state; the
/// host persists it, this module never does.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    pub budgets: Vec<LaneBudget>,
    pub leases: Vec<Lease>,
}

impl Ledger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Declare a lane's disk budget. Admission for its owner is refused until
    /// this is called.
    pub fn declare(&mut self, budget: LaneBudget) {
        self.budgets.push(budget);
    }

    /// The declared budget for `owner`, if any.
    pub fn budget(&self, owner: &str) -> Option<&LaneBudget> {
        self.budgets.iter().find(|budget| budget.owner == owner)
    }

    /// Bytes currently allocated to one owner's unreclaimed leases.
    pub fn owner_allocated(&self, owner: &str) -> u64 {
        self.leases
            .iter()
            .filter(|lease| lease.owner == owner && lease.reclaimed.is_none())
            .map(|lease| lease.allocated)
            .fold(0u64, u64::saturating_add)
    }

    /// The one admission seam. Grants a [`Lease`] or refuses by name.
    pub fn admit(&mut self, request: LeaseRequest) -> Result<Lease, Refusal> {
        let Some(budget) = self.budget(&request.owner) else {
            return Err(Refusal::ResourceUnbounded {
                owner: request.owner,
                path: request.path,
            });
        };
        if !path_under(&budget.root, &request.path) {
            return Err(Refusal::ResourceUnbounded {
                owner: request.owner,
                path: request.path,
            });
        }
        if let Some(held) = self
            .leases
            .iter()
            .find(|lease| lease.reclaimed.is_none() && lease.path == request.path)
        {
            return Err(Refusal::LeaseConflict {
                path: request.path,
                owner: request.owner,
                holder: held.owner.clone(),
            });
        }
        let allocated = self.owner_allocated(&request.owner);
        if allocated.saturating_add(request.bytes) > budget.disk_ceiling {
            return Err(Refusal::DiskBudgetExpired {
                owner: request.owner,
                ceiling: budget.disk_ceiling,
                allocated,
                requested: request.bytes,
            });
        }
        let id = lease_id(&request.owner, request.kind, &request.path);
        let receipt = lease_receipt(&id, &request);
        let lease = Lease {
            id,
            owner: request.owner,
            kind: request.kind,
            path: request.path,
            created: request.created,
            ttl_secs: request.ttl_secs,
            reclaim: request.reclaim,
            allocated: request.bytes,
            receipt,
            reclaimed: None,
        };
        self.leases.push(lease.clone());
        Ok(lease)
    }

    /// Record one reclamation and the bytes it freed, returning its receipt.
    pub fn reclaim(&mut self, id: &str, bytes: u64) -> Result<ReclaimReceipt, Refusal> {
        let Some(lease) = self.leases.iter_mut().find(|lease| lease.id == id) else {
            return Err(Refusal::NotLeased { id: id.to_string() });
        };
        if lease.reclaimed.is_some() {
            return Err(Refusal::AlreadyReclaimed { id: id.to_string() });
        }
        lease.reclaimed = Some(bytes);
        Ok(ReclaimReceipt {
            lease: lease.id.clone(),
            owner: lease.owner.clone(),
            path: lease.path.clone(),
            kind: lease.kind,
            bytes,
        })
    }

    /// Leases past their TTL and still unreclaimed at `now`.
    pub fn due(&self, now: u64) -> Vec<&Lease> {
        self.leases.iter().filter(|lease| lease.due(now)).collect()
    }

    /// The byte figures at `now`. `allocated_bytes` is everything ever leased;
    /// `reclaimed_bytes` is everything freed; `leaked_bytes` is the part of
    /// `allocated_bytes` due and still unreclaimed.
    pub fn totals(&self, now: u64) -> Totals {
        let mut totals = Totals::default();
        for lease in &self.leases {
            totals.allocated_bytes = totals.allocated_bytes.saturating_add(lease.allocated);
            match lease.reclaimed {
                Some(bytes) => {
                    totals.reclaimed_bytes = totals.reclaimed_bytes.saturating_add(bytes)
                }
                None if lease.due(now) => {
                    totals.leaked_bytes = totals.leaked_bytes.saturating_add(lease.allocated);
                }
                None => {}
            }
        }
        totals
    }

    /// The totals, or [`Refusal::Leaked`] naming an expired unreclaimed lease.
    /// A leak is a refusal, never silence (`docs/ARCHITECTURE.md` §16).
    pub fn audit(&self, now: u64) -> Result<Totals, Refusal> {
        let totals = self.totals(now);
        if totals.leaked_bytes == 0 {
            return Ok(totals);
        }
        Err(Refusal::Leaked {
            bytes: totals.leaked_bytes,
            leases: self.due(now).iter().map(|lease| lease.id.clone()).collect(),
        })
    }

    /// Observed paths no live lease names: the artefacts a census found created
    /// off the seam.
    pub fn unleased<'a>(&self, observed: &'a [String]) -> Vec<&'a String> {
        observed
            .iter()
            .filter(|path| {
                !self
                    .leases
                    .iter()
                    .any(|lease| lease.reclaimed.is_none() && lease.path.as_str() == path.as_str())
            })
            .collect()
    }
}

/// Whether `path` lies under `root`. Pure string containment: the host MUST
/// canonicalize a real path before admission, and a `..` segment is refused
/// because this predicate cannot resolve it (the OS mapping is a named trust
/// boundary, `docs/TRUST.md`).
fn path_under(root: &str, path: &str) -> bool {
    if root.is_empty() || path.is_empty() || path.split('/').any(|segment| segment == "..") {
        return false;
    }
    let root = root.trim_end_matches('/');
    if root.is_empty() {
        // Filesystem root `/`: every absolute path is under it.
        return path.starts_with('/');
    }
    path == root || path.starts_with(&format!("{root}/"))
}

/// Content identity of a lease: stable across a re-lease of the same artefact.
fn lease_id(owner: &str, kind: LeaseKind, path: &str) -> String {
    sha256_hex(format!("lease\0{owner}\0{}\0{path}", kind.as_str()).as_bytes())
}

/// The creation receipt: a digest binding the identity to the record's facts.
fn lease_receipt(id: &str, request: &LeaseRequest) -> String {
    sha256_hex(
        format!(
            "receipt\0{id}\0{}\0{}\0{}\0{}",
            request.created,
            request.ttl_secs,
            request.bytes,
            request.reclaim.as_str()
        )
        .as_bytes(),
    )
}

#[cfg(test)]
mod tests;
