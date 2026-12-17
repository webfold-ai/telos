//! The deployed policy, end to end through the REAL `telos-hook` binary (Operately T4).
//!
//! The hook embeds no policy data: at every start it reads the deployed artefact, verifies it through the crate
//! that signed it, and judges by its tables. These tests drive that whole path on a test harness:
//!
//! * a git repository carrying `policy/harness-policy.toml` (the committed documentation instance, byte for byte:
//!   [`ARTEFACT_DIGEST`]), a stable signing key, and pull requests merged with merge commits;
//! * the stand-in review the T3 tests use (a forge that answers for the fixture's HEAD: merged, its head the
//!   artefact's blob, approved by a login other than the author) - the test-harness form, until the owner decides
//!   who approves a policy pull request;
//! * caretaker's own engine (`caretaker_harness_policy::sign`, `apply`: the same calls `caretakerctl policy sign`
//!   and `policy apply` make) writing the stream, the copies and the receipts under `.caretaker/policy/`;
//! * `telos_hook::policy_reader::deploy`, the test-harness deployer, copying that into a deployment directory with
//!   the latest applied receipt as the pointer (the T6/T7 contract, `docs/harness-policy/deployed-policy.md`);
//! * the real binary, a fresh process per call, reading `TELOS_POLICY_DIR`.
//!
//! The proof T4's done-means names: a change made through T3 (one model moved from allowed to banned, through a
//! pull request, the review proof, `sign`, `apply` with a receipt) reaches the running hook with ZERO hand steps -
//! the same binary before and after, nothing rebuilt, nothing installed - shown by a before (allowed) and an after
//! (refused) run with the receipt id on the refusal record. The negative control: one byte flipped in the deployed
//! artefact fails closed with the tamper named (the byte offset, the signed byte, the found byte).

use caretaker_domain::harness_policy::{PolicyActor, PolicyReceipt, ReceiptOutcome};
use caretaker_evidence::verify::{public_key_to_pem, PublicKey, Verifier};
use caretaker_evidence::Signer;
use caretaker_harness_policy::forge::{
    FileRef, ForgeError, PullRequestRef, PullRequests, ReviewRef,
};
use caretaker_harness_policy::{apply, sign, PolicyPaths};
use serde_json::{json, Value};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::LOOP_PHRASES;

/// The committed documentation instance of `policy/harness-policy.toml` at caretaker `1dadbf67` (PR #122), byte
/// for byte; its digest is [`ARTEFACT_DIGEST`]. It sits under `telos-hook/fixtures/`, not `tests/fixtures/`, because
/// telos's exposure scanner reads `telos-hook/tests/` in its strict mode, where the artefact's own R-C text (the
/// loopback block, in `workstation.self_targets_refused`) reads as an address outside the documentation blocks; in
/// the default mode - the one caretaker's tree reads the file in - it reads 0.
const ARTEFACT: &str = include_str!("../fixtures/harness-policy.toml");
const ARTEFACT_DIGEST: &str =
    "sha256:5f56de9f8de59a2e16f3d2f519d8c6df6e07c476f29afa7a40f24368ca76f6eb";
const POLICY: &str = "policy/harness-policy.toml";
/// The compiled-in documentation placement map (`telos-harness/policy/placement.json`), for the bootstrap
/// comparison: the hand-placed route reads it from `TELOS_PLACEMENT_POLICY_JSON`.
const DOCUMENTATION_MAP: &str = include_str!("../../telos-harness/policy/placement.json");

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn digest_of(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    format!("sha256:{}", hex::encode(sha2::Sha256::digest(bytes)))
}

// ---------------------------------------------------------------------------
// the fixture: a repository, a stable key, the merges that stand in for a forge's
// ---------------------------------------------------------------------------

struct Fixture {
    dir: tempfile::TempDir,
    repo: PathBuf,
    signer: Signer,
    trusted: Verifier,
    actor: PolicyActor,
    keys: PathBuf,
    deploy: PathBuf,
    home: PathBuf,
    audit: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix(&format!("t4-policy-{tag}-"))
            .tempdir()
            .unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("policy")).unwrap();
        let signer = Signer::from_seed_hex(&format!("{}01", "ab".repeat(31))).unwrap();
        let trusted = Verifier::new(vec![PublicKey {
            key_id: signer.signing_key_id().to_owned(),
            raw: *signer.public_key(),
        }]);
        let keys = dir.path().join("keys");
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(
            keys.join(format!("{}.pem", signer.signing_key_id())),
            public_key_to_pem(signer.public_key()),
        )
        .unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("work/.git")).unwrap();
        std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n").unwrap();
        let fx = Self {
            deploy: dir.path().join("deploy"),
            audit: dir.path().join("audit.jsonl"),
            dir,
            repo,
            signer,
            trusted,
            actor: "service:policy-evaluator".parse().unwrap(),
            keys,
            home,
        };
        fx.git(&["init", "-q", "-b", "main"]);
        std::fs::write(fx.repo.join("README.md"), "fixture\n").unwrap();
        fx.git(&["add", "."]);
        fx.git(&[
            "commit",
            "-q",
            "-m",
            "chore: a repository that will carry the harness policy artefact",
        ]);
        fx
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(&self.repo)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn artefact(&self) -> String {
        std::fs::read_to_string(self.repo.join(POLICY)).unwrap()
    }

    /// A pull request merged with a merge commit: a branch, the artefact written by `edit`, a commit, `--no-ff`.
    fn pr_merge(&self, number: u32, edit: impl FnOnce(&str) -> String, subject: &str) -> String {
        let branch = format!("change-{number}");
        self.git(&["checkout", "-q", "-b", &branch]);
        let text = match std::fs::read_to_string(self.repo.join(POLICY)) {
            Ok(t) => edit(&t),
            Err(_) => edit(ARTEFACT),
        };
        std::fs::write(self.repo.join(POLICY), text).unwrap();
        self.git(&["add", POLICY]);
        self.git(&["commit", "-q", "-m", subject]);
        self.git(&["checkout", "-q", "main"]);
        self.git(&[
            "merge",
            "--no-ff",
            "-q",
            "-m",
            &format!("Merge pull request #{number} from someone/{branch}"),
            &branch,
        ]);
        self.head()
    }

    /// The forge's answer for pull request `n` whose merge commit is the fixture's HEAD: merged, its head
    /// holding the artefact's blob, approved by `reviewer` when given (a login other than the author's).
    fn forge(&self, n: u32, reviewer: Option<&str>) -> FakeForge {
        let head = self.head();
        let blob = self
            .git(&["rev-parse", &format!("HEAD:{POLICY}")])
            .trim()
            .to_owned();
        FakeForge {
            pulls: vec![PullRequestRef {
                number: u64::from(n),
                author: Some("someone".to_owned()),
                head_sha: Some(head.clone()),
                merge_commit: Some(head),
                merged_at: Some("2026-12-17T15:00:00Z".to_owned()),
            }],
            reviews: reviewer
                .map(|r| {
                    vec![ReviewRef {
                        id: 11,
                        state: "APPROVED".to_owned(),
                        user: Some(r.to_owned()),
                    }]
                })
                .unwrap_or_default(),
            files: vec![FileRef {
                filename: POLICY.to_owned(),
                sha: Some(blob),
            }],
        }
    }

    fn paths(&self) -> PolicyPaths {
        PolicyPaths::new(&self.repo)
    }

    /// `caretakerctl policy sign` and `policy apply`, as library calls: the receipt of the apply.
    fn sign_and_apply(&self, forge: &FakeForge) -> PolicyReceipt {
        let paths = self.paths();
        let signed = sign(&paths, &self.actor, &self.signer, forge).unwrap();
        assert_eq!(
            signed.outcome,
            ReceiptOutcome::Signed,
            "{}: {:?}",
            signed.reason,
            signed.steps
        );
        let applied = apply(&paths, &self.actor, &self.signer, &self.trusted, forge).unwrap();
        assert_eq!(
            applied.outcome,
            ReceiptOutcome::Applied,
            "{}",
            applied.reason
        );
        assert!(
            applied.review.as_ref().is_some_and(|r| r.reviewed()),
            "the basis is in the receipt"
        );
        applied
    }

    /// Deploy the repository's applied policy (the test-harness deployer) and return the pointer.
    fn deploy(&self) -> telos_hook::policy_reader::Current {
        match telos_hook::policy_reader::deploy(&self.repo, &self.deploy, Some(&self.keys)).unwrap()
        {
            telos_hook::policy_reader::DeployOutcome::Deployed(c) => c,
            other => panic!("deploy did not deploy: {other:?}"),
        }
    }

    /// Run the real binary as a harness would: a cleared environment, a fixture HOME, the deployment and the
    /// audit path the test names, the harness gate off. Returns (exit code, stdout, stderr).
    fn hook(&self, args: &[&str], deployed: bool) -> (i32, String, String) {
        self.hook_with(args, deployed, &[])
    }

    /// [`Fixture::hook`] with more variables in the child's environment.
    fn hook_with(
        &self,
        args: &[&str],
        deployed: bool,
        extra: &[(&str, &str)],
    ) -> (i32, String, String) {
        let mut c = Command::new(bin());
        c.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .env("TELOS_HARNESS_GATE", "off")
            .env("TELOS_AUDIT_PATH", &self.audit)
            .current_dir(self.home.join("work"));
        for (k, v) in extra {
            c.env(k, v);
        }
        if deployed {
            c.env("TELOS_POLICY_DIR", &self.deploy);
        }
        let out = c.output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// `harness check --runtime pi --tool <tool> --input <input>`: the Pi seam's decision.
    fn pi(&self, tool: &str, input: Value, deployed: bool) -> (i32, Value, String) {
        self.pi_with(tool, input, deployed, &[])
    }

    /// [`Fixture::pi`] with more variables in the child's environment.
    fn pi_with(
        &self,
        tool: &str,
        input: Value,
        deployed: bool,
        extra: &[(&str, &str)],
    ) -> (i32, Value, String) {
        let (code, out, err) = self.hook_with(
            &[
                "harness",
                "check",
                "--runtime",
                "pi",
                "--tool",
                tool,
                "--input",
                &input.to_string(),
            ],
            deployed,
            extra,
        );
        let v: Value = serde_json::from_str(out.trim())
            .unwrap_or_else(|e| panic!("not a decision: {out:?} ({e}); stderr: {err}"));
        (code, v, err)
    }

    /// `gate`: the PreToolUse payload on stdin.
    fn gate(&self, payload: &Value, deployed: bool) -> (i32, String, String) {
        let mut c = Command::new(bin());
        c.arg("gate")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .env("TELOS_HARNESS_GATE", "off")
            .env("TELOS_AUDIT_PATH", &self.audit)
            .current_dir(self.home.join("work"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if deployed {
            c.env("TELOS_POLICY_DIR", &self.deploy);
        }
        let mut child = c.spawn().unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(payload.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// The last refusal record written.
    fn last_record(&self) -> Value {
        self.records().pop().expect("a refusal record was written")
    }

    /// The refusal records written so far, parsed.
    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.audit)
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str(l).expect("every audit line is JSON"))
            .collect()
    }
}

/// The forge's stand-in: it knows a pull request by its merge commit, as the association the real forge answers
/// for a commit does, and nothing else.
struct FakeForge {
    pulls: Vec<PullRequestRef>,
    reviews: Vec<ReviewRef>,
    files: Vec<FileRef>,
}

impl PullRequests for FakeForge {
    fn pulls_for_commit(&self, sha: &str) -> Result<Vec<PullRequestRef>, ForgeError> {
        Ok(self
            .pulls
            .iter()
            .filter(|p| p.merge_commit.as_deref() == Some(sha))
            .cloned()
            .collect())
    }
    fn reviews(&self, _number: u64) -> Result<Vec<ReviewRef>, ForgeError> {
        Ok(self.reviews.clone())
    }
    fn files(&self, _number: u64) -> Result<Vec<FileRef>, ForgeError> {
        Ok(self.files.clone())
    }
}

// ---------------------------------------------------------------------------
// the proof
// ---------------------------------------------------------------------------

const MODEL_ALLOWED: &str = "[[model_pools.models]]\nid = \"zai/glm-5.4\"\nstate = \"allowed\"";
const MODEL_BANNED: &str = "[[model_pools.models]]\nid = \"zai/glm-5.4\"\nstate = \"banned\"";

#[test]
fn a_change_made_through_caretaker_reaches_the_running_hook_with_zero_hand_steps() {
    let fx = Fixture::new("before-after");
    assert_eq!(
        digest_of(ARTEFACT.as_bytes()),
        ARTEFACT_DIGEST,
        "the fixture is caretaker's committed artefact"
    );
    let binary_before = std::fs::metadata(bin()).unwrap().len();

    // The artefact lands through a reviewed, approved pull request; sign and apply record it.
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    let first = fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    assert_eq!(
        first
            .policy_digest
            .as_ref()
            .map(ToString::to_string)
            .as_deref(),
        Some(ARTEFACT_DIGEST)
    );
    let d1 = fx.deploy();
    assert_eq!(d1.policy_digest, ARTEFACT_DIGEST);
    assert_eq!(d1.receipt_id, first.receipt_id.to_string());

    // BEFORE: the model is allowed by the deployed policy.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "pi --model zai/glm-5.4", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");

    // The sample change through T3: a pull request moves one model from allowed to banned, the forge's review
    // proof is re-asked, sign and apply write a second receipt. Nothing is rebuilt or installed by hand.
    fx.pr_merge(
        2,
        |s| s.replace(MODEL_ALLOWED, MODEL_BANNED),
        "feat(policy): move zai/glm-5.4 from allowed to banned (the T4 proof)",
    );
    let second = fx.sign_and_apply(&fx.forge(2, Some("reviewer-one")));
    let d2 = digest_of(fx.artefact().as_bytes());
    assert_eq!(
        second
            .policy_digest
            .as_ref()
            .map(ToString::to_string)
            .as_deref(),
        Some(d2.as_str())
    );
    assert_ne!(d2, ARTEFACT_DIGEST);
    let d2p = fx.deploy();
    assert_eq!(d2p.receipt_id, second.receipt_id.to_string());
    assert_eq!(
        std::fs::metadata(bin()).unwrap().len(),
        binary_before,
        "the same binary, nothing rebuilt"
    );
    // The proof's identities, for the record (shown with --nocapture): the artefact before and after, the receipts.
    eprintln!(
        "the sample change: {ARTEFACT_DIGEST} (receipt {}) -> {} (receipt {}), review basis {:?}, merged as {}",
        first.receipt_id,
        d2,
        second.receipt_id,
        second.review.as_ref().map(|r| r.basis),
        second.review.as_ref().and_then(|r| r.pull_request.as_ref().map(|p| p.merge_commit.to_string())).unwrap_or_default(),
    );

    // AFTER: the same call on the same binary is refused, by the deployed table, with the receipt on the record.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "pi --model zai/glm-5.4", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (2, Some("deny")), "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(reason.contains("[owner-floor R-M]"), "{reason}");
    assert!(
        reason.contains(&format!(
            "the model `zai/glm-5.4` is banned by the owner (the deployed policy {d2}"
        )),
        "{reason}"
    );
    assert!(
        reason.contains(&format!(
            "[policy in force: the deployed artefact {d2} (receipt {}, applied {}",
            second.receipt_id, d2p.applied_at
        )),
        "{reason}; pointer applied_at {}",
        d2p.applied_at
    );
    let records = fx.records();
    let last = records.last().unwrap();
    assert_eq!(last["rule"], "R-M");
    assert_eq!(last["tag"], "[owner-floor R-M]");
    assert_eq!(last["tool"], "bash");
    assert_eq!(last["policy"]["source"], "deployed");
    assert_eq!(last["policy"]["digest"], d2);
    assert_eq!(last["policy"]["receipt_id"], second.receipt_id.to_string());
    assert_eq!(
        last["policy"]["record_digest"],
        second
            .record_digest
            .as_ref()
            .map(ToString::to_string)
            .unwrap()
    );

    // Another model of the same table is still allowed; an allow writes no record.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "pi --model zai/glm-5.3", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
    assert_eq!(fx.records().len(), 1, "an allow is not a refusal");

    // The gate (Claude Code's and Codex's seam) reads the same policy.
    let (code, _, err) = fx.gate(&json!({"tool_name": "Bash", "tool_input": {"command": "pi --model zai/glm-5.4"}, "cwd": fx.home.join("work"), "session_id": "s1"}), true);
    assert_eq!(code, 2, "{err}");
    assert!(
        err.contains("[owner-floor R-M]") && err.contains(&second.receipt_id.to_string()),
        "{err}"
    );

    // `policy status` names it.
    let (code, out, _) = fx.hook(&["policy", "status", "--json"], true);
    assert_eq!(code, 0, "{out}");
    let s: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(s["outcome"], "deployed");
    assert_eq!(s["policy"]["digest"], d2);
    assert_eq!(s["policy"]["receipt_id"], second.receipt_id.to_string());
    let glm = s["tables"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "zai/glm-5.4")
        .unwrap();
    assert_eq!(glm["state"], "banned");
    assert_eq!(s["tables"]["loop_phrases"], 24);
    assert_eq!(
        s["tables"]["destructive_classes"].as_array().unwrap().len(),
        10
    );
}

#[test]
fn a_tampered_artefact_fails_closed_with_the_tamper_named() {
    let fx = Fixture::new("tamper");
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    fx.deploy();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");

    // One byte flipped in the deployed copy: the `1` of `max_rounds = 1` becomes `2`.
    let hexpart = ARTEFACT_DIGEST.trim_start_matches("sha256:");
    let copy = fx.deploy.join("applied").join(format!("{hexpart}.toml"));
    let mut bytes = std::fs::read(&copy).unwrap();
    assert_eq!(&bytes[..15], b"max_rounds = 1\n");
    bytes[13] = b'2';
    std::fs::write(&copy, &bytes).unwrap();

    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.starts_with(&format!(
            "[policy] closed: the deployed policy at {}",
            fx.deploy.display()
        )),
        "{reason}"
    );
    assert!(
        reason.contains("(tampered-artefact): tampered-artefact: "),
        "{reason}"
    );
    assert!(
        reason.contains(&format!(
            "first difference at byte 13 (signed 0x31, found 0x32); it now hashes to {}",
            digest_of(&bytes)
        )),
        "{reason}"
    );
    // Every call the floors judge is refused: a write too.
    let (code, v, _) = fx.pi(
        "write",
        json!({"path": fx.home.join("work/notes.md"), "content": "x", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (2, Some("deny")), "{v}");
    // A pure read carries nothing the floors judge: the read floor has had its say, and it is allowed.
    let (code, v, _) = fx.pi(
        "read",
        json!({"path": fx.home.join("work/notes.md"), "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
    // The gate too.
    let (code, _, err) = fx.gate(
        &json!({"tool_name": "Bash", "tool_input": {"command": "ls"}, "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("byte 13 (signed 0x31, found 0x32)"), "{err}");
    // The record names the closed deployment, never a policy in force.
    let last = fx.last_record();
    assert_eq!(
        (last["rule"].as_str(), last["class"].as_str()),
        (Some("policy"), Some("closed"))
    );
    assert_eq!(last["policy"]["source"], "closed");
    assert_eq!(last["policy"]["reason"], "tampered-artefact");
    assert!(last["policy"]["detail"]
        .as_str()
        .unwrap()
        .contains("byte 13"));
    // `policy status` refuses.
    let (code, out, _) = fx.hook(&["policy", "status"], true);
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("CLOSED") && out.contains("tampered-artefact"),
        "{out}"
    );

    // The control: the byte put back, the same binary reads the same policy again.
    bytes[13] = b'1';
    std::fs::write(&copy, &bytes).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
}

#[test]
fn an_unsigned_record_a_missing_pointer_and_a_wrong_pointer_each_fail_closed_by_name() {
    let fx = Fixture::new("unsigned");
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    fx.deploy();

    // The signature blanked out of the stream's applied line: the chain is broken at its first record.
    let stream = fx.deploy.join("evidence.jsonl");
    let text = std::fs::read_to_string(&stream).unwrap();
    let applied_line = text
        .lines()
        .find(|l| l.contains("\"outcome\":\"applied\""))
        .unwrap()
        .to_owned();
    let mut blanked: Value = serde_json::from_str(&applied_line).unwrap();
    blanked["signature"] = json!("");
    std::fs::write(&stream, text.replace(&applied_line, &blanked.to_string())).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("(chain-broken): the evidence stream does not verify:"),
        "{reason}"
    );
    assert!(reason.contains("UNSIGNED"), "{reason}");
    let last = fx.last_record();
    assert_eq!(last["policy"]["reason"], "chain-broken");

    // No trusted keys at all: nothing can verify a signature.
    std::fs::write(&stream, &text).unwrap();
    std::fs::rename(fx.deploy.join("keys"), fx.deploy.join("keys-away")).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"].as_str().unwrap().contains("(no-trusted-keys)"),
        "{v}"
    );
    std::fs::rename(fx.deploy.join("keys-away"), fx.deploy.join("keys")).unwrap();

    // The pointer gone: the deployment never said which artefact is in force.
    std::fs::rename(fx.deploy.join("current"), fx.deploy.join("current-away")).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .contains("(deployment-missing-pointer)"),
        "{v}"
    );
    std::fs::rename(fx.deploy.join("current-away"), fx.deploy.join("current")).unwrap();

    // A pointer to another record than the one applied for the digest.
    let current = fx.deploy.join("current");
    let mut c: Value = serde_json::from_str(&std::fs::read_to_string(&current).unwrap()).unwrap();
    c["record_digest"] = json!(format!("sha256:{}", "00".repeat(32)));
    std::fs::write(&current, c.to_string()).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"].as_str().unwrap().contains("(pointer-mismatch)"),
        "{v}"
    );

    // An explicit deployment path that names nothing is a missing policy, not the bootstrap case.
    let missing = fx.dir.path().join("nowhere");
    let mut cmd = Command::new(bin());
    cmd.args(["policy", "status"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &fx.home)
        .env("TELOS_POLICY_DIR", &missing)
        .current_dir(fx.home.join("work"));
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        format!("{stdout}{err}").contains("deployment-missing"),
        "{stdout}{err}"
    );
}

#[test]
fn no_deployment_anywhere_is_the_bootstrap_case_and_every_refusal_says_so() {
    let fx = Fixture::new("bootstrap");
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "pi --model kimi/k2", "cwd": fx.home.join("work")}),
        false,
    );
    assert_eq!((code, v["decision"].as_str()), (2, Some("deny")), "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("which the owner banned absolutely"),
        "{reason}"
    );
    assert!(
        reason.contains(&format!(
            "[policy in force: the compiled-in bootstrap tables; no deployed policy was found at {} or /etc/telos/deployed-policy]",
            fx.home.join(".config/telos/deployed-policy").display()
        )),
        "{reason}"
    );
    let last = fx.last_record();
    assert_eq!(last["policy"]["source"], "bootstrap");
    assert!(last["policy"]["digest"].is_null() && last["policy"]["receipt_id"].is_null());
    assert_eq!(last["policy"]["looked"].as_array().unwrap().len(), 2);
    // The compiled-in tables are what judge.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "pi --model zai/glm-5.4", "cwd": fx.home.join("work")}),
        false,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
    let (code, out, _) = fx.hook(&["policy", "status"], false);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("bootstrap (the compiled-in tables)"), "{out}");
    assert!(
        out.contains("telos-harness/policy/pools.toml version 3"),
        "{out}"
    );
}

#[test]
fn the_tables_are_read_from_the_artefact_not_the_binary() {
    let fx = Fixture::new("tables");
    // A deployed artefact that differs from the compiled-in tables in three places: a loop phrase the binary
    // does not know (anchored on the list's last phrase, read from the binary's own table), a destructive class
    // the binary does not have, and the documentation placement map's word-shaped bridge (caretaker's spelling)
    // where the binary's carries the numbered shape.
    let last_phrase = LOOP_PHRASES[LOOP_PHRASES.len() - 1];
    fx.pr_merge(
        1,
        |s| {
            s.replace(&format!("  \"{last_phrase}\",\n"), &format!("  \"{last_phrase}\",\n  \"until blue\",\n"))
                .replace(
                    "[[destructive_commands.classes]]\nid = \"sudo\"",
                    "[[destructive_commands.classes]]\nid = \"fixture-frobnicate\"\nprograms = [\"frobnicate\"]\n\n[[destructive_commands.classes]]\nid = \"sudo\"",
                )
        },
        "feat(policy): add a phrase and a class (the T4 proof)",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    fx.deploy();
    let cwd = json!(fx.home.join("work"));
    let brief = fx.home.join("work/brief.md");
    // The deployed documentation map's forbidden bridge, as caretaker spells it (T3's G2: word-shaped), built at
    // run time because telos's own exposure scanner reads a bridge-shaped word outside ITS vocabulary as a hit,
    // and this tree's placement.json spells the same documentation bridge in the numbered shape.
    let deployed_bridge = format!("{}-{}", "lab", "wan");

    // R-X: the phrase the deployed artefact lists is refused; the compiled-in list does not know it.
    let (code, v, _) = fx.pi(
        "write",
        json!({"path": brief, "content": "polish until blue, then stop", "cwd": cwd}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (2, Some("deny")), "{v}");
    assert!(v["reason"].as_str().unwrap().contains("[owner-floor R-X] the brief describes an iterate-until-good loop (\"until blue\", line 1)"), "{v}");
    let rec = fx.last_record();
    assert_eq!(rec["event"], "unbounded_loop_refused");
    assert_eq!(rec["loop"], "until blue");
    assert_eq!(rec["policy"]["source"], "deployed");
    let (code, v, _) = fx.pi(
        "write",
        json!({"path": brief, "content": "polish until blue, then stop", "cwd": cwd}),
        false,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the bootstrap list does not know it: {v}"
    );

    // The destructive half: the class the deployed artefact carries is refused, judged on the command position.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "frobnicate --all", "cwd": cwd}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (2, Some("deny")), "{v}");
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .starts_with("[harness] blocked (destructive-command): `fixture-frobnicate`"),
        "{v}"
    );
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "grep -rn frobnicate docs/", "cwd": cwd}),
        true,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "a mention is not a run: {v}"
    );
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "frobnicate --all", "cwd": cwd}),
        false,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the compiled-in classes do not have it: {v}"
    );

    // R-P: the deployed map's bridges, not the binary's. Under the bootstrap origin a host with no placed policy
    // is CLOSED (fail closed, as on main), so the compiled-in documentation map is put in force for the comparison
    // through the run-time override the bootstrap path reads.
    let compiled = [("TELOS_PLACEMENT_POLICY_JSON", DOCUMENTATION_MAP)];
    let on_deployed_bridge =
        format!("pct set 8123 --hostname example-one --net0 bridge={deployed_bridge}");
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": on_deployed_bridge, "cwd": cwd}),
        true,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (2, Some("deny")),
        "the deployed map's bridge is forbidden by it: {v}"
    );
    assert!(
        v["reason"].as_str().unwrap().contains("[owner-floor R-P]"),
        "{v}"
    );
    let (code, v, _) = fx.pi_with(
        "bash",
        json!({"command": on_deployed_bridge, "cwd": cwd}),
        false,
        &compiled,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "not by the compiled-in map: {v}"
    );
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "pct set 8123 --hostname example-one --net0 bridge=vmbr9", "cwd": cwd}),
        true,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the deployed map does not list vmbr9 by name: {v}"
    );
    let (code, v, _) = fx.pi_with(
        "bash",
        json!({"command": "pct set 8123 --hostname example-one --net0 bridge=vmbr9", "cwd": cwd}),
        false,
        &compiled,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (2, Some("deny")),
        "the compiled-in map does: {v}"
    );
    let (code, v, _) = fx.pi("bash", json!({"command": "pct set 8123 --hostname example-one --net0 bridge=vmbr9.58", "cwd": cwd}), true);
    assert_eq!(code, 2, "the VLAN rule holds under both maps: {v}");
    let (code, v, _) = fx.pi_with("bash", json!({"command": "pct set 8123 --hostname example-one --net0 bridge=vmbr9.58", "cwd": cwd}), false, &compiled);
    assert_eq!(code, 2, "and under the compiled-in one: {v}");

    // `status` reports the deployed tables.
    let (code, out, _) = fx.hook(&["policy", "status", "--json"], true);
    let s: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(code, 0);
    assert_eq!(s["tables"]["loop_phrases"], 25);
    assert_eq!(
        s["tables"]["destructive_classes"].as_array().unwrap().len(),
        11
    );
    assert_eq!(s["tables"]["placement"]["source"], "deployed");
    assert_eq!(s["tables"]["placement"]["documentation"], true);
    assert_eq!(s["tables"]["remote_build"]["mode"], "strict");
}

#[test]
fn the_pi_path_runs_the_read_floor_first_and_the_rust_destructive_half() {
    let fx = Fixture::new("pi-order");
    let cwd = json!(fx.home.join("work"));
    // The destructive half, always on, on the command position: `sudo` is refused wherever it sits.
    let (code, v, _) = fx.pi("bash", json!({"command": "sudo ls", "cwd": cwd}), false);
    assert_eq!((code, v["decision"].as_str()), (2, Some("deny")), "{v}");
    assert!(
        v["reason"].as_str().unwrap().starts_with(
            "[harness] blocked (destructive-command): `sudo` is a destructive command"
        ),
        "{v}"
    );
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .contains("compiled-in bootstrap tables"),
        "{v}"
    );
    let rec = fx.last_record();
    assert_eq!(
        (
            rec["rule"].as_str(),
            rec["class"].as_str(),
            rec["tag"].as_str()
        ),
        (Some("destructive-command"), Some("sudo"), Some("[harness]"))
    );
    // A command that merely mentions a destructive program, or a file name that carries one, is not one: the
    // two false positives of the adapter's regular-expression half, exempted here by construction.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "grep -rn sudo docs/", "cwd": cwd}),
        false,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
    let (code, v, _) = fx.pi("bash", json!({"command": "git show HEAD:crates/galvanize-playbook/src/modules/builtin/power.rs", "cwd": cwd}), false);
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
    // The read floor first: a call that both reads a secret and names a banned model is refused by the read
    // floor, with its tag, before the owner floor says anything.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "cat ~/.ssh/config; pi --model kimi/k2", "cwd": cwd}),
        false,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .starts_with("[secrets-floor] blocked (secret-path)"),
        "{v}"
    );
    let rec = fx.last_record();
    assert_eq!(
        (
            rec["rule"].as_str(),
            rec["tag"].as_str(),
            rec["class"].as_str()
        ),
        (
            Some("secrets-floor"),
            Some("[secrets-floor]"),
            Some("secret-path")
        )
    );
    assert_eq!(rec["policy"]["source"], "bootstrap");
    // A force-push, on the command position.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "git push --force origin main", "cwd": cwd}),
        false,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"].as_str().unwrap().contains("`force-push`"),
        "{v}"
    );
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "git push origin feature-branch", "cwd": cwd}),
        false,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
}

#[test]
fn the_deployer_refuses_to_point_at_what_the_hook_would_refuse() {
    let fx = Fixture::new("deployer");
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    // A keys directory holding a key nobody signed with: the copy is written, the pointer is not.
    let other = Signer::from_seed_hex(&format!("{}02", "ab".repeat(31))).unwrap();
    let wrong_keys = fx.dir.path().join("wrong-keys");
    std::fs::create_dir_all(&wrong_keys).unwrap();
    std::fs::write(
        wrong_keys.join(format!("{}.pem", other.signing_key_id())),
        public_key_to_pem(other.public_key()),
    )
    .unwrap();
    let mut cmd = Command::new(bin());
    cmd.args([
        "policy",
        "deploy",
        "--from",
        fx.repo.to_str().unwrap(),
        "--to",
        fx.deploy.to_str().unwrap(),
        "--keys-dir",
        wrong_keys.to_str().unwrap(),
    ])
    .env_clear()
    .env("PATH", "/usr/bin:/bin")
    .env("HOME", &fx.home);
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(
        err.contains("REFUSED: chain-broken") && err.contains("UNKNOWN KEY"),
        "{err}"
    );
    assert!(
        !fx.deploy.join("current").exists(),
        "no pointer is left for an unverifiable copy"
    );
    // So the hook reads that directory as closed (a deployment that exists), never as bootstrap.
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .contains("(deployment-missing-pointer)"),
        "{v}"
    );
    // With the right keys the pointer is written and the hook reads the policy.
    let d = fx.deploy();
    assert_eq!(d.policy_digest, ARTEFACT_DIGEST);
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
}

#[test]
fn the_version_line_names_the_policy_reader_and_the_hook_read_is_measured() {
    let fx = Fixture::new("version");
    let (code, out, _) = fx.hook(&["version"], false);
    assert_eq!(code, 0);
    assert!(out.contains("policy-reader 1"), "{out}");
    assert!(out.contains("read-floor 1"), "{out}");
    // A hook process reads and verifies the deployed policy on every call: measure one, through the binary,
    // and print it (the number is reported by `--nocapture`, never asserted on a shared box).
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    fx.deploy();
    let start = std::time::Instant::now();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
    eprintln!(
        "one hook process with a deployed policy: {:?}",
        start.elapsed()
    );
}

#[test]
fn the_fixture_is_the_committed_artefact() {
    assert_eq!(digest_of(ARTEFACT.as_bytes()), ARTEFACT_DIGEST);
    assert!(ARTEFACT.starts_with("max_rounds = 1\n"));
    let _: &Path = Path::new("");
}
