//! Reference-only QA admission and resolution on the canonical work order/ledger.
//! Callers must bind the authority to their authenticated tenant and trusted
//! capture, deployment and regression stores. Raw browser/agent claims are not evidence.
use super::{EntryType, EvidenceLedger, EvidenceRef, LedgerEntry, WorkOrder, WorkStep};
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, QaError>;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum QaError {
    #[error("invalid QA record: {0}")]
    Invalid(&'static str),
    #[error("QA authority did not resolve the scoped record")]
    Unresolved,
    #[error("QA authority returned a mismatched scope or identity")]
    Mismatch,
    #[error("QA case has changed since intake")]
    Changed,
    #[error("regression did not demonstrate the same defect red-to-green")]
    NotResolved,
    #[error("conflicting QA receipt in existing ledger")]
    Conflict,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Cubicle,
    BugDrop,
    Webfold,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Media {
    Png,
    Webm,
    VisualManifest,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HashKind {
    Sha256,
    Blake3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    pub source: Source,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewedCapture {
    pub tenant: Uuid,
    pub pointer: Pointer,
    pub hash_kind: HashKind,
    pub digest: String,
    pub bytes: u64,
    pub media: Media,
    pub observed_at: String,
    pub reviewed_at: String,
    /// Independent private review event id. Not a client-supplied boolean.
    pub review_id: String,
    /// Private deployment authority id; raw page/build from client excluded.
    pub deployment_id: String,
    /// Hash of authority-resolved canonical page or native surface identity.
    pub surface_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    pub tenant: Uuid,
    pub deployment_id: String,
    pub repo: String,
    pub commit: String,
    /// The deployment verifier maps a reviewed PR head or actual merge commit.
    pub pr: u64,
    pub surface_sha256: String,
    /// Immutable build/deployment evidence receipt, not a URL or credential.
    pub receipt_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    ReproducedDefect,
    Passed,
    Failed,
    Blocked,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegressionRun {
    pub id: String,
    pub tenant: Uuid,
    pub case_id: String,
    pub scenario_id: String,
    pub deployment_id: String,
    pub commit: String,
    /// Exact scenario and fixture/test assertions executed on both revisions.
    pub regression_bundle_sha256: String,
    /// Runtime and reproducible test environment, excluding the changed app build.
    pub environment_sha256: String,
    pub expected_defect_sha256: String,
    pub result: Outcome,
    pub completed_at: String,
}

/// Implement with authenticated, read-only authority adapters. Lookups MUST validate
/// the supplied tenant and return only immutable verified receipts. A JSON request
/// parser is not an implementation of this boundary.
pub trait Authority {
    fn capture(&self, tenant: Uuid, pointer: &Pointer) -> Result<ReviewedCapture>;
    fn build(&self, tenant: Uuid, deployment: &str) -> Result<Build>;
    fn run(&self, tenant: Uuid, id: &str) -> Result<RegressionRun>;
}

/// A private case carries no pixels, report prose, raw route, credentials or file paths.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub schema: String,
    pub case_id: String,
    pub scenario_id: String,
    pub capture: ReviewedCapture,
    pub baseline: Build,
    pub workorder: WorkOrder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssueDraft {
    /// Blank destination only; never place report text in query parameters.
    pub blank_url: String,
    pub local_title: String,
    pub local_body: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    pub schema: String,
    pub id: String,
    pub case_id: String,
    pub order_hash: String,
    pub baseline: Build,
    pub candidate: Build,
    pub red_run: String,
    pub green_run: String,
    pub regression_bundle_sha256: String,
    pub environment_sha256: String,
    pub expected_defect_sha256: String,
    pub completed_at: String,
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest(value: &impl Serialize) -> String {
    sha(&serde_json::to_vec(value).expect("serializable QA record"))
}
fn hex(s: &str, size: usize) -> bool {
    s.len() == size
        && s.bytes()
            .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x))
}
fn opaque(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
}
fn repo_name(s: &str) -> bool {
    let mut parts = s.split('/');
    let valid = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    matches!((parts.next(),parts.next(),parts.next()), (Some(a),Some(b),None) if valid(a) && valid(b))
}
fn time(s: &str) -> Result<DateTime<FixedOffset>> {
    if s.len() > 40 {
        return Err(QaError::Invalid("timestamp"));
    }
    DateTime::parse_from_rfc3339(s).map_err(|_| QaError::Invalid("timestamp"))
}
fn checked_pointer(p: &Pointer) -> bool {
    match p.source {
        Source::Cubicle => {
            Uuid::parse_str(&p.id).is_ok_and(|u| u.get_version_num() == 4 && u.to_string() == p.id)
        }
        Source::BugDrop | Source::Webfold => hex(&p.id, 64),
    }
}
fn checked_capture(c: &ReviewedCapture) -> Result<()> {
    let compatible = match c.pointer.source {
        Source::Cubicle | Source::BugDrop => {
            c.hash_kind == HashKind::Sha256 && matches!(c.media, Media::Png | Media::Webm)
        }
        Source::Webfold => c.hash_kind == HashKind::Blake3 && c.media == Media::VisualManifest,
    };
    if !compatible
        || !checked_pointer(&c.pointer)
        || !hex(&c.digest, 64)
        || c.bytes == 0
        || c.bytes > 128 * 1024 * 1024
        || !opaque(&c.review_id)
        || !opaque(&c.deployment_id)
        || !hex(&c.surface_sha256, 64)
        || time(&c.reviewed_at)? < time(&c.observed_at)?
    {
        return Err(QaError::Invalid("capture"));
    }
    Ok(())
}
fn checked_build(b: &Build) -> Result<()> {
    if !opaque(&b.deployment_id)
        || !repo_name(&b.repo)
        || !hex(&b.commit, 40)
        || b.pr == 0
        || !hex(&b.surface_sha256, 64)
        || !opaque(&b.receipt_id)
    {
        return Err(QaError::Invalid("deployment identity"));
    }
    Ok(())
}
fn checked_run(r: &RegressionRun) -> Result<()> {
    if !opaque(&r.id)
        || !hex(&r.case_id, 64)
        || !hex(&r.scenario_id, 64)
        || !opaque(&r.deployment_id)
        || !hex(&r.commit, 40)
        || [
            &r.regression_bundle_sha256,
            &r.environment_sha256,
            &r.expected_defect_sha256,
        ]
        .iter()
        .any(|x| !hex(x, 64))
    {
        return Err(QaError::Invalid("regression run"));
    }
    time(&r.completed_at)?;
    Ok(())
}
fn order_id(case: &str) -> Uuid {
    let mut raw: [u8; 16] = Sha256::digest(case.as_bytes())[..16]
        .try_into()
        .expect("digest");
    raw[6] = (raw[6] & 0x0f) | 0x80;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    Uuid::from_bytes(raw)
}
pub fn compile(a: &impl Authority, tenant: Uuid, pointer: &Pointer) -> Result<Case> {
    if tenant.is_nil() || !checked_pointer(pointer) {
        return Err(QaError::Invalid("scope or reference"));
    }
    let c = a.capture(tenant, pointer)?;
    checked_capture(&c)?;
    if c.tenant != tenant || c.pointer != *pointer {
        return Err(QaError::Mismatch);
    }
    let b = a.build(tenant, &c.deployment_id)?;
    checked_build(&b)?;
    if b.tenant != tenant
        || b.deployment_id != c.deployment_id
        || b.surface_sha256 != c.surface_sha256
    {
        return Err(QaError::Mismatch);
    }
    let case_id = digest(&("telos.qa.case.v1", &c, &b));
    let scenario_id = digest(&("telos.qa.scenario.v1", &case_id));
    let mut w = WorkOrder::new("Engineering QA: reproduce and repair reviewed defect",&b.repo,
        "Reproduce the reported defect on the verified reviewed build, repair it and independently verify the same regression.");
    w.id = order_id(&case_id);
    w.compiled_at = c.reviewed_at.clone();
    w = w.add_scope(&format!("QA case: {case_id}"))
        .add_scope(&format!("Reviewed PR #{} at {}", b.pr, b.commit))
        .add_scope(&format!("Reproduction scenario: {scenario_id}"))
        .add_constraint("Private evidence is reference-only; resolve through scoped authorization. Do not send media or report body to models, logs, Git or issue trackers.")
        .add_constraint("No production changes, issue publication, or claims of resolution without separate acceptance.")
        .add_step(WorkStep::new("Read scoped private evidence and verified deployment receipt; inspect original reviewed source.", ""))
        .add_step(WorkStep::new("Reproduce expected defect on original exact revision; freeze regression bundle and environment.", ""))
        .add_step(WorkStep::new("Repair owning source and prepare reviewable PR; preserve original regression bundle.", ""))
        .add_step(WorkStep::new("Require authoritative matching red and green receipts and independently verified candidate build.", "").verify());
    Ok(Case {
        schema: "telos.qa.case.v1".into(),
        case_id,
        scenario_id,
        capture: c,
        baseline: b,
        workorder: w,
    })
}
fn revalidate(a: &impl Authority, tenant: Uuid, case: &Case) -> Result<()> {
    let current = compile(a, tenant, &case.capture.pointer)?;
    if digest(&current) != digest(case) {
        return Err(QaError::Changed);
    }
    Ok(())
}
/// Produces only a local draft and a blank GitHub URL; no creation/publish operation.
pub fn issue_draft(a: &impl Authority, tenant: Uuid, case: &Case) -> Result<IssueDraft> {
    revalidate(a, tenant, case)?;
    Ok(IssueDraft{
        blank_url:format!("https://github.com/{}/issues/new", case.baseline.repo),
        local_title:"Engineering QA: reviewed defect".into(),
        local_body:format!("Private QA case: {}. Reviewed PR #{}. Evidence available only through authorized workspace review; do not paste private content into public issues.", case.case_id,case.baseline.pr),
    })
}
fn append_once(
    ledger: &mut EvidenceLedger,
    case: &Case,
    kind: &str,
    reference: &str,
    when: &str,
    mut refs: Vec<EvidenceRef>,
) -> Result<bool> {
    let wo = case.workorder.id.to_string();
    let mut matches = ledger.entries().iter().filter(|x| {
        x.wo_id.as_deref() == Some(&wo)
            && x.entry_type == EntryType::DecisionRecorded
            && x.evidence_refs.iter().any(|r| r.kind == kind)
    });
    if let Some(old) = matches.next() {
        let mut clone = old.clone();
        let expected = clone.canonical_hash.take();
        clone.compute_hash();
        if matches.next().is_some()
            || expected != clone.canonical_hash
            || !old
                .evidence_refs
                .iter()
                .any(|r| r.kind == kind && r.reference == reference)
        {
            return Err(QaError::Conflict);
        }
        return Ok(false);
    }
    refs.push(EvidenceRef {
        kind: kind.into(),
        reference: reference.into(),
        checked_at: when.into(),
    });
    let mut entry = LedgerEntry {
        id: Uuid::new_v4(),
        sequence: ledger.len() as u64,
        timestamp: when.into(),
        wo_id: Some(wo),
        entry_type: EntryType::DecisionRecorded,
        description: kind.into(),
        artifacts: vec![],
        sources: vec![],
        commands: vec![],
        costs: vec![],
        blockers: vec![],
        verifier_result: None,
        verified: Some(true),
        evidence_refs: refs,
        canonical_hash: None,
    };
    entry.compute_hash();
    ledger.append(entry);
    Ok(true)
}
fn reference(kind: &str, reference: &str, when: &str) -> EvidenceRef {
    EvidenceRef {
        kind: kind.into(),
        reference: reference.into(),
        checked_at: when.into(),
    }
}
/// Re-resolve the authorizations and record one intake in the existing ledger.
pub fn record_intake(
    a: &impl Authority,
    tenant: Uuid,
    case: &Case,
    ledger: &mut EvidenceLedger,
) -> Result<bool> {
    revalidate(a, tenant, case)?;
    let at = &case.capture.reviewed_at;
    append_once(
        ledger,
        case,
        "qa_intake_v1",
        &case.case_id,
        at,
        vec![
            reference("qa_private_capture", &case.capture.pointer.id, at),
            reference("qa_review", &case.capture.review_id, at),
            reference("qa_build", &case.baseline.receipt_id, at),
        ],
    )
}
/// A resolution compares independently resolved, exact scoped build and test receipts.
/// Passing a different fixture, environment, skipped test or unrelated red result cannot close it.
pub fn resolve(
    a: &impl Authority,
    tenant: Uuid,
    case: &Case,
    red_id: &str,
    green_id: &str,
    ledger: &mut EvidenceLedger,
) -> Result<Resolution> {
    revalidate(a, tenant, case)?;
    if !opaque(red_id) || !opaque(green_id) || red_id == green_id {
        return Err(QaError::Invalid("run ids"));
    }
    let red = a.run(tenant, red_id)?;
    let green = a.run(tenant, green_id)?;
    checked_run(&red)?;
    checked_run(&green)?;
    for (r, id) in [(&red, red_id), (&green, green_id)] {
        if r.tenant != tenant
            || r.id != id
            || r.case_id != case.case_id
            || r.scenario_id != case.scenario_id
        {
            return Err(QaError::Mismatch);
        }
    }
    let candidate = a.build(tenant, &green.deployment_id)?;
    checked_build(&candidate)?;
    let b = &case.baseline;
    if candidate.tenant != tenant
        || candidate.deployment_id != green.deployment_id
        || candidate.repo != b.repo
        || candidate.surface_sha256 != b.surface_sha256
        || green.commit != candidate.commit
        || red.deployment_id != b.deployment_id
        || red.commit != b.commit
    {
        return Err(QaError::Mismatch);
    }
    if candidate.deployment_id == b.deployment_id
        || candidate.commit == b.commit
        || red.result != Outcome::ReproducedDefect
        || green.result != Outcome::Passed
        || red.regression_bundle_sha256 != green.regression_bundle_sha256
        || red.environment_sha256 != green.environment_sha256
        || red.expected_defect_sha256 != green.expected_defect_sha256
        || time(&red.completed_at)? < time(&case.capture.reviewed_at)?
        || time(&green.completed_at)? < time(&red.completed_at)?
    {
        return Err(QaError::NotResolved);
    }
    let mut receipt = Resolution {
        schema: "telos.qa.resolution.v1".into(),
        id: String::new(),
        case_id: case.case_id.clone(),
        order_hash: case.workorder.canonical_hash(),
        baseline: b.clone(),
        candidate,
        red_run: red.id,
        green_run: green.id,
        regression_bundle_sha256: red.regression_bundle_sha256,
        environment_sha256: red.environment_sha256,
        expected_defect_sha256: red.expected_defect_sha256,
        completed_at: green.completed_at,
    };
    receipt.id = digest(&receipt);
    // Check on a clone so conflict or failed validation cannot partially append intake.
    let mut next = ledger.clone();
    record_intake(a, tenant, case, &mut next)?;
    let at = &receipt.completed_at;
    append_once(
        &mut next,
        case,
        "qa_resolution_v1",
        &receipt.id,
        at,
        vec![
            reference("qa_red_run", &receipt.red_run, at),
            reference("qa_green_run", &receipt.green_run, at),
            reference("qa_candidate_build", &receipt.candidate.receipt_id, at),
        ],
    )?;
    *ledger = next;
    Ok(receipt)
}
