use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, process::Command};
use telos_workorder::{
    qa::{
        self, Authority, Build, Case, HashKind, Media, Outcome, Pointer, QaError, RegressionRun,
        ReviewedCapture, Source,
    },
    EvidenceLedger,
};
use uuid::Uuid;

#[derive(Clone)]
struct Fixtures {
    capture: ReviewedCapture,
    builds: Vec<Build>,
    runs: Vec<RegressionRun>,
}
impl Authority for Fixtures {
    fn capture(&self, t: Uuid, p: &Pointer) -> qa::Result<ReviewedCapture> {
        if self.capture.tenant == t && self.capture.pointer == *p {
            Ok(self.capture.clone())
        } else {
            Err(QaError::Unresolved)
        }
    }
    fn build(&self, t: Uuid, id: &str) -> qa::Result<Build> {
        self.builds
            .iter()
            .find(|b| b.tenant == t && b.deployment_id == id)
            .cloned()
            .ok_or(QaError::Unresolved)
    }
    fn run(&self, t: Uuid, id: &str) -> qa::Result<RegressionRun> {
        self.runs
            .iter()
            .find(|r| r.tenant == t && r.id == id)
            .cloned()
            .ok_or(QaError::Unresolved)
    }
}
fn fixture() -> (Fixtures, Case) {
    let t = Uuid::new_v4();
    let media = b"synthetic screenshot contents";
    let capture = ReviewedCapture {
        tenant: t,
        pointer: Pointer {
            source: Source::Cubicle,
            id: Uuid::new_v4().to_string(),
        },
        hash_kind: HashKind::Sha256,
        digest: format!("{:x}", Sha256::digest(media)),
        bytes: media.len() as u64,
        media: Media::Png,
        observed_at: "2026-12-29T00:00:00Z".into(),
        reviewed_at: "2026-12-29T00:01:00Z".into(),
        review_id: "review_1".into(),
        deployment_id: "deploy_red".into(),
        surface_sha256: "a".repeat(64),
    };
    let baseline = Build {
        tenant: t,
        deployment_id: "deploy_red".into(),
        repo: "example/private-repo".into(),
        commit: "a".repeat(40),
        pr: 12,
        surface_sha256: capture.surface_sha256.clone(),
        receipt_id: "build_r".into(),
    };
    let candidate = Build {
        deployment_id: "deploy_green".into(),
        commit: "b".repeat(40),
        pr: 13,
        receipt_id: "build_g".into(),
        ..baseline.clone()
    };
    let mut f = Fixtures {
        capture,
        builds: vec![baseline.clone(), candidate.clone()],
        runs: vec![],
    };
    let c = qa::compile(&f, t, &f.capture.pointer).unwrap();
    let red = RegressionRun {
        id: "red".into(),
        tenant: t,
        case_id: c.case_id.clone(),
        scenario_id: c.scenario_id.clone(),
        deployment_id: baseline.deployment_id,
        commit: baseline.commit,
        regression_bundle_sha256: "c".repeat(64),
        environment_sha256: "d".repeat(64),
        expected_defect_sha256: "e".repeat(64),
        result: Outcome::ReproducedDefect,
        completed_at: "2026-12-29T00:02:00Z".into(),
    };
    let green = RegressionRun {
        id: "green".into(),
        deployment_id: candidate.deployment_id,
        commit: candidate.commit,
        result: Outcome::Passed,
        completed_at: "2026-12-29T00:03:00Z".into(),
        ..red.clone()
    };
    f.runs = vec![red, green];
    (f, c)
}
#[test]
fn deterministic_reference_only_intake_and_red_green() {
    let (f, c) = fixture();
    let t = f.capture.tenant;
    let c2 = qa::compile(&f, t, &f.capture.pointer).unwrap();
    assert_eq!(c.case_id, c2.case_id);
    assert_eq!(c.workorder.canonical_hash(), c2.workorder.canonical_hash());
    assert!(c.workorder.steps.iter().all(|s| s.command.is_empty()));
    let draft = qa::issue_draft(&f, t, &c).unwrap();
    assert_eq!(
        draft.blank_url,
        "https://github.com/example/private-repo/issues/new"
    );
    assert!(!draft.blank_url.contains(&c.case_id));
    assert!(!draft.local_body.contains(&c.capture.pointer.id));
    let mut l = EvidenceLedger::new();
    assert!(qa::record_intake(&f, t, &c, &mut l).unwrap());
    assert!(!qa::record_intake(&f, t, &c, &mut l).unwrap());
    let r = qa::resolve(&f, t, &c, "red", "green", &mut l).unwrap();
    assert_eq!(l.len(), 2);
    let again = qa::resolve(&f, t, &c, "red", "green", &mut l).unwrap();
    assert_eq!(r, again);
    assert_eq!(l.len(), 2);
    assert_eq!(l.for_wo(&c.workorder.id.to_string()).len(), 2);
    for e in l.entries() {
        assert!(e.artifacts.is_empty());
        assert!(e.commands.is_empty());
        assert!(e.sources.is_empty());
    }
}
#[test]
fn unapproved_and_cross_tenant_evidence_refuse() {
    let (mut f, c) = fixture();
    let t = f.capture.tenant;
    assert!(qa::compile(&f, Uuid::new_v4(), &c.capture.pointer).is_err());
    f.capture.review_id.clear();
    assert!(qa::compile(&f, t, &c.capture.pointer).is_err());
    f.capture.review_id = "review_1".into();
    f.builds[0].surface_sha256 = "b".repeat(64);
    assert_eq!(
        qa::compile(&f, t, &c.capture.pointer).unwrap_err(),
        QaError::Mismatch
    );
}
#[test]
fn claimed_build_and_case_mutation_are_not_authority() {
    let (mut f, mut c) = fixture();
    let t = f.capture.tenant;
    let mut l = EvidenceLedger::new();
    c.workorder.scope.push("unapproved scope".into());
    assert_eq!(
        qa::resolve(&f, t, &c, "red", "green", &mut l).unwrap_err(),
        QaError::Changed
    );
    assert!(l.is_empty());
    c = qa::compile(&f, t, &f.capture.pointer).unwrap();
    f.builds[0].commit = "f".repeat(40);
    assert_eq!(
        qa::resolve(&f, t, &c, "red", "green", &mut l).unwrap_err(),
        QaError::Changed
    );
    assert!(l.is_empty());
}
#[test]
fn mismatched_regression_cannot_close_and_never_mutates_ledger() {
    let (f, c) = fixture();
    let t = f.capture.tenant;
    for mutation in 0..10 {
        let mut f = f.clone();
        match mutation {
            0 => f.runs[0].result = Outcome::Failed,
            1 => f.runs[1].result = Outcome::Skipped,
            2 => f.runs[1].environment_sha256 = "f".repeat(64),
            3 => f.runs[1].expected_defect_sha256 = "f".repeat(64),
            4 => f.runs[1].regression_bundle_sha256 = "f".repeat(64),
            5 => f.runs[1].scenario_id = "f".repeat(64),
            6 => f.builds[1].repo = "other/private".into(),
            7 => f.runs[1].completed_at = "2026-12-28T00:00:00Z".into(),
            8 => f.builds[1].surface_sha256 = "f".repeat(64),
            _ => f.runs[1].tenant = Uuid::new_v4(),
        }
        let mut l = EvidenceLedger::new();
        assert!(
            qa::resolve(&f, t, &c, "red", "green", &mut l).is_err(),
            "mutation {mutation}"
        );
        assert!(l.is_empty());
    }
}
#[test]
fn distinct_resolution_cannot_overwrite_prior_receipt() {
    let (mut f, c) = fixture();
    let t = f.capture.tenant;
    let mut l = EvidenceLedger::new();
    qa::resolve(&f, t, &c, "red", "green", &mut l).unwrap();
    let before = l.canonical_hash();
    let mut new = f.runs[1].clone();
    new.id = "another_green".into();
    f.runs.push(new);
    assert_eq!(
        qa::resolve(&f, t, &c, "red", "another_green", &mut l).unwrap_err(),
        QaError::Conflict
    );
    assert_eq!(l.canonical_hash(), before);
}
#[cfg(unix)]
#[test]
fn actual_cli_cubicle_receipt_gh_identity_and_private_state() {
    use std::os::unix::fs::PermissionsExt;
    let (f, c) = fixture();
    let t = f.capture.tenant;
    let d = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = d.path().join(name);
        fs::write(&path, bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        path
    };
    let authority = file(
        "authority.json",
        &serde_json::to_vec(&json!({"captures":[&f.capture],"builds":f.builds,"runs":f.runs}))
            .unwrap(),
    );
    let media = file("screenshot.png", b"synthetic screenshot contents");
    let receipt=file("receipt.json",&serde_json::to_vec(&json!({"schema":"cubicle.qa.capture.v1","source":"cubicle","surface":"native_region",
       "capture_id":f.capture.pointer.id,"sha256":f.capture.digest,"bytes":f.capture.bytes,"media_type":"image/png","observed_at":f.capture.observed_at,
       "user_initiated":true,"upload":false,"page":"SECRET_SENTINEL_PAGE","build":"UNVERIFIED_CLIENT_BUILD"})).unwrap());
    // A fixture for the read-only gh boundary. It rejects any endpoint other than
    // the scoped PR and never observes private notes/media. Not a live GitHub call.
    let gh=file("gh",format!("#!/bin/sh\n[ \"$1 $2 $3\" = 'api --method GET' ] || exit 4\ncase \"$4\" in\n repos/example/private-repo/pulls/12) printf '%s' '{}' ;;\n repos/example/private-repo/pulls/13) printf '%s' '{}' ;;\n *) exit 4 ;;\nesac\n",
        json!({"number":12,"repo":"example/private-repo","head":"a".repeat(40),"merged":false}),json!({"number":13,"repo":"example/private-repo","head":"b".repeat(40),"merged":false})).as_bytes());
    fs::set_permissions(gh, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:/usr/bin:/bin", d.path().display());
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_telos-qa"))
            .env("PATH", &path)
            .args(args)
            .output()
            .unwrap()
    };
    let t = t.to_string();
    let p = &c.capture.pointer.id;
    let a = authority.to_str().unwrap();
    let r = receipt.to_str().unwrap();
    let m = media.to_str().unwrap();
    let compiled = cli(&["compile", a, &t, "cubicle", p, r, m]);
    assert!(
        compiled.status.success(),
        "{:?}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let serialized = String::from_utf8(compiled.stdout.clone()).unwrap();
    assert!(!serialized.contains("SECRET_SENTINEL"));
    assert!(!serialized.contains("UNVERIFIED_CLIENT_BUILD"));
    assert!(!serialized.contains("synthetic screenshot contents"));
    let state = file("state.json", &compiled.stdout);
    let resolved = cli(&["resolve", a, &t, state.to_str().unwrap(), "red", "green"]);
    assert!(
        resolved.status.success(),
        "{:?}",
        String::from_utf8_lossy(&resolved.stderr)
    );
    let result: Value = serde_json::from_slice(&resolved.stdout).unwrap();
    assert!(result["resolution"]["id"].is_string());
    assert_eq!(result["ledger"]["entries"].as_array().unwrap().len(), 2);
    fs::write(&media, b"changed screenshot").unwrap();
    let invalid = cli(&["compile", a, &t, "cubicle", p, r, m]);
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
    let mut v: Value = serde_json::from_slice(&fs::read(&authority).unwrap()).unwrap();
    v["builds"][0]["commit"] = json!("f".repeat(40));
    fs::write(&media, b"synthetic screenshot contents").unwrap();
    fs::write(&authority, serde_json::to_vec(&v).unwrap()).unwrap();
    let invalid = cli(&["compile", a, &t, "cubicle", p, r, m]);
    assert!(!invalid.status.success());
    assert!(invalid.stdout.is_empty());
}

#[test]
fn bugdrop_and_webfold_share_case_contract_without_media_paths() {
    let (mut f, _) = fixture();
    let t = f.capture.tenant;
    f.capture.pointer = Pointer {
        source: Source::BugDrop,
        id: "d".repeat(64),
    };
    let c = qa::compile(&f, t, &f.capture.pointer).unwrap();
    assert_eq!(c.capture.pointer.source, Source::BugDrop);
    f.capture.pointer = Pointer {
        source: Source::Webfold,
        id: "e".repeat(64),
    };
    f.capture.digest = "e".repeat(64);
    f.capture.hash_kind = HashKind::Blake3;
    f.capture.media = Media::VisualManifest;
    let w = qa::compile(&f, t, &f.capture.pointer).unwrap();
    assert_ne!(w.case_id, c.case_id);
    f.capture.hash_kind = HashKind::Sha256;
    assert!(qa::compile(&f, t, &f.capture.pointer).is_err());
}
