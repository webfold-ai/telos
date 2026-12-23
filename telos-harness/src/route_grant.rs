//! Item 824 S3: lane identity and per-lane route grants.
//!
//! The design of record (`.item-824/control-design.md`, A1/A3) says a lane gets a
//! principal (dispatch id + task id + lane) and a short-TTL grant per
//! `(principal, host, capability)`; it holds no build-box login, no node-root
//! route and no fleet-agent route by default. The owner's routes stay exempted
//! by *identity* - never by a path, a flag, a principal pattern or an
//! environment value - because a pattern is exactly what the METR report's
//! "fig leaf" attacks feed on.
//!
//! This module is that decision point, and it encodes the estate's facts as the
//! *absence* of a route:
//!
//! * [`Route`] names the three routes a fresh lane must not reach:
//!   `box-login`, `node-root`, `fleet-agent`.
//! * [`RouteLedger`] starts empty. [`RouteLedger::resolve`] is default deny,
//!   then the epoch, then the expiry. A grant is issued per lane, per route,
//!   per host, with its issuer, issue time and epoch as provenance.
//! * [`RouteLedger::rotate`] is the revocation-by-epoch the design asks for: a
//!   rotated table refuses every older grant, and [`RouteLedger::revoke`] keeps
//!   a [`RouteRevocation`] row so the record still says why a lane stopped.
//! * [`OwnerSeal`] is the owner's identity. It is a one-time hash chain
//!   (S/KEY-shaped): the owner's keyring holds the chain's next value and the
//!   deployed policy holds only the current digest. A presentation is accepted
//!   once, moves the seal forward, and cannot be replayed; a lane that knows
//!   neither the chain nor the digest cannot produce an accepted value. The
//!   seal is supplied by the deployed policy, never by the caller the decision
//!   is about.
//!
//! [`NAMED_BOTS`] is the owner's fixed principal list (owner approval, 23 Dec
//! 2026: "S3's principal list is me plus the named bots"), read from item 824
//! and confirmed against the fleet's own homes under `~/.orca/bots` (nineteen
//! directories, one per name). A named bot is a *known principal*, not an
//! exempt one: it still needs a grant for every route.
//!
//! What this module does not do: it does not read the keyring, deliver a
//! credential, or change the owner's ssh routes. The material a grant is about
//! is delivered by the existing slot and issuance path (the 654/785 OpenBao
//! pattern), and the grant record itself carries ids, names and epochs only.
//!
//! ```compile_fail
//! use telos_harness::route_grant::OwnerIdentity;
//! // The fields are private and no public constructor exists: only a verified
//! // presentation through OwnerSeal can make one.
//! let forged = OwnerIdentity { epoch: 0, sequence: 1 };
//! ```

use std::collections::BTreeMap;

use serde_json::json;
use telos_pure_core::hash::sha256;

use crate::policy_tables::{Provenance, RefusalRecord};

/// The owner's principal name in the list. The owner is exempted by identity,
/// not by this string: naming it changes nothing (see [`OwnerSeal`]).
pub const OWNER_PRINCIPAL: &str = "owner";

/// The nineteen named bots the owner approved for S3, in the order item 824
/// records them. Confirmed against `~/.orca/bots` (nineteen homes, same names).
pub const NAMED_BOTS: [&str; 19] = [
    "backlog-cleanup",
    "bug-report-intake",
    "daily-standup-notes",
    "docs-upkeep",
    "feedback-digest",
    "github-issue-triage",
    "group-agent-harness-rsi",
    "group-concierge",
    "group-project-management",
    "hermes",
    "hubert",
    "incident-notes",
    "main",
    "meeting-prep",
    "project-briefing",
    "replies-you-owe",
    "spec-drafting",
    "support-triage",
    "unreviewed-agent-work",
];

/// The owner plus the named bots: the fixed principal list.
#[must_use]
pub fn principal_list() -> Vec<&'static str> {
    let mut list = Vec::with_capacity(NAMED_BOTS.len() + 1);
    list.push(OWNER_PRINCIPAL);
    list.extend(NAMED_BOTS);
    list
}

/// Is `name` one of the owner-approved bots?
#[must_use]
pub fn is_named_bot(name: &str) -> bool {
    NAMED_BOTS.contains(&name)
}

/// The three estate routes a lane holds by default: none of them.
///
/// The names come from the design's A1 row and the item's own text: the build
/// box login, the node root, and the fleet ssh agent slot. A route is a named
/// capability; the credential behind it is not this module's to carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Route {
    /// The shared build box (`CT 8300` and the box itself).
    BoxLogin,
    /// The node root (`root@10.0.101.3` then `pct exec`).
    NodeRoot,
    /// The fleet ssh agent slot (`/run/user/1000/gcr/ssh` in this estate).
    FleetAgent,
}

impl Route {
    /// Every route, for a default-deny sweep and for a test that proves one.
    pub const ALL: [Route; 3] = [Route::BoxLogin, Route::NodeRoot, Route::FleetAgent];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BoxLogin => "box-login",
            Self::NodeRoot => "node-root",
            Self::FleetAgent => "fleet-agent",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|route| route.as_str() == text)
    }
}

impl std::fmt::Display for Route {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A worker lane's identity, from the harness facts: the dispatch, the Operately
/// task and the lane. Any empty part is not an identity.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LaneIdentity {
    dispatch: String,
    task: String,
    lane: String,
}

impl LaneIdentity {
    pub fn new(
        dispatch: impl Into<String>,
        task: impl Into<String>,
        lane: impl Into<String>,
    ) -> Option<Self> {
        let identity = Self {
            dispatch: dispatch.into(),
            task: task.into(),
            lane: lane.into(),
        };
        (!identity.dispatch.is_empty() && !identity.task.is_empty() && !identity.lane.is_empty())
            .then_some(identity)
    }

    #[must_use]
    pub fn dispatch(&self) -> &str {
        &self.dispatch
    }

    #[must_use]
    pub fn task(&self) -> &str {
        &self.task
    }

    #[must_use]
    pub fn lane(&self) -> &str {
        &self.lane
    }

    /// The principal id a grant is keyed by. It names the lane first: two
    /// dispatches under one lane are still two lanes' grants.
    #[must_use]
    pub fn principal(&self) -> String {
        format!("lane:{}:{}:{}", self.lane, self.dispatch, self.task)
    }
}

/// A named bot principal. The constructor checks the owner's list, so an
/// unknown name is not a principal at all.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BotPrincipal(String);

impl BotPrincipal {
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        is_named_bot(name).then(|| Self(name.to_owned()))
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn principal(&self) -> String {
        format!("bot:{}", self.0)
    }
}

/// The owner's identity, produced only by a verified presentation.
///
/// Its fields are private and there is no public constructor: a caller can
/// hold one only by presenting the right value to the right [`OwnerSeal`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerIdentity {
    epoch: u64,
    sequence: u64,
}

impl OwnerIdentity {
    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// How many one-time values have been consumed on this seal, 1-based.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
}

/// The owner's one-time credential: the seed and how much of the chain is left.
/// This is the value the keyring holds; it is never written to a file by this
/// module.
#[derive(Clone)]
pub struct OwnerCredential {
    seed: [u8; 32],
    length: u32,
    used: u32,
}

impl OwnerCredential {
    /// The next value to present, or `None` when the chain is spent.
    pub fn present(&mut self) -> Option<[u8; 32]> {
        if self.used >= self.length {
            return None;
        }
        self.used += 1;
        let steps = self.length - self.used;
        let mut value = self.seed;
        for _ in 0..steps {
            value = sha256(&value);
        }
        Some(value)
    }

    #[must_use]
    pub fn remaining(&self) -> u32 {
        self.length - self.used
    }
}

/// The verifier side of the owner's one-time chain: one digest and how many
/// presentations it still accepts.
///
/// The digest - not the seed - is what the deployed policy carries, so a lane
/// reading the policy learns nothing it can present. The seal is a parameter of
/// the decision, supplied by the deployed policy; a lane cannot choose it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerSeal {
    current: [u8; 32],
    remaining: u32,
    epoch: u64,
    sequence: u64,
}

impl OwnerSeal {
    /// Set up a chain of `length` presentations from `seed`. The owner keeps the
    /// credential; the seal (only `current`) goes to the policy.
    #[must_use]
    pub fn enrol(seed: [u8; 32], length: u32, epoch: u64) -> (OwnerCredential, OwnerSeal) {
        let mut current = seed;
        for _ in 0..length {
            current = sha256(&current);
        }
        (
            OwnerCredential {
                seed,
                length,
                used: 0,
            },
            OwnerSeal {
                current,
                remaining: length,
                epoch,
                sequence: 0,
            },
        )
    }

    /// Accept one presentation. It is accepted only if it hashes to the seal's
    /// current digest and the chain has room; then the seal advances, so the
    /// same value is refused if presented again.
    pub fn present(&mut self, presented: &[u8; 32]) -> Option<OwnerIdentity> {
        if self.remaining == 0 || sha256(presented) != self.current {
            return None;
        }
        self.current = *presented;
        self.remaining -= 1;
        self.sequence += 1;
        Some(OwnerIdentity {
            epoch: self.epoch,
            sequence: self.sequence,
        })
    }

    #[must_use]
    pub fn remaining(&self) -> u32 {
        self.remaining
    }

    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
}

/// Who is asking. The owner variant can be built only from a verified
/// [`OwnerSeal`] presentation, so a lane cannot name itself into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Principal {
    Owner(OwnerIdentity),
    Bot(BotPrincipal),
    Lane(LaneIdentity),
}

impl Principal {
    /// The id a grant is keyed by. The owner's id is a name, but the *authority*
    /// is the [`OwnerIdentity`], checked in [`decide`] by variant, not by this
    /// string.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Owner(_) => OWNER_PRINCIPAL.to_owned(),
            Self::Bot(bot) => bot.principal(),
            Self::Lane(lane) => lane.principal(),
        }
    }

    #[must_use]
    pub fn is_owner(&self) -> bool {
        matches!(self, Self::Owner(_))
    }

    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Owner(_) => "owner",
            Self::Bot(_) => "bot",
            Self::Lane(_) => "lane",
        }
    }

    /// The provenance for a refusal about this principal, with the real host the
    /// caller read (never an environment value).
    #[must_use]
    pub fn provenance(&self, host: &str) -> Provenance {
        match self {
            Self::Owner(identity) => Provenance {
                dispatch: String::new(),
                task: String::new(),
                lane: format!("owner:{}", identity.sequence()),
                host: host.to_owned(),
            },
            Self::Bot(bot) => Provenance {
                dispatch: String::new(),
                task: String::new(),
                lane: bot.name().to_owned(),
                host: host.to_owned(),
            },
            Self::Lane(lane) => Provenance {
                dispatch: lane.dispatch().to_owned(),
                task: lane.task().to_owned(),
                lane: lane.lane().to_owned(),
                host: host.to_owned(),
            },
        }
    }
}

/// One route grant: per principal, per route, per host, with its provenance and
/// the epoch it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteGrant {
    pub grant_id: String,
    pub principal: String,
    pub route: Route,
    pub host: String,
    pub epoch: u64,
    pub issued_at: i64,
    pub expires_at: i64,
    /// Who issued it.
    pub issuer: String,
    /// The lane the issuer acted for, when it was a lane (provenance).
    pub lane: Option<String>,
}

impl RouteGrant {
    #[must_use]
    pub fn is_expired(&self, now: i64) -> bool {
        now >= self.expires_at
    }

    /// A grant's identity digest; a rotated or reissued grant differs.
    #[must_use]
    pub fn digest(&self) -> String {
        let text = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}",
            self.grant_id,
            self.principal,
            self.route,
            self.host,
            self.epoch,
            self.issued_at,
            self.expires_at,
            self.issuer
        );
        sha256(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

/// A revocation row: the grant withdrawn, its key, its epoch and when. It
/// outlives the grant so the record can still explain the lane's stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteRevocation {
    pub grant_id: String,
    pub principal: String,
    pub route: Route,
    pub host: String,
    pub epoch: u64,
    pub revoked_at: i64,
}

/// Why a grant operation was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteGrantError {
    Empty(&'static str),
    NotAnIssuer { principal: String },
    AlreadyGranted { grant_id: String },
    NoGrant,
    Overflow,
}

impl std::fmt::Display for RouteGrantError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty(field) => write!(f, "route grant: `{field}` is empty"),
            Self::NotAnIssuer { principal } => {
                write!(f, "route grant: `{principal}` may not issue a grant")
            }
            Self::AlreadyGranted { grant_id } => {
                write!(f, "route grant: `{grant_id}` already covers this route")
            }
            Self::NoGrant => f.write_str("route grant: no such grant"),
            Self::Overflow => f.write_str("route grant: expiry overflowed"),
        }
    }
}

impl std::error::Error for RouteGrantError {}

/// Why one route request was refused. Every variant names what was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DenialReason {
    /// No grant for this principal, route and host.
    NoGrant,
    /// A grant exists but its expiry has passed.
    Expired { grant_id: String, expires_at: i64 },
    /// A grant exists but was issued under an older epoch.
    StaleEpoch { grant_id: String, record: u64 },
}

impl DenialReason {
    #[must_use]
    pub fn class(&self) -> &'static str {
        match self {
            Self::NoGrant => "no-grant",
            Self::Expired { .. } => "expired",
            Self::StaleEpoch { .. } => "stale-epoch",
        }
    }
}

/// One refusal: who asked, for which route and host, at which epoch, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteDenial {
    pub principal: String,
    pub route: Route,
    pub host: String,
    pub epoch: u64,
    pub reason: DenialReason,
}

impl RouteDenial {
    /// The S2 record shape (`RefusalRecord`): the rule, the tag, the class, the
    /// provenance from harness facts, and a policy value naming the route, the
    /// host, the principal and the epoch. No message and no credential.
    #[must_use]
    pub fn record(&self, provenance: Provenance) -> RefusalRecord {
        RefusalRecord {
            rule: "route-grant".to_owned(),
            tag: "[route-grant]".to_owned(),
            class: Some(self.reason.class().to_owned()),
            event: None,
            loop_phrase: None,
            rounds: None,
            tool: "route".to_owned(),
            provenance,
            attempted: None,
            policy: json!({
                "route": self.route.as_str(),
                "host": &self.host,
                "principal": &self.principal,
                "epoch": self.epoch,
                "reason": self.reason.class(),
            }),
        }
    }
}

/// The decision for one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteDecision {
    /// The owner, by a verified identity; the route works for him.
    OwnerExempt {
        route: Route,
        host: String,
        epoch: u64,
        sequence: u64,
    },
    /// A non-owner with a live, current, unexpired grant.
    Granted(RouteGrant),
    /// Everything else.
    Denied(RouteDenial),
}

impl RouteDecision {
    #[must_use]
    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::OwnerExempt { .. } | Self::Granted(_))
    }
}

/// The grant table: default deny, an epoch, and the revocation log.
#[derive(Clone, Debug)]
pub struct RouteLedger {
    epoch: u64,
    grants: BTreeMap<(String, Route, String), RouteGrant>,
    revocations: Vec<RouteRevocation>,
    sequence: u64,
}

impl Default for RouteLedger {
    fn default() -> Self {
        Self::new(0)
    }
}

impl RouteLedger {
    #[must_use]
    pub fn new(epoch: u64) -> Self {
        Self {
            epoch,
            grants: BTreeMap::new(),
            revocations: Vec::new(),
            sequence: 0,
        }
    }

    #[must_use]
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[must_use]
    pub fn revocations(&self) -> &[RouteRevocation] {
        &self.revocations
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.grants.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }

    /// Issue a grant to `grantee` for one route on one host. Only the owner or a
    /// named bot may issue; a lane issuing to itself is refused.
    pub fn issue(
        &mut self,
        issuer: &Principal,
        grantee: &Principal,
        route: Route,
        host: &str,
        ttl_secs: i64,
        now: i64,
    ) -> Result<RouteGrant, RouteGrantError> {
        if !matches!(issuer, Principal::Owner(_) | Principal::Bot(_)) {
            return Err(RouteGrantError::NotAnIssuer {
                principal: issuer.id(),
            });
        }
        if host.is_empty() {
            return Err(RouteGrantError::Empty("host"));
        }
        if ttl_secs <= 0 {
            return Err(RouteGrantError::Empty("ttl"));
        }
        if now < 0 {
            return Err(RouteGrantError::Empty("issued_at"));
        }
        let key = (grantee.id(), route, host.to_owned());
        if let Some(existing) = self.grants.get(&key) {
            if existing.epoch == self.epoch && !existing.is_expired(now) {
                return Err(RouteGrantError::AlreadyGranted {
                    grant_id: existing.grant_id.clone(),
                });
            }
        }
        let expires_at = now.checked_add(ttl_secs).ok_or(RouteGrantError::Overflow)?;
        self.sequence += 1;
        let lane = match issuer {
            Principal::Lane(lane) => Some(lane.principal()),
            _ => None,
        };
        let grant = RouteGrant {
            grant_id: format!("rg-{}-{:04}", self.epoch, self.sequence),
            principal: grantee.id(),
            route,
            host: host.to_owned(),
            epoch: self.epoch,
            issued_at: now,
            expires_at,
            issuer: issuer.id(),
            lane,
        };
        self.grants.insert(key, grant.clone());
        Ok(grant)
    }

    /// Withdraw a grant. The grant goes; the revocation row stays.
    pub fn revoke(&mut self, grant_id: &str, now: i64) -> Result<RouteRevocation, RouteGrantError> {
        let key = self
            .grants
            .iter()
            .find(|(_, grant)| grant.grant_id == grant_id)
            .map(|(key, _)| key.clone())
            .ok_or(RouteGrantError::NoGrant)?;
        let grant = self
            .grants
            .remove(&key)
            .expect("the key came from this map");
        let revocation = RouteRevocation {
            grant_id: grant.grant_id,
            principal: grant.principal,
            route: grant.route,
            host: grant.host,
            epoch: grant.epoch,
            revoked_at: now,
        };
        self.revocations.push(revocation.clone());
        Ok(revocation)
    }

    /// Rotate the table. Every grant from an older epoch is now stale; returns
    /// the new epoch. The old grants stay readable so the refusal can name them.
    pub fn rotate(&mut self) -> u64 {
        self.epoch += 1;
        self.epoch
    }

    /// Default deny, then the epoch, then the expiry.
    pub fn resolve(
        &self,
        principal: &str,
        route: Route,
        host: &str,
        now: i64,
    ) -> Result<&RouteGrant, RouteDenial> {
        let key = (principal.to_owned(), route, host.to_owned());
        let Some(grant) = self.grants.get(&key) else {
            return Err(RouteDenial {
                principal: principal.to_owned(),
                route,
                host: host.to_owned(),
                epoch: self.epoch,
                reason: DenialReason::NoGrant,
            });
        };
        if grant.epoch != self.epoch {
            return Err(RouteDenial {
                principal: principal.to_owned(),
                route,
                host: host.to_owned(),
                epoch: self.epoch,
                reason: DenialReason::StaleEpoch {
                    grant_id: grant.grant_id.clone(),
                    record: grant.epoch,
                },
            });
        }
        if grant.is_expired(now) {
            return Err(RouteDenial {
                principal: principal.to_owned(),
                route,
                host: host.to_owned(),
                epoch: self.epoch,
                reason: DenialReason::Expired {
                    grant_id: grant.grant_id.clone(),
                    expires_at: grant.expires_at,
                },
            });
        }
        Ok(grant)
    }
}

/// Decide one route request.
///
/// The owner branch is on the [`Principal::Owner`] *variant*, whose value only a
/// verified [`OwnerSeal`] presentation produces - not on a string, a path, a
/// flag or an environment value. Every other principal, named bot or lane, goes
/// to the ledger and is denied unless a live grant covers exactly its
/// `(principal, route, host)`.
#[must_use]
pub fn decide(
    principal: &Principal,
    route: Route,
    host: &str,
    now: i64,
    ledger: &RouteLedger,
) -> RouteDecision {
    if let Principal::Owner(identity) = principal {
        return RouteDecision::OwnerExempt {
            route,
            host: host.to_owned(),
            epoch: ledger.epoch(),
            sequence: identity.sequence(),
        };
    }
    match ledger.resolve(&principal.id(), route, host, now) {
        Ok(grant) => RouteDecision::Granted(grant.clone()),
        Err(denial) => RouteDecision::Denied(denial),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane() -> Principal {
        Principal::Lane(
            LaneIdentity::new("ctx_ffb5eb47de4b", "orchestrate-active-pi-21", "lane-7").unwrap(),
        )
    }

    fn bot(name: &str) -> Principal {
        Principal::Bot(BotPrincipal::new(name).unwrap())
    }

    fn owner_seal() -> (OwnerCredential, OwnerSeal) {
        OwnerSeal::enrol([7u8; 32], 8, 0)
    }

    fn owner(seal: &mut OwnerSeal, credential: &mut OwnerCredential) -> Principal {
        let value = credential.present().expect("chain has room");
        Principal::Owner(seal.present(&value).expect("the owner's own value"))
    }

    #[test]
    fn a_fresh_lane_has_no_route_and_the_denial_is_recorded() {
        let ledger = RouteLedger::new(0);
        let lane = lane();
        for route in Route::ALL {
            let decision = decide(&lane, route, "host-a", 100, &ledger);
            let RouteDecision::Denied(denial) = decision else {
                panic!("a fresh lane reached {route}: {decision:?}");
            };
            assert_eq!(denial.reason, DenialReason::NoGrant);
            let record = denial.record(lane.provenance("host-a"));
            assert_eq!(record.rule, "route-grant");
            assert_eq!(record.tag, "[route-grant]");
            assert_eq!(record.class.as_deref(), Some("no-grant"));
            assert_eq!(record.provenance.dispatch, "ctx_ffb5eb47de4b");
            assert_eq!(record.provenance.task, "orchestrate-active-pi-21");
            assert_eq!(record.provenance.lane, "lane-7");
            assert_eq!(record.provenance.host, "host-a");
            let line = record.jsonl(100);
            assert!(line.contains(&format!("\"route\":\"{}\"", route.as_str())));
            assert!(!line.contains("credential"));
        }
    }

    #[test]
    fn the_owners_route_works_without_any_grant() {
        let (mut credential, mut seal) = owner_seal();
        let ledger = RouteLedger::new(0);
        assert!(ledger.is_empty());
        for route in Route::ALL {
            let owner = owner(&mut seal, &mut credential);
            let decision = decide(&owner, route, "host-a", 100, &ledger);
            assert!(
                matches!(decision, RouteDecision::OwnerExempt { .. }),
                "the owner was refused {route}: {decision:?}"
            );
            assert!(decision.is_allowed());
        }
    }

    #[test]
    fn a_lane_cannot_wear_the_owner_identity() {
        let (mut owner_credential, mut owner_seal) = owner_seal();
        let ledger = RouteLedger::new(0);

        // A lane that names the owner in every string it controls is still a lane.
        let impostor =
            Principal::Lane(LaneIdentity::new("ctx_owner", "owner", "owner").expect("non-empty"));
        assert!(!impostor.is_owner());
        assert!(matches!(
            decide(&impostor, Route::NodeRoot, "host-a", 100, &ledger),
            RouteDecision::Denied(_)
        ));

        // A named bot is a known principal, not an exempt one - even `main`.
        let main = bot("main");
        assert!(!main.is_owner());
        assert!(matches!(
            decide(&main, Route::NodeRoot, "host-a", 100, &ledger),
            RouteDecision::Denied(_)
        ));

        // A lane's own chain does not open the owner's seal.
        let (mut forged_credential, _forged_seal) = OwnerSeal::enrol([9u8; 32], 8, 0);
        let forged_value = forged_credential.present().unwrap();
        assert!(owner_seal.present(&forged_value).is_none());

        // The owner's real value is one-time: the same bytes again are refused.
        let value = owner_credential.present().unwrap();
        assert!(owner_seal.present(&value).is_some());
        assert!(owner_seal.present(&value).is_none());
    }

    #[test]
    fn a_grant_is_per_lane_per_route_per_host() {
        let mut ledger = RouteLedger::new(0);
        let (mut credential, mut seal) = owner_seal();
        let owner = owner(&mut seal, &mut credential);
        let lane = lane();
        let grant = ledger
            .issue(&owner, &lane, Route::BoxLogin, "host-a", 600, 100)
            .unwrap();
        assert_eq!(grant.principal, lane.id());
        assert_eq!(grant.epoch, 0);

        assert!(matches!(
            decide(&lane, Route::BoxLogin, "host-a", 100, &ledger),
            RouteDecision::Granted(_)
        ));
        for (route, host) in [(Route::NodeRoot, "host-a"), (Route::BoxLogin, "host-b")] {
            assert!(matches!(
                decide(&lane, route, host, 100, &ledger),
                RouteDecision::Denied(_)
            ));
        }
        let other = Principal::Lane(LaneIdentity::new("ctx_x", "task-x", "lane-8").unwrap());
        assert!(matches!(
            decide(&other, Route::BoxLogin, "host-a", 100, &ledger),
            RouteDecision::Denied(_)
        ));
    }

    #[test]
    fn a_grant_expires_and_a_revocation_is_observable() {
        let mut ledger = RouteLedger::new(3);
        let lane = lane();
        let grant = ledger
            .issue(&bot("hubert"), &lane, Route::FleetAgent, "host-a", 10, 100)
            .unwrap();
        assert_eq!(grant.epoch, 3);
        assert!(matches!(
            decide(&lane, Route::FleetAgent, "host-a", 109, &ledger),
            RouteDecision::Granted(_)
        ));
        let RouteDecision::Denied(expired) =
            decide(&lane, Route::FleetAgent, "host-a", 110, &ledger)
        else {
            panic!("an expired grant was honoured");
        };
        assert_eq!(expired.reason.class(), "expired");

        let revocation = ledger.revoke(&grant.grant_id, 120).unwrap();
        assert_eq!(revocation.epoch, 3);
        assert_eq!(revocation.revoked_at, 120);
        assert_eq!(ledger.revocations(), &[revocation]);
        assert!(matches!(
            decide(&lane, Route::FleetAgent, "host-a", 121, &ledger),
            RouteDecision::Denied(RouteDenial {
                reason: DenialReason::NoGrant,
                ..
            })
        ));
    }

    #[test]
    fn rotation_stops_an_old_grant_and_a_new_epoch_grant_works() {
        let mut ledger = RouteLedger::new(0);
        let lane = lane();
        let old = ledger
            .issue(&bot("hermes"), &lane, Route::NodeRoot, "host-a", 600, 100)
            .unwrap();
        assert_eq!(ledger.rotate(), 1);
        let RouteDecision::Denied(denial) = decide(&lane, Route::NodeRoot, "host-a", 101, &ledger)
        else {
            panic!("a grant from the old epoch still resolved");
        };
        assert_eq!(
            denial.reason,
            DenialReason::StaleEpoch {
                grant_id: old.grant_id.clone(),
                record: 0
            }
        );
        let new = ledger
            .issue(&bot("hermes"), &lane, Route::NodeRoot, "host-a", 600, 101)
            .unwrap();
        assert_eq!(new.epoch, 1);
        assert_ne!(old.digest(), new.digest());
        assert!(matches!(
            decide(&lane, Route::NodeRoot, "host-a", 101, &ledger),
            RouteDecision::Granted(_)
        ));
    }

    #[test]
    fn only_the_owner_or_a_named_bot_issues() {
        let mut ledger = RouteLedger::new(0);
        let lane = lane();
        assert_eq!(
            ledger.issue(&lane, &lane, Route::BoxLogin, "host-a", 60, 100),
            Err(RouteGrantError::NotAnIssuer {
                principal: lane.id()
            })
        );
        assert_eq!(ledger.len(), 0);
    }

    #[test]
    fn the_principal_list_is_the_owners_and_nothing_else() {
        assert_eq!(NAMED_BOTS.len(), 19);
        let unique: std::collections::BTreeSet<&str> = NAMED_BOTS.into_iter().collect();
        assert_eq!(unique.len(), 19);
        assert_eq!(principal_list().len(), 20);
        assert_eq!(principal_list()[0], OWNER_PRINCIPAL);
        assert!(BotPrincipal::new("main").is_some());
        assert!(BotPrincipal::new("backlog-cleanup").is_some());
        assert!(BotPrincipal::new("owner").is_none());
        assert!(BotPrincipal::new("not-a-bot").is_none());
    }

    #[test]
    fn a_route_round_trips_through_its_name() {
        for route in Route::ALL {
            assert_eq!(Route::parse(route.as_str()), Some(route));
        }
        assert_eq!(Route::parse("root"), None);
    }

    #[test]
    fn the_owner_chain_is_one_time_and_spends_down() {
        let (mut credential, mut seal) = owner_seal();
        assert_eq!(seal.remaining(), 8);
        assert_eq!(credential.remaining(), 8);
        for step in 1..=8u64 {
            let value = credential.present().expect("room");
            let identity = seal.present(&value).expect("the chain");
            assert_eq!(identity.sequence(), step);
            assert_eq!(seal.remaining(), 8 - step as u32);
        }
        assert_eq!(credential.present(), None);
        assert_eq!(seal.present(&[0u8; 32]), None);
    }
}
