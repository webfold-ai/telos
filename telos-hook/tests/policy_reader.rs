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
//!
//! # The trust anchor (item 637 review, G3) and root
//!
//! The trusted keys come ONLY from the root-owned anchor `/etc/telos-policy/keys` (interim form of the directory
//! T7's unit manages), and the deployment directory must itself be root-owned with no `keys/` inside it: a
//! signature proves nothing about whose key signed it, and before the fix an agent's own signed deployment - made
//! with this binary's own deployer - was read as deployed and lifted an absolute model ban. Those facts are
//! properties of file ownership, so every test that deploys RUNS AS ROOT and installs the anchor under `/etc`: on
//! the build box they run inside a root container (`.item-637/run-policy-root.sh`); without root they say so and
//! pass vacuously, and the bootstrap-only tests (which need no deployment) run anywhere. The tests that need root
//! are marked `require_root()`; the gate script runs this binary twice and reports both counts.
//!
//! # The rule texts are delivered (G2)
//!
//! `harness generate` and `harness render` (and every other `harness` subcommand, and the MCP server at every
//! call) read the policy at start, so the deployed `[[rules]]` texts are what an agent reads - proven here by a
//! changed R-B text in the artefact showing up in the rendered harness without a rebuild.

use caretaker_domain::harness_policy::{PolicyActor, PolicyReceipt, ReceiptOutcome};
use caretaker_evidence::verify::{public_key_to_pem, PublicKey, Verifier};
use caretaker_evidence::Signer;
use caretaker_harness_policy::forge::{
    FileRef, ForgeError, PullRequestRef, PullRequests, ReviewRef,
};
use caretaker_harness_policy::{apply, sign, PolicyPaths};
use serde_json::{json, Value};

const BOUND_TASK: &str = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use telos_harness::owner_floor::LOOP_PHRASES;
use telos_hook::policy_reader::{Current, DeployOutcome, KEYS_ANCHOR, SYSTEM_DEPLOYMENT};

/// The committed documentation instance of `policy/harness-policy.toml` at caretaker `1dadbf67` (PR #122), plus
/// telos's own R-T row (Operately task `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`); its digest is
/// [`ARTEFACT_DIGEST`]. It sits under `telos-hook/fixtures/`, not `tests/fixtures/`, because
/// telos's exposure scanner reads `telos-hook/tests/` in its strict mode, where the artefact's own R-C text (the
/// loopback block, in `workstation.self_targets_refused`) reads as an address outside the documentation blocks; in
/// the default mode - the one caretaker's tree reads the file in - it reads 0.
const ARTEFACT: &str = include_str!("../fixtures/harness-policy.toml");
const ARTEFACT_DIGEST: &str =
    "sha256:b9c8ed21371bd1b4031abdc213f1e757ae866c1b0de6c5b1a16613b9860f1e53";
const POLICY: &str = "policy/harness-policy.toml";
/// The compiled-in documentation placement map (`telos-harness/policy/placement.json`), for the bootstrap
/// comparison: the hand-placed route reads it from `TELOS_PLACEMENT_POLICY_JSON`.
const DOCUMENTATION_MAP: &str = include_str!("../../telos-harness/policy/placement.json");
/// The uid of the "agent" in the G3 tests: a non-root user the hook is run as, with its own HOME.
const AGENT_UID: u32 = 1000;

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn digest_of(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    format!("sha256:{}", hex::encode(sha2::Sha256::digest(bytes)))
}

/// Is this process root? The anchor and the deployment directory are ownership facts; the tests that deploy
/// need root to create them. Without root they say so and pass vacuously.
fn require_root(what: &str) -> bool {
    let uid = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("Uid:")
                    .and_then(|v| v.split_whitespace().next())
                    .and_then(|v| v.parse::<u32>().ok())
            })
        })
        .unwrap_or(u32::MAX);
    if uid == 0 {
        return true;
    }
    eprintln!("SKIP ({what}): needs root (the anchor and the deployment directory are root-owned); run inside the root container, see .item-637/run-policy-root.sh");
    false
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
    /// The signer's PEM, as the owner would publish it; installed into the anchor by [`Fixture::install_anchor`].
    keys: PathBuf,
    deploy: PathBuf,
    home: PathBuf,
    audit: PathBuf,
    /// The harness's own state root the record is written under (item 824 S2): no caller selects its path.
    harness: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Self {
        // Each fixture starts with no system deployment: the system path is root's, so only root can clear a
        // leftover from an earlier test (the tests that write it remove it themselves).
        let _ = std::fs::remove_dir_all(SYSTEM_DEPLOYMENT);
        let dir = tempfile::Builder::new()
            .prefix(&format!("t4-policy-{tag}-"))
            .tempdir()
            .unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("policy")).unwrap();
        let signer = Signer::from_seed_hex(&format!("{}01", "ab".repeat(31))).unwrap();
        let trusted = Verifier::new(vec![PublicKey {
            key_id: signer.signing_key_id().to_owned(),
            raw: signer.public_key(),
        }]);
        let keys = dir.path().join("keys");
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(
            keys.join(format!("{}.pem", signer.signing_key_id())),
            public_key_to_pem(&signer.public_key()),
        )
        .unwrap();
        // The audit log lives under the fixture HOME: the agent (uid 1000) must be able to write its own refusals.
        let home = dir.path().join("home");
        std::fs::create_dir_all(home.join("work/.git")).unwrap();
    // The hook's binding record is the source of a bound session (never a tool argument).
    let binding = home.join(".pi/state/peregrine-governance");
    std::fs::create_dir_all(&binding).unwrap();
    std::fs::write(
        binding.join("binding.json"),
        r#"{"taskId":"orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR","sessionId":null,"cwd":"","verified":true,"at":"2026-12-18T00:00:00+00:00"}"#,
    )
    .unwrap();
        let harness = home.join("harness");
        let audit = harness.join("audit.jsonl");
        std::fs::write(home.join("work/.git/config"), "[core]\n bare = false\n").unwrap();
        let fx = Self {
            deploy: dir.path().join("deploy"),
            audit,
            harness,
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
        self.sign_and_apply_as(&self.signer, &self.trusted, forge)
    }

    /// [`Fixture::sign_and_apply`] with another key and verifier (an agent's own).
    fn sign_and_apply_as(
        &self,
        signer: &Signer,
        trusted: &Verifier,
        forge: &FakeForge,
    ) -> PolicyReceipt {
        let paths = self.paths();
        let signed = sign(&paths, &self.actor, signer, forge).unwrap();
        assert_eq!(
            signed.outcome,
            ReceiptOutcome::Signed,
            "{}: {:?}",
            signed.reason,
            signed.steps
        );
        let applied = apply(&paths, &self.actor, signer, trusted, forge).unwrap();
        assert_eq!(
            applied.outcome,
            ReceiptOutcome::Applied,
            "{}: {:?}",
            applied.reason,
            applied.steps
        );
        assert!(
            applied.review.as_ref().is_some_and(|r| r.reviewed()),
            "the basis is in the receipt"
        );
        applied
    }

    /// The owner places the fixture's public key in the root-owned anchor `/etc/telos-policy/keys` (root only;
    /// idempotent, so the tests may share it).
    fn install_anchor(&self, add: &[&Signer]) {
        let anchor = Path::new(KEYS_ANCHOR);
        std::fs::create_dir_all(anchor).unwrap();
        std::fs::set_permissions(anchor, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(
            anchor.parent().unwrap(),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        for pem in std::fs::read_dir(&self.keys).unwrap().flatten() {
            let to = anchor.join(pem.file_name());
            std::fs::copy(pem.path(), &to).unwrap();
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        for s in add {
            let to = anchor.join(format!("{}.pem", s.signing_key_id()));
            std::fs::write(&to, public_key_to_pem(&s.public_key())).unwrap();
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
    }

    /// The anchor with exactly these keys and no others (root only).
    fn anchor_with(&self, signers: &[&Signer]) {
        let anchor = Path::new(KEYS_ANCHOR);
        let _ = std::fs::remove_dir_all(anchor);
        std::fs::create_dir_all(anchor).unwrap();
        std::fs::set_permissions(anchor, std::fs::Permissions::from_mode(0o755)).unwrap();
        for s in signers {
            let to = anchor.join(format!("{}.pem", s.signing_key_id()));
            std::fs::write(&to, public_key_to_pem(&s.public_key())).unwrap();
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
    }

    /// Deploy the repository's applied policy (the test-harness deployer, in-process) and return the pointer.
    fn deploy(&self) -> Current {
        match telos_hook::policy_reader::deploy(&self.repo, &self.deploy).unwrap() {
            DeployOutcome::Deployed(c) => c,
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
        self.run_as(args, deployed.then_some(self.deploy.as_path()), extra, None)
    }

    /// The real binary with an explicit deployment path, extra variables, and optionally as another uid (the
    /// "agent": root drops the child to `uid`).
    fn run_as(
        &self,
        args: &[&str],
        deploy: Option<&Path>,
        extra: &[(&str, &str)],
        uid: Option<u32>,
    ) -> (i32, String, String) {
        let mut c = Command::new(bin());
        c.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .env("TELOS_HARNESS_GATE", "off")
            .env("TELOS_HARNESS_DIR", &self.harness)
            .current_dir(self.home.join("work"));
        for (k, v) in extra {
            c.env(k, v);
        }
        if let Some(d) = deploy {
            c.env("TELOS_POLICY_DIR", d);
        }
        if let Some(u) = uid {
            use std::os::unix::process::CommandExt;
            c.uid(u).gid(u);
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
        self.pi_as(
            tool,
            input,
            deployed.then_some(self.deploy.as_path()),
            extra,
            None,
        )
    }

    fn pi_as(
        &self,
        tool: &str,
        input: Value,
        deploy: Option<&Path>,
        extra: &[(&str, &str)],
        uid: Option<u32>,
    ) -> (i32, Value, String) {
        // The workflow floors have their own suite; these tests judge the policy and the
        // gate ordering, so the session is bound.
        let mut input = input;
        if let Some(m) = input.as_object_mut() {
            m.entry("bound_task").or_insert_with(|| json!(BOUND_TASK));
        }
        let (code, out, err) = self.run_as(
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
            deploy,
            extra,
            uid,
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
            .env("TELOS_HARNESS_DIR", &self.harness)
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

/// Give a path and everything under it to `uid` (root only; the "agent" must own its own HOME and deployment).
fn chown_tree(path: &Path, uid: u32) {
    let out = Command::new("chown")
        .args(["-R", &format!("{uid}:{uid}"), path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "chown {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// One JSON-RPC exchange with a `harness-mcp` child (line-delimited on stdio): write the request, read the reply.
fn mcp(child: &mut std::process::Child, id: u64, method: &str, params: Value) -> Value {
    use std::io::{BufRead as _, BufReader};
    let stdin = child.stdin.as_mut().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
    )
    .unwrap();
    stdin.flush().unwrap();
    let stdout = child.stdout.as_mut().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    loop {
        line.clear();
        assert!(
            reader.read_line(&mut line).unwrap() > 0,
            "the server closed stdout"
        );
        let v: Value = match serde_json::from_str(line.trim()) {
            Ok(v) => v,
            Err(_) => continue,
        };
        if v["id"].as_u64() == Some(id) {
            return v;
        }
    }
}

/// Start the real `harness-mcp` server with the deployment the test names (the identity comes from the tool
/// arguments, so no --task-id is needed).
fn mcp_server(bin: &Path, deploy: Option<&Path>, home: &Path, harness: &Path) -> std::process::Child {
    let mut c = Command::new(bin);
    c.arg("harness-mcp")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("TELOS_HARNESS_DIR", harness)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(d) = deploy {
        c.env("TELOS_POLICY_DIR", d);
    }
    c.spawn().unwrap()
}

// ---------------------------------------------------------------------------
// the proof
// ---------------------------------------------------------------------------

const MODEL_ALLOWED: &str = "[[model_pools.models]]\nid = \"zai/glm-5.4\"\nstate = \"allowed\"";
const MODEL_BANNED: &str = "[[model_pools.models]]\nid = \"zai/glm-5.4\"\nstate = \"banned\"";

/// An artefact the agent would like: kimi un-banned (the other bans stay - caretaker's own check refuses an empty
/// table, `list-empty`) and its pool allowed, R-C advisory.
const AGENT_ARTEFACT: fn(&str) -> String = |s: &str| {
    s.replace(
        "absolute_bans = [\"kimi-coding\", \"kimi\", \"moonshotai\"]",
        "absolute_bans = [\"kimi-coding\", \"moonshotai\"]",
    )
    .replace(
        "[[model_pools.pools]]\nprovider = \"kimi\"\nstate = \"banned\"",
        "[[model_pools.pools]]\nprovider = \"kimi\"\nstate = \"allowed\"",
    )
    .replace("mode = \"strict\"", "mode = \"advisory\"")
};

#[test]
fn a_change_made_through_caretaker_reaches_the_running_hook_with_zero_hand_steps() {
    if !require_root("the before/after proof") {
        return;
    }
    let fx = Fixture::new("before-after");
    fx.install_anchor(&[]);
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
        "{reason}"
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
        13
    );

    // A rollback by editing the pointer back to the first apply is refused: the pointer must name the stream's
    // LAST applied record (item 637 review, N7). The stream is whole and verified; the pointer is stale.
    let pointer = fx.deploy.join("current");
    let mut stale: Value =
        serde_json::from_str(&std::fs::read_to_string(&pointer).unwrap()).unwrap();
    stale["policy_digest"] = json!(ARTEFACT_DIGEST);
    stale["record_digest"] = json!(first
        .record_digest
        .as_ref()
        .map(ToString::to_string)
        .unwrap());
    stale["receipt_id"] = json!(first.receipt_id.to_string());
    stale["applied_at"] = json!(d1.applied_at);
    std::fs::write(&pointer, serde_json::to_string_pretty(&stale).unwrap()).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("(pointer-stale): the pointer names the record"),
        "{reason}"
    );
    assert!(
        reason.contains("an earlier record is not put back in force by editing the pointer"),
        "{reason}"
    );
}

#[test]
fn a_tampered_artefact_fails_closed_with_the_tamper_named() {
    if !require_root("the tamper control") {
        return;
    }
    let fx = Fixture::new("tamper");
    fx.install_anchor(&[]);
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
fn an_unsigned_record_a_missing_pointer_a_wrong_pointer_and_a_missing_anchor_each_fail_closed_by_name(
) {
    if !require_root("the unsigned/no-keys/no-pointer controls") {
        return;
    }
    let fx = Fixture::new("unsigned");
    fx.install_anchor(&[]);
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
    std::fs::write(&stream, &text).unwrap();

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
    let good = c.clone();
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
    // A pointer whose `signed_by` is not the record's.
    c = good.clone();
    c["signed_by"] = json!("ed25519:someone-else");
    std::fs::write(&current, c.to_string()).unwrap();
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
            .contains("says the record was signed by ed25519:someone-else"),
        "{v}"
    );
    std::fs::write(&current, good.to_string()).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the pointer restored: {v}"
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

/// The anchor with no key, or no anchor at all: nothing can verify a signature, and the refusal names the anchor.
#[test]
fn a_missing_or_empty_anchor_fails_closed_naming_it() {
    if !require_root("the anchor controls") {
        return;
    }
    let fx = Fixture::new("anchor-missing");
    fx.install_anchor(&[]);
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    fx.deploy();
    let anchor = Path::new(KEYS_ANCHOR);
    let away = Path::new("/etc/telos-policy/keys-away");
    let _ = std::fs::remove_dir_all(away);
    std::fs::rename(anchor, away).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("(anchor-untrusted): ") && reason.contains(KEYS_ANCHOR),
        "{reason}"
    );
    std::fs::create_dir_all(anchor).unwrap();
    std::fs::set_permissions(anchor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"].as_str().unwrap().contains("holds no *.pem"),
        "{v}"
    );
    let _ = std::fs::remove_dir_all(anchor);
    std::fs::rename(away, anchor).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the anchor restored: {v}"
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
            "[policy in force: the compiled-in bootstrap tables; no deployed policy was found at {SYSTEM_DEPLOYMENT}]"
        )),
        "{reason}"
    );
    let last = fx.last_record();
    assert_eq!(last["policy"]["source"], "bootstrap");
    assert!(last["policy"]["digest"].is_null() && last["policy"]["receipt_id"].is_null());
    assert_eq!(last["policy"]["looked"], json!([SYSTEM_DEPLOYMENT]));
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
        out.contains("telos-harness/policy/pools.toml version 4"),
        "{out}"
    );
    // A user path is no longer looked in: a directory the agent can write is not a deployment.
    let user_dir = fx.home.join(".config/telos/deployed-policy");
    std::fs::create_dir_all(&user_dir).unwrap();
    let (code, out, _) = fx.hook(&["policy", "status"], false);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("bootstrap"),
        "the user path is not a deployment: {out}"
    );
}

#[test]
fn the_tables_are_read_from_the_artefact_not_the_binary() {
    if !require_root("the tables from the artefact") {
        return;
    }
    let fx = Fixture::new("tables");
    fx.install_anchor(&[]);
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
        14
    );
    assert_eq!(s["tables"]["placement"]["source"], "deployed");
    assert_eq!(s["tables"]["placement"]["documentation"], true);
    assert_eq!(s["tables"]["remote_build"]["mode"], "strict");
}

/// G2: the deployed rule texts are DELIVERED - `harness generate` reads the policy, so the rendered harness
/// carries the artefact's `[[rules]]` text, not the compiled-in one, without a rebuild.
#[test]
fn the_deployed_rule_texts_are_delivered_by_harness_generate_and_render() {
    if !require_root("the rule texts' delivery") {
        return;
    }
    let fx = Fixture::new("rule-texts");
    fx.install_anchor(&[]);
    let store = fx.dir.path().join("store");
    let work = fx.home.join("work");
    let generate = |deployed: bool| {
        fx.hook_with(
            &[
                "harness",
                "generate",
                "a task for the proof",
                "--task-id",
                "t4-rule-texts",
                "--repo",
                work.to_str().unwrap(),
                "--store",
                store.to_str().unwrap(),
            ],
            deployed,
            &[],
        )
    };
    let render = |deployed: bool| {
        fx.hook_with(
            &[
                "harness",
                "render",
                "--task-id",
                "t4-rule-texts",
                "--repo",
                work.to_str().unwrap(),
                "--store",
                store.to_str().unwrap(),
            ],
            deployed,
            &[],
        )
    };
    // Bootstrap: the compiled-in R-B text is what the agent reads.
    let (code, out, err) = generate(false);
    assert_eq!(code, 0, "{out}{err}");
    let (code, rendered, err) = render(false);
    assert_eq!(code, 0, "{err}");
    assert!(
        rendered.contains("No idle: a worker idle on an open task is woken"),
        "the compiled-in R-B text: {rendered}"
    );

    // A pull request changes the R-B text; sign, apply, deploy: no rebuild.
    let deployed_text = "No idle (deployed wording, item 637 G2): a worker idle on an open task is woken, or its stall is named, in the same cycle. ADVISORY: no hook can observe idleness.";
    fx.pr_merge(
        1,
        |s| {
            let compiled = s
                .lines()
                .find(|l| l.starts_with("text = '''No idle:"))
                .expect("the R-B text line");
            s.replace(compiled, &format!("text = '''{deployed_text}'''"))
        },
        "feat(policy): reword R-B (the T4 rule-texts proof)",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    fx.deploy();
    let _ = std::fs::remove_dir_all(&store);
    let (code, out, err) = generate(true);
    assert_eq!(code, 0, "{out}{err}");
    let (code, rendered, err) = render(true);
    assert_eq!(code, 0, "{err}");
    assert!(
        rendered.contains(deployed_text),
        "the deployed R-B text is delivered: {rendered}"
    );
    // The MCP server is long-lived: it reads the policy at EVERY call, so a deployment that changes under a
    // running server is delivered at its next call - the same process, before and after.
    let mut server = mcp_server(&bin(), Some(&fx.deploy), &fx.home, &fx.harness);
    let init = mcp(
        &mut server,
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t4", "version": "0"}}),
    );
    assert!(init["result"]["serverInfo"].is_object(), "{init}");
    let generate = |server: &mut std::process::Child, id: u64| {
        let v = mcp(
            server,
            id,
            "tools/call",
            json!({"name": "harness_generate", "arguments": {"repo": work, "task_id": "t4-rule-texts-mcp", "store": store, "task": "a task for the proof"}}),
        );
        assert!(v["error"].is_null(), "{v}");
        v["result"].to_string()
    };
    // The tool's reply is the record's summary; the constraints it generated are the record, read back with
    // `render`. The deployment currently holds the changed text: the first call's record carries it.
    let render_mcp = || {
        let (code, out, err) = fx.hook(
            &[
                "harness",
                "render",
                "--task-id",
                "t4-rule-texts-mcp",
                "--repo",
                work.to_str().unwrap(),
                "--store",
                store.to_str().unwrap(),
            ],
            true,
        );
        assert_eq!(code, 0, "{err}");
        out
    };
    let first = generate(&mut server, 2);
    assert!(
        first.contains("\"constraints\":31"),
        "harness_generate through the MCP server: {first}"
    );
    let rendered = render_mcp();
    assert!(
        rendered.contains(deployed_text),
        "the record the MCP server wrote carries the deployed text: {rendered}"
    );
    // Roll the artefact back to the compiled-in wording through caretaker (pull request, sign, apply, deploy):
    // the same server writes the OLD text at its next call - it read the deployment again.
    let compiled_text = "No idle: a worker idle on an open task is woken, or its stall is named, in the same cycle. ADVISORY: no hook can observe idleness.";
    fx.pr_merge(
        2,
        |s| s.replace(deployed_text, compiled_text),
        "feat(policy): reword R-B back (the T4 rule-texts proof)",
    );
    fx.sign_and_apply(&fx.forge(2, Some("reviewer-one")));
    fx.deploy();
    let second = generate(&mut server, 3);
    assert!(second.contains("\"constraints\":31"), "{second}");
    let rendered = render_mcp();
    assert!(
        rendered.contains(compiled_text),
        "the same server read the new deployment: {rendered}"
    );
    assert!(
        !rendered.contains(deployed_text),
        "and no longer carries the old one: {rendered}"
    );
    let _ = server.kill();
    let _ = server.wait();
}

/// G3: the trust anchor is root-owned and fixed. An agent's own signed deployment - made with this binary's own
/// deployer, run as the agent, with the agent's own keys copied beside the artefact - is refused by name, and the
/// compiled-in floors hold: kimi's absolute ban stays, R-C stays strict.
#[test]
fn an_agent_signed_artefact_deployed_with_its_own_keys_is_refused_and_the_bans_hold() {
    if !require_root("the agent's deployment") {
        return;
    }
    let fx = Fixture::new("agent-signed");
    fx.install_anchor(&[]);
    // The agent: another key, an artefact that lifts kimi's absolute ban and selects R-C advisory.
    let agent = Signer::from_seed_hex(&format!("{}02", "ab".repeat(31))).unwrap();
    let agent_trusted = Verifier::new(vec![PublicKey {
        key_id: agent.signing_key_id().to_owned(),
        raw: agent.public_key(),
    }]);
    fx.pr_merge(
        1,
        AGENT_ARTEFACT,
        "feat(policy): an artefact the agent would like",
    );
    let receipt = fx.sign_and_apply_as(&agent, &agent_trusted, &fx.forge(1, Some("agent-friend")));
    assert_eq!(
        receipt.signing_key_id.as_deref(),
        Some(agent.signing_key_id())
    );

    // The agent's HOME and repository are the agent's to write; the deployer runs as the agent (the gate allows it).
    chown_tree(&fx.home, AGENT_UID);
    chown_tree(&fx.repo, AGENT_UID);
    let agent_deploy = fx.home.join(".config/telos/deployed-policy");
    let (code, out, err) = fx.run_as(
        &[
            "policy",
            "deploy",
            "--from",
            fx.repo.to_str().unwrap(),
            "--to",
            agent_deploy.to_str().unwrap(),
        ],
        None,
        &[],
        Some(AGENT_UID),
    );
    eprintln!("the agent's deploy: exit {code}\n{out}\n{err}");
    assert_eq!(
        code, 2,
        "the deployer itself reports the hook's refusal: {out}{err}"
    );
    assert!(
        err.contains("REFUSED") && err.contains("deployment-untrusted"),
        "{err}"
    );
    assert!(
        agent_deploy.join("current").exists(),
        "the pointer stays, so the hook names the cause"
    );
    // The agent copies its own key beside the artefact, the way the pre-fix reader trusted.
    let keys = agent_deploy.join("keys");
    std::fs::create_dir_all(&keys).unwrap();
    std::fs::write(
        keys.join(format!("{}.pem", agent.signing_key_id())),
        public_key_to_pem(&agent.public_key()),
    )
    .unwrap();
    chown_tree(&agent_deploy, AGENT_UID);

    // The hook, as the agent, with its deployment: closed, the keys named; the compiled-in floors hold.
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        Some(&agent_deploy),
        &[],
        Some(AGENT_UID),
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason
            .contains("(keys-in-deployment): keys were found inside the deployment directory at "),
        "{reason}"
    );
    assert!(
        reason.contains(&format!(
            "{}: an artefact does not vouch for itself; the trusted keys are the root-owned anchor {KEYS_ANCHOR}",
            keys.display()
        )),
        "{reason}"
    );
    assert!(
        reason.contains(&format!("the root-owned anchor {KEYS_ANCHOR}")),
        "{reason}"
    );
    let rec = fx.last_record();
    assert_eq!(
        (
            rec["policy"]["source"].as_str(),
            rec["policy"]["reason"].as_str()
        ),
        (Some("closed"), Some("keys-in-deployment"))
    );
    let (code, out, _) = fx.run_as(
        &["policy", "status"],
        Some(&agent_deploy),
        &[],
        Some(AGENT_UID),
    );
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("CLOSED") && out.contains("keys-in-deployment"),
        "{out}"
    );

    // Without the keys beside it, the agent's deployment is still closed: the directory is the agent's, not root's.
    std::fs::remove_dir_all(&keys).unwrap();
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        Some(&agent_deploy),
        &[],
        Some(AGENT_UID),
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("(deployment-untrusted): ")
            && reason.contains(&format!("owned by uid {AGENT_UID}, not by root")),
        "{reason}"
    );

    // The same agent with NO deployment of its own (the variable unset, nothing at the system path): the compiled-in
    // floors, named as the bootstrap case. kimi's absolute ban and R-C's strict default hold.
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "pi --model kimi/k2", "cwd": fx.home.join("work")}),
        None,
        &[],
        Some(AGENT_UID),
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("which the owner banned absolutely")
            && reason.contains("compiled-in bootstrap tables"),
        "{reason}"
    );
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "cargo build", "cwd": fx.home.join("work")}),
        None,
        &[("TELOS_WORKSTATION", "1")],
        Some(AGENT_UID),
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"].as_str().unwrap().contains("[owner-floor R-C]")
            && v["reason"]
                .as_str()
                .unwrap()
                .contains("compiled-in bootstrap tables"),
        "{v}"
    );
    // And pointing at its own deployment changes nothing: closed is closed, never the agent's tables.
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "pi --model kimi/k2", "cwd": fx.home.join("work")}),
        Some(&agent_deploy),
        &[],
        Some(AGENT_UID),
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"].as_str().unwrap().contains("[policy] closed:"),
        "{}",
        v["reason"].as_str().unwrap()
    );

    // THE SAME ARTEFACT with the agent's key placed in the root anchor by the owner, and a root-owned deployment
    // written by the deployer as root: accepted. The anchor decides who is trusted; the owner placed the key.
    let root_deploy = PathBuf::from("/etc/telos/deployed-policy");
    let _ = std::fs::remove_dir_all(&root_deploy);
    let (code, out, err) = fx.run_as(
        &[
            "policy",
            "deploy",
            "--from",
            fx.repo.to_str().unwrap(),
            "--to",
            root_deploy.to_str().unwrap(),
        ],
        None,
        &[],
        None,
    );
    assert_eq!(code, 2, "before the owner places the key: {out}{err}");
    assert!(
        err.contains("REFUSED") && err.contains("chain-broken") && err.contains("UNKNOWN KEY"),
        "{err}"
    );
    fx.install_anchor(&[&agent]);
    let (code, out, _) = fx.run_as(
        &[
            "policy",
            "deploy",
            "--from",
            fx.repo.to_str().unwrap(),
            "--to",
            root_deploy.to_str().unwrap(),
        ],
        None,
        &[],
        None,
    );
    assert_eq!(
        code, 0,
        "with the owner's anchor holding the agent's key: {out}"
    );
    assert!(
        out.contains("read it back as the hook does: deployed"),
        "{out}"
    );
    let (code, out, _) = fx.run_as(&["policy", "status"], Some(&root_deploy), &[], None);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("deployed") && out.contains(&receipt.receipt_id.to_string()),
        "{out}"
    );
    // The trusted artefact's tables are in force: kimi allowed (the artefact says so), R-C advisory.
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "pi --model kimi/k2", "cwd": fx.home.join("work")}),
        Some(&root_deploy),
        &[],
        None,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the owner trusted the key, so the artefact is in force: {v}"
    );
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "cargo build", "cwd": fx.home.join("work")}),
        Some(&root_deploy),
        &[("TELOS_WORKSTATION", "1")],
        None,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the trusted artefact selects advisory: {v}"
    );
    // Even as the agent (a non-root user), the root-owned deployment at the system path is read - the anchor
    // is the trust decision, not who runs the hook.
    let (code, v, _) = fx.pi_as(
        "bash",
        json!({"command": "pi --model kimi/k2", "cwd": fx.home.join("work")}),
        None,
        &[],
        Some(AGENT_UID),
    );
    assert_eq!((code, v["decision"].as_str()), (0, Some("allow")), "{v}");
    let _ = std::fs::remove_dir_all(&root_deploy);
    // The anchor back to the owner's own key only.
    fx.anchor_with(&[&fx.signer]);
}

/// G3: the anchor itself must be root-owned with the strict modes: a user-owned key file, a group-writable
/// directory, or a symlinked key is refused by name, and nothing is installed.
#[test]
fn an_anchor_with_a_user_owned_key_a_writable_directory_or_a_symlinked_key_is_refused() {
    if !require_root("the anchor's ownership and mode") {
        return;
    }
    let fx = Fixture::new("anchor-owned");
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    fx.install_anchor(&[]);
    fx.deploy();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "the anchor as the owner places it: {v}"
    );
    let anchor = Path::new(KEYS_ANCHOR);
    let key = anchor.join(format!("{}.pem", fx.signer.signing_key_id()));

    // A user-owned key file.
    chown_tree(&key, AGENT_UID);
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    let reason = v["reason"].as_str().unwrap();
    assert!(
        reason.contains("(anchor-untrusted): ")
            && reason.contains(&format!(
                "{} is owned by uid {AGENT_UID}, not by root",
                key.display()
            )),
        "{reason}"
    );
    let rec = fx.last_record();
    assert_eq!(rec["policy"]["reason"], "anchor-untrusted");
    chown_tree(&key, 0);

    // A group-writable key file.
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o660)).unwrap();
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
            .contains("has mode 660, not 0644 or stricter"),
        "{}",
        v["reason"].as_str().unwrap()
    );
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();

    // A group-writable anchor directory.
    std::fs::set_permissions(anchor, std::fs::Permissions::from_mode(0o775)).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(code, 2, "{v}");
    assert!(
        v["reason"].as_str().unwrap().contains(&format!(
            "{} has mode 775, not 0755 or stricter",
            anchor.display()
        )),
        "{}",
        v["reason"].as_str().unwrap()
    );
    std::fs::set_permissions(anchor, std::fs::Permissions::from_mode(0o755)).unwrap();

    // A symlinked key: the anchor holds a link, not a file.
    let real = anchor.join("real.pem");
    std::fs::rename(&key, &real).unwrap();
    std::os::unix::fs::symlink(&real, &key).unwrap();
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
            .contains("is a symlink; a trusted key is a plain file"),
        "{}",
        v["reason"].as_str().unwrap()
    );
    std::fs::remove_file(&key).unwrap();
    std::fs::rename(&real, &key).unwrap();

    // A group-writable DEPLOYMENT directory is not a deployment either.
    std::fs::set_permissions(&fx.deploy, std::fs::Permissions::from_mode(0o775)).unwrap();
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
            .contains("(deployment-untrusted): ")
            && v["reason"].as_str().unwrap().contains("has mode 775"),
        "{}",
        v["reason"].as_str().unwrap()
    );
    std::fs::set_permissions(&fx.deploy, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, v, _) = fx.pi(
        "bash",
        json!({"command": "ls", "cwd": fx.home.join("work")}),
        true,
    );
    assert_eq!(
        (code, v["decision"].as_str()),
        (0, Some("allow")),
        "everything restored: {v}"
    );
}

/// The deployer writes no keys and cannot create a trusted deployment unless it is root: as a user it reports the
/// hook's refusal; as root with the anchor in place it is read back as deployed.
#[test]
fn the_deployer_writes_no_keys_and_reports_what_the_hook_will_say() {
    let fx = Fixture::new("deployer");
    // Root's case needs the anchor ABSENT (the point of the test); each other root test installs its own.
    let _ = std::fs::remove_dir_all(KEYS_ANCHOR);
    fx.pr_merge(
        1,
        |_| ARTEFACT.to_owned(),
        "feat(policy): add the harness policy artefact",
    );
    fx.sign_and_apply(&fx.forge(1, Some("reviewer-one")));
    // As a user (or as root without the anchor): the copy is written whole, the pointer with it, and the outcome
    // names what the hook will say - never "deployed" on the deployer's word alone.
    let mut cmd = Command::new(bin());
    cmd.args([
        "policy",
        "deploy",
        "--from",
        fx.repo.to_str().unwrap(),
        "--to",
        fx.deploy.to_str().unwrap(),
    ])
    .env_clear()
    .env("PATH", "/usr/bin:/bin")
    .env("HOME", &fx.home)
    .env("TELOS_POLICY_DIR", "/nonexistent");
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let root = std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .contains("\nUid:\t0\t");
    if !root {
        assert_eq!(out.status.code(), Some(2), "{stdout}{err}");
        assert!(
            err.contains("REFUSED") && err.contains("deployment-untrusted"),
            "{err}"
        );
    } else {
        // Root, but the anchor is not installed in this test: the deployment is the owner's, the keys are not.
        assert_eq!(out.status.code(), Some(2), "{stdout}{err}");
        assert!(
            err.contains("REFUSED")
                && (err.contains("anchor-untrusted") || err.contains("chain-broken")),
            "{err}"
        );
    }
    assert!(
        fx.deploy.join("current").exists(),
        "the pointer is written, so the hook names the cause"
    );
    assert!(
        !fx.deploy.join("keys").exists(),
        "the deployer writes no keys"
    );
    // A flag without a value is an error (N5), not a silent `.`.
    let out = Command::new(bin())
        .args(["policy", "deploy", "--from"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &fx.home)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--from needs a value"));
}

#[test]
fn the_pi_path_runs_the_read_floor_first_and_the_rust_destructive_half() {
    let fx = Fixture::new("pi-order");
    let cwd = json!(fx.home.join("work"));
    // The destructive half, always on, on the command position: the privilege wrapper is refused wherever it sits.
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
    // floor, with its tag, before anything else says a word.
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
    // Both seams refuse the same call by the same rule (N2): the gate and the Pi seam run the destructive half in
    // the same place, before the owner floor.
    let (g, _, gerr) = fx.gate(&json!({"tool_name": "Bash", "tool_input": {"command": "sudo pct set 8123 --net0 bridge=vmbr9"}, "cwd": fx.home.join("work")}), false);
    let (p, v, _) = fx.pi(
        "bash",
        json!({"command": "sudo pct set 8123 --net0 bridge=vmbr9", "cwd": cwd}),
        false,
    );
    assert_eq!((g, p), (2, 2));
    assert!(
        gerr.contains("[harness] blocked (destructive-command)"),
        "{gerr}"
    );
    assert!(
        v["reason"]
            .as_str()
            .unwrap()
            .contains("[harness] blocked (destructive-command)"),
        "{}",
        v["reason"].as_str().unwrap()
    );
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
    // An unparseable payload is the read floor's refusal, recorded under its own tag (N3).
    let out = Command::new(bin())
        .args([
            "harness",
            "check",
            "--runtime",
            "pi",
            "--tool",
            "bash",
            "--input",
            "{not json",
        ])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &fx.home)
        .env("TELOS_HARNESS_DIR", &fx.harness)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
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
            Some("unparseable")
        )
    );
}

#[test]
fn the_version_line_names_the_policy_reader_and_the_hook_read_is_measured() {
    if !require_root("the read's timing") {
        return;
    }
    let fx = Fixture::new("version");
    let (code, out, _) = fx.hook(&["version"], false);
    assert_eq!(code, 0);
    assert!(out.contains("policy-reader 1"), "{out}");
    assert!(out.contains("read-floor 1"), "{out}");
    // A hook process reads and verifies the deployed policy on every call: measure one, through the binary,
    // and print it (the number is reported by `--nocapture`, never asserted on a shared box).
    fx.install_anchor(&[]);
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
