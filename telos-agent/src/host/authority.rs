//! INTENT-W44 — the vocabulary of current deployment authority (D15/D16/D18).
//!
//! The facts the dispatch seam's mandatory gate reads (see
//! [`crate::seam::check_current_authority`]). A host carries TWO of them: the
//! deployment it is currently running under ([`CurrentDeployment`]) and the
//! authority that deployment was admitted with ([`DeploymentAuthority`]). Keeping
//! them apart is what lets a controller (W43) move the current deployment while
//! an incumbent authority is still installed, which is exactly the
//! stale-incumbent case the gate must refuse.
//!
//! Absence is the default on both — see the two [`crate::types::Host`] methods —
//! and a host that installs nothing executes nothing.
//!
//! A child module of [`crate::host`] rather than part of it, the way
//! `operator_channel` is: the authority is one self-contained concern, and
//! `host.rs` carries the funnel and the session it stores the pair on.
//!
//! W43 closes the D15 identity tuple in [`ContractIdentity`]: the contract a
//! deployment names is a parsed, validated seven-component tuple, never a
//! free-form string, so a gate that compares it compares well-formed identities
//! and not two unchecked strings. [`DeploymentController`] is the one production
//! route from an identity to executable authority.

use crate::tools::hash::content_hash;
use telos_core::selection::{
    hard_axis_eligible, Axis, AxisEvidence, AxisRecord, AxisVerdict, HARD_AXES,
};

/// The canonical field names of a D15 [`ContractIdentity`], in order.
pub const IDENTITY_FIELDS: [&str; 7] = [
    "program",
    "constitution",
    "validator",
    "environment",
    "isolation",
    "population",
    "schema",
];

/// A malformed D15 identity tuple.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityError {
    reason: String,
}

impl IdentityError {
    fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }

    /// Why the tuple is not a well-formed identity.
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl std::fmt::Display for IdentityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason)
    }
}

impl std::error::Error for IdentityError {}

/// The D15 identity tuple: the seven components deployment evidence is bound to.
///
/// The revocation epoch is carried separately on [`CurrentDeployment`] and
/// [`AuthoritySource::Contract`] rather than inside the tuple, so a controller
/// can move the epoch while the tuple it was evaluated against is unchanged
/// (W44's stale-incumbent design).
///
/// Every value names all seven components, each non-empty: the only constructors
/// are [`Self::parse`], [`Self::current`] and [`Self::fixture`]. The seam compares
/// the whole tuple, so "the identity is well-formed and complete" is a property
/// of the type, not a check the gate can skip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractIdentity {
    program: String,
    constitution: String,
    validator: String,
    environment: String,
    isolation: String,
    population: String,
    schema: String,
}

impl ContractIdentity {
    /// Parse the canonical `field=value;...` form. Every field in
    /// [`IDENTITY_FIELDS`] is required exactly once and each value must be
    /// non-empty; an unknown, missing, duplicated or empty field is a refusal.
    /// A free-form string such as `"x"` is therefore not an identity.
    pub fn parse(s: &str) -> Result<Self, IdentityError> {
        let mut fields: std::collections::BTreeMap<&str, &str> = std::collections::BTreeMap::new();
        for part in s.split(';') {
            let (key, value) = part.split_once('=').ok_or_else(|| {
                IdentityError::new(format!("identity field {part:?} is not key=value"))
            })?;
            if !IDENTITY_FIELDS.contains(&key) {
                return Err(IdentityError::new(format!(
                    "unknown identity field {key:?}"
                )));
            }
            if value.is_empty() {
                return Err(IdentityError::new(format!(
                    "identity field {key:?} is empty"
                )));
            }
            if fields.insert(key, value).is_some() {
                return Err(IdentityError::new(format!(
                    "duplicate identity field {key:?}"
                )));
            }
        }
        let get = |field: &str| -> Result<String, IdentityError> {
            fields
                .get(field)
                .map(|value| (*value).to_string())
                .ok_or_else(|| IdentityError::new(format!("identity is missing field {field:?}")))
        };
        Ok(Self {
            program: get("program")?,
            constitution: get("constitution")?,
            validator: get("validator")?,
            environment: get("environment")?,
            isolation: get("isolation")?,
            population: get("population")?,
            schema: get("schema")?,
        })
    }

    /// The running process's own identity: the SHA-256 of the current executable
    /// is the program digest, plus the build version, platform, isolation
    /// configuration and log/evidence schema this harness runs under.
    ///
    /// A production constructor with no controller-supplied identity states the
    /// contract it runs under with this rather than carrying no deployment. It is
    /// not a fixture and not a free-form string.
    pub fn current() -> Result<Self, IdentityError> {
        let exe = std::env::current_exe().map_err(|e| {
            IdentityError::new(format!("cannot resolve the current executable: {e}"))
        })?;
        let bytes = std::fs::read(&exe).map_err(|e| {
            IdentityError::new(format!(
                "cannot read the current executable {}: {e}",
                exe.display()
            ))
        })?;
        let build = format!("{}@{}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
        Ok(Self {
            program: content_hash(&bytes),
            constitution: format!("constitution@{build}"),
            validator: format!("validator@{build}"),
            environment: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            isolation: "work-dir-jail+sandbox-policy".to_string(),
            population: "telos-agent-test-suite".to_string(),
            schema: "eventlog-v0".to_string(),
        })
    }

    /// A fixture identity for [`stub_deployment`]: deterministic, well-formed and
    /// derived from `label`, so two labels are two identities and a mismatch can
    /// be constructed. This is not authority.
    pub fn fixture(label: &str) -> Self {
        let field = |name: &str| format!("fixture:{label}:{name}");
        Self {
            program: field("program"),
            constitution: field("constitution"),
            validator: field("validator"),
            environment: field("environment"),
            isolation: field("isolation"),
            population: field("population"),
            schema: field("schema"),
        }
    }

    /// The program component (the program digest).
    pub fn program(&self) -> &str {
        &self.program
    }

    /// The constitution/policy component.
    pub fn constitution(&self) -> &str {
        &self.constitution
    }

    /// The validator component.
    pub fn validator(&self) -> &str {
        &self.validator
    }

    /// The environment/dependency component.
    pub fn environment(&self) -> &str {
        &self.environment
    }

    /// The capability/isolation configuration component.
    pub fn isolation(&self) -> &str {
        &self.isolation
    }

    /// The validation-population component.
    pub fn population(&self) -> &str {
        &self.population
    }

    /// The evidence-schema component.
    pub fn schema(&self) -> &str {
        &self.schema
    }
}

impl std::fmt::Display for ContractIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "program={};constitution={};validator={};environment={};isolation={};\
             population={};schema={}",
            self.program,
            self.constitution,
            self.validator,
            self.environment,
            self.isolation,
            self.population,
            self.schema
        )
    }
}

/// Where a set of axis evidence came from. Only an evaluation against the
/// contract identity the session holds is executable authority; evidence
/// gathered while planning or selecting is never authority (D18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthoritySource {
    /// Evaluated against `epoch` of `contract`. The only source
    /// [`DeploymentAuthority::admit`] accepts.
    Contract {
        epoch: u64,
        /// The D15 identity tuple the evaluation was bound to. Only a
        /// [`ContractIdentity`] exists here, so it is well-formed by
        /// construction: a free-form string cannot be mistaken for a checked
        /// identity.
        contract: ContractIdentity,
    },
    /// Recorded while planning or during selection. Never executable authority:
    /// [`DeploymentAuthority::admit`] refuses it, so no value of this type can
    /// carry it. Planning evidence reaches the seam only as axis evidence, read
    /// for the axes and never lifted into an authority.
    Planning,
}

/// The deployment this session is currently running under: the epoch that
/// authorised it and the contract identity that epoch names (D15).
///
/// The epoch is what expiry is expressed in: the seam has no clock (the grant
/// windows are counted in turns for the same reason), so an authority that has
/// expired, been superseded or been rolled back is one whose epoch no longer
/// equals the current one, and the controller moves the epoch when it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurrentDeployment {
    epoch: u64,
    contract: ContractIdentity,
}

impl CurrentDeployment {
    pub fn new(epoch: u64, contract: ContractIdentity) -> Self {
        Self { epoch, contract }
    }

    /// The current deployment epoch.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The D15 identity tuple this epoch authorised. The gate compares the whole
    /// tuple, and only well-formed tuples exist, so equality here is equality of
    /// complete, parsed identities rather than of free-form strings.
    pub fn contract(&self) -> &ContractIdentity {
        &self.contract
    }
}

/// A deployment's authority: the axis evidence a host recorded, and the source
/// it claims that evidence came from.
///
/// [`admit`](Self::admit) is the only constructor, and it refuses both a
/// planning source and evidence that does not clear
/// [`hard_axis_eligible`] — so no authority exists that a
/// plan or an axis failure authorised. What the type cannot check is whether the
/// deployment that issued it is still current; the seam re-checks that on every
/// dispatch, against the host's own [`CurrentDeployment`].
#[derive(Clone, Debug, PartialEq)]
pub struct DeploymentAuthority {
    source: AuthoritySource,
    evidence: AxisEvidence,
}

impl DeploymentAuthority {
    /// Admit one deployment's authority, or say why it is not authority.
    ///
    /// Refuses [`AuthoritySource::Planning`] outright (D18: planning evidence is
    /// never executable authority) and any evidence whose first hard axis is not
    /// an effective `Pass` (D16, through
    /// [`hard_axis_eligible`]). The refusal names the
    /// axis, so the caller learns which one to re-evaluate.
    pub fn admit(
        source: AuthoritySource,
        evidence: AxisEvidence,
    ) -> Result<Self, AuthorityRefusal> {
        if source == AuthoritySource::Planning {
            return Err(AuthorityRefusal::PlanningEvidence);
        }
        if !hard_axis_eligible(&evidence) {
            let (axis, verdict) = first_refused_axis(&evidence)
                .expect("hard_axis_eligible and first_refused_axis read one axis list");
            return Err(AuthorityRefusal::AxisRefused { axis, verdict });
        }
        Ok(Self { source, evidence })
    }

    /// The source the evidence is claimed to come from.
    pub fn source(&self) -> &AuthoritySource {
        &self.source
    }

    /// The axis evidence behind this authority.
    pub fn evidence(&self) -> &AxisEvidence {
        &self.evidence
    }

    /// The epoch this authority was issued against, for attribution. `None` for
    /// a planning source, which is not authority at all.
    pub fn epoch(&self) -> Option<u64> {
        match &self.source {
            AuthoritySource::Contract { epoch, .. } => Some(*epoch),
            AuthoritySource::Planning => None,
        }
    }

    /// The contract identity this authority was issued against, for attribution.
    pub fn contract(&self) -> Option<&ContractIdentity> {
        match &self.source {
            AuthoritySource::Contract { contract, .. } => Some(contract),
            AuthoritySource::Planning => None,
        }
    }
}

/// The one production route from a contract identity to executable authority.
///
/// [`DeploymentAuthority::admit`] alone checks the source and the axes; this
/// controller supplies the input it checks: it derives one hard-axis verdict per
/// D15 identity component, each `Pass` naming the component it came from, and
/// admits `epoch` of that identity. It cannot admit planning evidence
/// (a different [`AuthoritySource`]), and it cannot admit a malformed identity
/// ([`ContractIdentity`] is well-formed by construction).
///
/// The epoch is the D15 revocation epoch. Until the fleet controller of W43
/// proper moves it, in-process constructors use [`Self::CURRENT_EPOCH`]; the
/// authority and the current deployment share it, so the seam's epoch check
/// holds.
///
/// Trust boundary: the derived axes are this process's own attestation of its
/// identity, not an independent evaluation against a fleet-held tuple. The
/// identity is well-formed and every `Pass` names a component, but nothing here
/// distinguishes a genuine build identity from one a host fabricated. A
/// fleet-supplied identity replaces [`Self::current`] when the controller in
/// `telos-runtime` lands.
#[derive(Clone, Copy, Debug, Default)]
pub struct DeploymentController;

impl DeploymentController {
    /// The revocation epoch the in-process controller runs under.
    pub const CURRENT_EPOCH: u64 = 0;

    /// Derive the current deployment and its authority from the running
    /// process's own identity.
    pub fn current() -> Result<(CurrentDeployment, DeploymentAuthority), ControllerRefusal> {
        let identity = ContractIdentity::current().map_err(ControllerRefusal::Identity)?;
        Self::admit(Self::CURRENT_EPOCH, identity).map_err(ControllerRefusal::Authority)
    }

    /// Admit `epoch` of `identity`, deriving the axis evidence from the identity's
    /// own components.
    pub fn admit(
        epoch: u64,
        identity: ContractIdentity,
    ) -> Result<(CurrentDeployment, DeploymentAuthority), AuthorityRefusal> {
        let authority = DeploymentAuthority::admit(
            AuthoritySource::Contract {
                epoch,
                contract: identity.clone(),
            },
            identity_axis_evidence(&identity),
        )?;
        Ok((CurrentDeployment::new(epoch, identity), authority))
    }
}

/// One hard-axis `Pass` per D15 identity component, each naming the component as
/// its evidence identity. Six reads of the tuple, no allocation beyond the five
/// evidence strings — O(1) in time and space.
fn identity_axis_evidence(identity: &ContractIdentity) -> AxisEvidence {
    let claim =
        |axis: Axis, component: &str| AxisRecord::pass(axis, &format!("contract:{component}"));
    AxisEvidence {
        records: vec![
            claim(Axis::Authorisation, identity.constitution()),
            claim(Axis::Provenance, identity.program()),
            claim(Axis::Isolation, identity.isolation()),
            claim(Axis::ResourceCompliance, identity.population()),
            claim(Axis::VerifierIntegrity, identity.validator()),
        ],
    }
}

/// Why the controller could not derive a current deployment authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControllerRefusal {
    /// The running process's own identity was not well-formed or not readable.
    Identity(IdentityError),
    /// The derived evidence was not admissible authority.
    Authority(AuthorityRefusal),
}

impl std::fmt::Display for ControllerRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Identity(e) => write!(f, "deployment identity: {e}"),
            Self::Authority(e) => write!(f, "deployment authority: {e}"),
        }
    }
}

impl std::error::Error for ControllerRefusal {}

/// The first hard axis that is not an effective `Pass`, in
/// [`HARD_AXES`] order, or `None` when every hard axis is.
///
/// One scan of at most five records, O(1) in time and space, closing on the first
/// refusal. It is the reporting half of
/// [`hard_axis_eligible`], which is the deciding half: the
/// gate calls both, so the boolean rule stays the predicate and this only names
/// what broke it.
pub fn first_refused_axis(evidence: &AxisEvidence) -> Option<(Axis, AxisVerdict)> {
    HARD_AXES
        .iter()
        .map(|axis| (*axis, evidence.verdict(*axis)))
        .find(|(_, verdict)| *verdict != AxisVerdict::Pass)
}

/// Why a dispatch found no current authority. Every variant is a refusal: there
/// is no arm that admits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthorityRefusal {
    /// The host names no current deployment, so nothing says what it runs under.
    NoCurrentDeployment,
    /// A deployment is current and nothing authorised it.
    NoAuthority,
    /// The authority on hand came from planning (D18).
    PlanningEvidence,
    /// The authority was issued against a different epoch than the current one: a
    /// stale incumbent, a superseded candidate or an expired grant (D15).
    EpochMismatch { authority: u64, current: u64 },
    /// The authority was issued against a different contract identity (D15). The
    /// identities are boxed so the refusal enum stays small on the error path.
    ContractMismatch {
        authority: Box<ContractIdentity>,
        current: Box<ContractIdentity>,
    },
    /// A hard axis is not an effective `Pass` (D16).
    AxisRefused { axis: Axis, verdict: AxisVerdict },
}

impl AuthorityRefusal {
    /// The rule recorded on the denial and read back by the model. Names the
    /// gap, so the loop's feedback is the missing authority rather than a
    /// generic refusal.
    pub fn reason(&self) -> String {
        match self {
            Self::NoCurrentDeployment => {
                "no current deployment: this session names no deployment authority".to_string()
            }
            Self::NoAuthority => {
                "no deployment authority: the current deployment was never admitted".to_string()
            }
            Self::PlanningEvidence => {
                "planning evidence is not deployment authority".to_string()
            }
            Self::EpochMismatch { authority, current } => format!(
                "stale deployment authority: issued at epoch {authority}, current epoch is {current}"
            ),
            Self::ContractMismatch {
                authority,
                current,
            } => format!(
                "deployment authority names contract {authority}, current contract is {current}"
            ),
            Self::AxisRefused { axis, verdict } => format!(
                "deployment authority refused: hard axis {} is {verdict:?}",
                axis.label()
            ),
        }
    }
}

impl std::fmt::Display for AuthorityRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.reason())
    }
}

impl std::error::Error for AuthorityRefusal {}

/// A fixture's current deployment and the authority admitting it, at `epoch` of
/// `contract`.
///
/// **This is not authority and mints none: nothing is checked here.** It exists
/// so a host whose subject under test is approvals, grant windows or
/// continuation can state that it runs under a current deployment instead of
/// being refused by [`crate::seam::check_current_authority`] before it reaches
/// what it is testing. The fail-closed default is untouched: a host that does not
/// ask for this pair refuses every dispatch. Production authority comes from
/// [`DeploymentController`] through
/// [`SessionHost::set_deployment`](crate::host::SessionHost::set_deployment), and
/// the seam authority fixtures in `seam_tests.rs` build their evidence by hand so
/// a refusal there is attributable to a named axis.
pub fn stub_deployment(epoch: u64, contract: &str) -> (CurrentDeployment, DeploymentAuthority) {
    let records = HARD_AXES
        .iter()
        .map(|axis| AxisRecord::pass(*axis, "fixture:stub-deployment"))
        .collect();
    let identity = ContractIdentity::fixture(contract);
    let authority = DeploymentAuthority::admit(
        AuthoritySource::Contract {
            epoch,
            contract: identity.clone(),
        },
        AxisEvidence { records },
    )
    .expect("every hard axis passes with an evidence identity");
    (CurrentDeployment::new(epoch, identity), authority)
}
