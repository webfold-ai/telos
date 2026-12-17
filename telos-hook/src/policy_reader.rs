//! The policy reader: the hook's thin read of the deployed policy artefact (Operately T4).
//!
//! The hook embeds no policy data of its own any more. At the start of every hook process this module reads the
//! DEPLOYED artefact - the reviewed, signed `policy/harness-policy.toml` caretaker applied (`caretakerctl policy
//! sign`, `policy apply`) and a deployment wrote to this host - verifies it through the crate that signed it
//! (`caretaker-harness-policy`: the record's signature under the trusted keys, the digest chain of the stream,
//! the applied copy against the digest the record names, the tamper by byte), and installs the tables the floors
//! read ([`telos_harness::policy_tables`]). The contract with the deployment (T6's meshd, T7's unit; until they
//! land, the test-harness deployer [`deploy`]) is `docs/harness-policy/deployed-policy.md`:
//!
//! ```text
//! <deployment dir>/current              the pointer: which applied artefact is in force (JSON, [`Current`])
//! <deployment dir>/evidence.jsonl       the signed policy records, the whole stream
//! <deployment dir>/applied/<sha256>.toml   the bytes in force (content-addressed)
//! <deployment dir>/signed/<sha256>.toml    the signed bytes: the second witness, so a tamper is named by byte
//! <deployment dir>/receipts/<polrec_>.json the receipts (advisory: the receipt id the pointer names)
//! <deployment dir>/keys/<key id>.pem    the trusted signing keys, or $TELOS_POLICY_KEYS_DIR
//! ```
//!
//! Three outcomes, and only these:
//!
//! * [`Loaded::Deployed`]: verified; the tables are installed; every refusal names the digest and the receipt.
//! * [`Loaded::Bootstrap`]: no deployment directory exists anywhere (`TELOS_POLICY_DIR` unset, and neither the
//!   user nor the system path exists). The compiled-in tables stay in force and every refusal says so, naming
//!   the paths looked in. This is the bootstrap case only.
//! * [`Loaded::Closed`]: a deployment exists and cannot be verified - no pointer, an unreadable or empty key
//!   directory, an unsigned record, an unknown key, a broken chain, a missing copy, a copy that is not the
//!   signed bytes (the byte is named). Nothing is installed; the hook refuses every call the floors judge.
//!
//! An explicit `TELOS_POLICY_DIR` that names nothing is CLOSED, not bootstrap: a deployment that was pointed at
//! and is not there is a missing policy.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use caretaker_domain::digest::Digest;
use caretaker_domain::harness_policy::{
    HarnessPolicy, PoolState, ReceiptOutcome, Reset, Vocabulary, POLICY_EVIDENCE_FILE,
};
use caretaker_evidence::verify::Verifier;
use caretaker_harness_policy::record::well_formed_digest;
use caretaker_harness_policy::{self as engine, EngineError, PolicyPaths, TrustedKeys};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use telos_harness::owner_floor::{
    self, Enforcement, Placement, PolicySource, Pool, RemoteBuildMode,
};
use telos_harness::policy_tables::{
    self, Deployed, DestructiveClass, PolicyOrigin, PolicyTables, RuleText,
};

/// The deployment directory, when the deployment names one. Set, it is the only path looked in.
pub const DEPLOY_DIR_ENV: &str = "TELOS_POLICY_DIR";
/// The trusted keys directory, when it is not `<deployment dir>/keys`.
pub const KEYS_DIR_ENV: &str = "TELOS_POLICY_KEYS_DIR";
/// The directory name under the config dir (`<config>/telos/`) and under the system dir (`/etc/telos/`).
pub const DEPLOY_DIR_NAME: &str = "deployed-policy";
/// The system directory a deployment writes to for every user of the host.
pub const SYSTEM_DEPLOY_PARENT: &str = "/etc/telos";
/// The pointer file.
pub const CURRENT_FILE: &str = "current";
/// The keys directory inside a deployment.
pub const KEYS_DIR_NAME: &str = "keys";
/// What a pointer says it is.
pub const CURRENT_SCHEMA: &str = "caretaker/harness-policy-deployment";
/// The one pointer version this build reads.
pub const CURRENT_VERSION: u32 = 1;

/// The pointer the deployment writes: which applied artefact is in force, and the proof it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Current {
    pub schema: String,
    pub schema_version: u32,
    /// `sha256:<64 hex>` of the artefact's exact bytes.
    pub policy_digest: String,
    /// `sha256:<64 hex>` of the signed `applied` record line the stream holds.
    pub record_digest: String,
    /// The receipt of the apply (`polrec_…`).
    pub receipt_id: String,
    /// When it was applied (RFC 3339), as the record says.
    pub applied_at: String,
    /// The key that signed the record.
    pub signed_by: String,
}

/// A deployment that cannot be verified: the directory, a stable reason code, and the sentence (for a tamper,
/// the first differing byte, from the core's check).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closed {
    pub path: PathBuf,
    pub reason: String,
    pub detail: String,
}

impl Closed {
    fn new(path: &Path, reason: &str, detail: impl Into<String>) -> Self {
        Self {
            path: path.to_path_buf(),
            reason: reason.to_owned(),
            detail: detail.into(),
        }
    }

    /// The sentence a refusal under this outcome carries.
    pub fn message(&self) -> String {
        format!(
            "[policy] closed: the deployed policy at {} cannot be verified ({}): {}. Every call the floors judge is refused until a verified policy is deployed; the compiled-in tables are not a fallback for a deployment that exists. Rank 0: no harness changes that.",
            self.path.display(),
            self.reason,
            self.detail
        )
    }
}

/// What the reader found at hook start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loaded {
    /// Verified and installed.
    Deployed(Arc<Deployed>),
    /// No deployment anywhere: the compiled-in tables, named as the bootstrap case.
    Bootstrap { looked: Vec<String> },
    /// A deployment that cannot be verified: nothing installed.
    Closed(Closed),
}

impl Loaded {
    pub fn closed(&self) -> Option<&Closed> {
        match self {
            Loaded::Closed(c) => Some(c),
            _ => None,
        }
    }

    /// The line a caller prints for a refusal, whatever the outcome.
    pub fn in_force(&self) -> String {
        match self {
            Loaded::Deployed(d) => PolicyOrigin::Deployed((*d.clone()).clone()).in_force(),
            Loaded::Bootstrap { looked } => PolicyOrigin::Bootstrap {
                looked: looked.clone(),
            }
            .in_force(),
            Loaded::Closed(c) => format!(
                "[policy in force: none; the deployment at {} is closed ({}): {}]",
                c.path.display(),
                c.reason,
                c.detail
            ),
        }
    }
}

/// The paths a deployment is looked in, in order: `TELOS_POLICY_DIR` alone when set; else
/// `<config dir>/telos/deployed-policy` (the config dir is `$XDG_CONFIG_HOME` when set and not empty, else
/// `$HOME/.config`), then `/etc/telos/deployed-policy`. `env` reads a variable (empty counts as unset).
pub fn deployment_paths(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let nonempty = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Some(dir) = env(DEPLOY_DIR_ENV).and_then(|v| nonempty(Some(v))) {
        return vec![PathBuf::from(dir)];
    }
    let mut out = Vec::new();
    let config = match nonempty(env("XDG_CONFIG_HOME")) {
        Some(x) => Some(PathBuf::from(x)),
        None => nonempty(env("HOME")).map(|h| Path::new(&h).join(".config")),
    };
    if let Some(c) = config {
        out.push(c.join("telos").join(DEPLOY_DIR_NAME));
    }
    out.push(Path::new(SYSTEM_DEPLOY_PARENT).join(DEPLOY_DIR_NAME));
    out
}

/// Read the policy in force and install it: what every hook process does at start. Reads the environment.
pub fn load() -> Loaded {
    let explicit = std::env::var_os(DEPLOY_DIR_ENV).is_some();
    load_from(
        &deployment_paths(&|k| std::env::var(k).ok()),
        explicit,
        std::env::var_os(KEYS_DIR_ENV).map(PathBuf::from),
    )
}

/// [`load`] with the paths, whether the deployment named one explicitly, and the keys directory given, so the
/// resolution is testable without the environment.
pub fn load_from(paths: &[PathBuf], explicit: bool, keys_dir: Option<PathBuf>) -> Loaded {
    let loaded = read_first(paths, explicit, keys_dir.as_deref());
    *LAST_LOAD.lock().unwrap_or_else(|p| p.into_inner()) = Some(loaded.clone());
    loaded
}

static LAST_LOAD: std::sync::Mutex<Option<Loaded>> = std::sync::Mutex::new(None);

/// The policy in force as a refusal record names it: what the last [`load`] in this process found. A closed
/// deployment is named as closed (its reason and detail), never as the bootstrap tables that were left installed.
pub fn record_in_force() -> Value {
    let last = LAST_LOAD.lock().unwrap_or_else(|p| p.into_inner());
    match last.as_ref() {
        Some(Loaded::Deployed(d)) => PolicyOrigin::Deployed((**d).clone()).record(),
        Some(Loaded::Bootstrap { looked }) => PolicyOrigin::Bootstrap {
            looked: looked.clone(),
        }
        .record(),
        Some(Loaded::Closed(c)) => json!({
            "source": "closed",
            "digest": Value::Null,
            "receipt_id": Value::Null,
            "path": c.path,
            "reason": c.reason,
            "detail": c.detail,
        }),
        None => policy_tables::tables().origin.record(),
    }
}

/// One line for a refusal: the policy in force from the last [`load`] in this process, else the installed tables.
pub fn in_force() -> String {
    let last = LAST_LOAD.lock().unwrap_or_else(|p| p.into_inner());
    match last.as_ref() {
        Some(l) => l.in_force(),
        None => policy_tables::tables().origin.in_force(),
    }
}

fn read_first(paths: &[PathBuf], explicit: bool, keys_dir: Option<&Path>) -> Loaded {
    let looked: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    for path in paths {
        if path.is_dir() {
            return match read_dir(path, keys_dir) {
                Ok(d) => Loaded::Deployed(Arc::new(d)),
                Err(c) => Loaded::Closed(c),
            };
        }
        if path.exists() {
            return Loaded::Closed(Closed::new(
                path,
                "deployment-unreadable",
                "it is not a directory",
            ));
        }
    }
    if explicit {
        return Loaded::Closed(Closed::new(
            &paths[0],
            "deployment-missing",
            format!(
                "{DEPLOY_DIR_ENV} names {}, which does not exist",
                paths[0].display()
            ),
        ));
    }
    policy_tables::install(PolicyTables::bootstrap(looked.clone()));
    Loaded::Bootstrap { looked }
}

/// The paths the engine reads a stream from, rooted at the deployment directory itself: its `evidence.jsonl`,
/// `applied/`, `signed/` and `receipts/` are the repository's `.caretaker/policy/` layout, copied whole.
fn paths_for(dir: &Path) -> PolicyPaths {
    match (dir.parent(), dir.file_name()) {
        (Some(parent), Some(name)) => PolicyPaths::new(parent).with_evidence_dir(name),
        _ => PolicyPaths::new(dir).with_evidence_dir("."),
    }
}

/// Read one deployment directory: the pointer, the keys, the engine's own verification, and the pointer against
/// what was verified. Installs the tables on success.
fn read_dir(dir: &Path, keys_dir: Option<&Path>) -> Result<Deployed, Closed> {
    let pointer = dir.join(CURRENT_FILE);
    let text = match std::fs::read_to_string(&pointer) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(Closed::new(
                dir,
                "deployment-missing-pointer",
                format!(
                    "{} is missing: the deployment did not say which artefact is in force",
                    pointer.display()
                ),
            ))
        }
        Err(e) => {
            return Err(Closed::new(
                dir,
                "deployment-unreadable",
                format!("{} cannot be read: {e}", pointer.display()),
            ))
        }
    };
    let current: Current = serde_json::from_str(&text).map_err(|e| {
        Closed::new(
            dir,
            "pointer-invalid",
            format!("{} does not parse as a pointer: {e}", pointer.display()),
        )
    })?;
    if current.schema != CURRENT_SCHEMA {
        return Err(Closed::new(
            dir,
            "pointer-invalid",
            format!("`schema` is {:?}, not {CURRENT_SCHEMA:?}", current.schema),
        ));
    }
    if current.schema_version != CURRENT_VERSION {
        return Err(Closed::new(
            dir,
            "pointer-invalid",
            format!(
                "`schema_version` is {}, and this build reads version {CURRENT_VERSION} only",
                current.schema_version
            ),
        ));
    }
    let Some(digest) = well_formed_digest(&current.policy_digest) else {
        return Err(Closed::new(
            dir,
            "pointer-invalid",
            format!(
                "`policy_digest` is not `sha256:<64 hex>`: {:?}",
                current.policy_digest
            ),
        ));
    };
    let Some(record_digest) = well_formed_digest(&current.record_digest) else {
        return Err(Closed::new(
            dir,
            "pointer-invalid",
            format!(
                "`record_digest` is not `sha256:<64 hex>`: {:?}",
                current.record_digest
            ),
        ));
    };

    let keys = keys_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| dir.join(KEYS_DIR_NAME));
    let pubkeys = Verifier::load_pubkeys_from_dir(&keys).map_err(|e| {
        Closed::new(dir, "no-trusted-keys", format!("the trusted keys at {} cannot be read: {e}; a policy is verified against a directory of PEM public keys", keys.display()))
    })?;
    if pubkeys.is_empty() {
        return Err(Closed::new(
            dir,
            "no-trusted-keys",
            format!(
                "the trusted keys directory {} holds no *.pem; nothing can verify a signature",
                keys.display()
            ),
        ));
    }
    let trusted: TrustedKeys = Verifier::new(pubkeys);

    let paths = paths_for(dir);
    let loaded = match engine::load(&paths, &digest, &trusted) {
        Ok(l) => l,
        Err(EngineError::Refused { reason, detail }) => {
            return Err(Closed::new(dir, &reason, detail))
        }
        Err(e) => return Err(Closed::new(dir, "deployment-unreadable", e.to_string())),
    };
    if loaded.record_digest != record_digest {
        return Err(Closed::new(
            dir,
            "pointer-mismatch",
            format!("the pointer names the record {record_digest}, but the applied record for {digest} is {}", loaded.record_digest),
        ));
    }
    let receipt_id = current.receipt_id.clone();
    if let Some(found) = &loaded.receipt_id {
        if found.to_string() != receipt_id {
            return Err(Closed::new(
                dir,
                "pointer-mismatch",
                format!("the pointer names the receipt {receipt_id}, but the receipt filed for the record is {found}"),
            ));
        }
    }
    let deployed = Deployed {
        digest: current.policy_digest.clone(),
        receipt_id,
        record_digest: current.record_digest.clone(),
        signed_by: loaded.signed_by.clone(),
        applied_at: loaded.applied_at.clone(),
        path: dir.display().to_string(),
        vocabulary: vocabulary_name(&loaded.document).to_owned(),
    };
    let tables = tables_from(&loaded.document, &deployed)?;
    policy_tables::install(tables);
    Ok(deployed)
}

fn vocabulary_name(doc: &HarnessPolicy) -> &'static str {
    match doc.vocabulary {
        Vocabulary::Documentation => "documentation",
        Vocabulary::Private => "private",
    }
}

/// The tables the floors read, from the verified document. Every string is leaked: the tables live for the
/// process, and a hook process reads one policy.
pub fn tables_from(doc: &HarnessPolicy, deployed: &Deployed) -> Result<PolicyTables, Closed> {
    let leak = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
    let leak_list = |v: &[String]| -> &'static [&'static str] {
        Box::leak(
            v.iter()
                .map(|s| leak(s))
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        )
    };
    let digest: &'static str = leak(&deployed.digest);
    let closed = |reason: &str, detail: String| Closed {
        path: PathBuf::from(&deployed.path),
        reason: reason.to_owned(),
        detail,
    };

    fn entry(
        state: &str,
        until: &Option<String>,
        reset: &Option<Reset>,
        lanes: &Option<u32>,
        reason: &Option<String>,
        name: &str,
    ) -> Pool {
        Pool {
            name: name.to_ascii_lowercase(),
            state: state.to_owned(),
            until: until.clone(),
            reset: reset.as_ref().map(|r| match r {
                Reset::Daily => "daily".to_owned(),
            }),
            lanes: lanes.map(|l| l.to_string()),
            reason: reason.clone(),
        }
    }
    let state = |s: &PoolState| match s {
        PoolState::Allowed => "allowed",
        PoolState::Exhausted => "exhausted",
        PoolState::Banned => "banned",
    };
    let mut pools = Vec::new();
    for p in &doc.model_pools.pools {
        pools.push(entry(
            state(&p.state),
            &p.until,
            &p.reset,
            &p.lanes,
            &p.reason,
            &p.provider,
        ));
    }
    let mut models = Vec::new();
    for m in &doc.model_pools.models {
        models.push(entry(
            state(&m.state),
            &m.until,
            &m.reset,
            &m.lanes,
            &m.reason,
            &m.id,
        ));
    }

    let rules = doc
        .rules
        .iter()
        .map(|r| RuleText {
            id: leak(&r.id),
            enforcement: match r.enforcement {
                caretaker_domain::harness_policy::Enforcement::Mechanical => {
                    Enforcement::Mechanical
                }
                caretaker_domain::harness_policy::Enforcement::Advisory => Enforcement::Advisory,
            },
            text: leak(&r.text),
        })
        .collect();

    // The placement map in the JSON shape the one parser reads, so there is one parser, not a second copy.
    let placement_json = json!({
        "policy": "placement",
        "forbidden": doc.placement.forbidden.iter().map(|f| json!({"label": f.label, "net": f.net})).collect::<Vec<_>>(),
        "forbidden_bridges": doc.placement.forbidden_bridges,
        "forbidden_vlan": doc.placement.forbidden_vlan,
        "segments": doc.placement.segments.iter().map(|s| json!({"name": s.name, "vlan": s.vlan, "net": s.net})).collect::<Vec<_>>(),
        "known_non_webfold_vmids": doc.placement.guests.known_non_webfold_vmids,
        "guest_prefixes": doc.placement.guests.prefixes,
        "guest_names": doc.placement.guests.names,
    })
    .to_string();
    let placement = Placement::parse(
        leak(&placement_json),
        PolicySource::Deployed {
            digest,
            documentation: doc.vocabulary == Vocabulary::Documentation,
        },
    )
    .map_err(|why| {
        closed(
            "schema-invalid",
            format!("the artefact's [placement] does not parse as a placement map: {why}"),
        )
    })?;

    let remote_build = owner_floor::remote_build_deployed(
        match doc.workstation.remote_build.mode {
            caretaker_domain::harness_policy::RemoteBuildMode::Strict => RemoteBuildMode::Strict,
            caretaker_domain::harness_policy::RemoteBuildMode::Advisory => {
                RemoteBuildMode::Advisory
            }
        },
        doc.workstation
            .remote_build
            .owner
            .as_deref()
            .unwrap_or(&deployed.signed_by),
        &doc.workstation
            .remote_build
            .remote_builders
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        &deployed.digest,
    );

    let mut destructive = Vec::new();
    for c in &doc.destructive_commands.classes {
        destructive.push(DestructiveClass {
            id: leak(&c.id),
            markers: c.markers.as_deref().map(leak_list).unwrap_or(&[]),
            programs: c.programs.as_deref().map(leak_list).unwrap_or(&[]),
            program_prefix: c.program_prefix.as_deref().map(leak),
            any_argument_prefix: c
                .any_argument_prefix
                .as_deref()
                .map(leak_list)
                .unwrap_or(&[]),
            any_argument: c.any_argument.as_deref().map(leak_list).unwrap_or(&[]),
            all_arguments: c.all_arguments.as_deref().map(leak_list).unwrap_or(&[]),
            recursive_short_cluster_letters: c
                .recursive_short_cluster_letters
                .as_deref()
                .map(leak_list)
                .unwrap_or(&[]),
            recursive_long_flags: c
                .recursive_long_flags
                .as_deref()
                .map(leak_list)
                .unwrap_or(&[]),
            root_targets: c.root_targets.as_deref().map(leak_list).unwrap_or(&[]),
            redirects: c.redirects.as_deref().map(leak_list).unwrap_or(&[]),
            target_prefixes: c.target_prefixes.as_deref().map(leak_list).unwrap_or(&[]),
        });
    }

    Ok(PolicyTables {
        origin: PolicyOrigin::Deployed(deployed.clone()),
        pools,
        models,
        absolute_bans: doc.model_pools.absolute_bans.clone(),
        loop_phrases: doc
            .bounded_loops
            .phrases
            .iter()
            .map(|p| p.to_ascii_lowercase())
            .collect(),
        rules,
        placement: Some(placement),
        remote_build: Some(remote_build),
        destructive,
    })
}

/// One deploy's outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeployOutcome {
    /// The directory written and the pointer installed.
    Deployed(Current),
    /// Nothing to point at: the repository's stream holds no applied record.
    NothingApplied { repo: String },
    /// The copy was written but does not verify: the directory is left WITHOUT a pointer, so the hook reads it
    /// as closed (a deployment that exists and cannot be verified), never as bootstrap.
    Unverifiable { reason: String, detail: String },
}

/// Copy a repository's policy evidence into a deployment directory and write the pointer: the test-harness
/// form of the deployment, until T6's meshd and T7's unit write the same directory. `repo` is the repository
/// whose `.caretaker/policy/` `caretakerctl policy sign` and `policy apply` wrote; `to` the deployment
/// directory; `keys_dir`, when given, the directory of PEM public keys to copy into `<to>/keys`. The latest
/// applied receipt becomes [`Current`]. What was written is verified with the keys the hook will read, and an
/// unverifiable copy is left without its pointer ([`DeployOutcome::Unverifiable`]), so the hook refuses it.
pub fn deploy(repo: &Path, to: &Path, keys_dir: Option<&Path>) -> Result<DeployOutcome, String> {
    let paths = PolicyPaths::new(repo);
    let stream = paths.evidence_file();
    if !stream.is_file() {
        return Ok(DeployOutcome::NothingApplied {
            repo: repo.display().to_string(),
        });
    }
    let receipts =
        engine::store::receipts(&paths).map_err(|e| format!("reading the receipts: {e}"))?;
    let latest = receipts
        .iter()
        .filter(|r| r.outcome == ReceiptOutcome::Applied && r.reason == "ok")
        .max_by_key(|r| r.recorded_at)
        .cloned();
    let Some(latest) = latest else {
        return Ok(DeployOutcome::NothingApplied {
            repo: repo.display().to_string(),
        });
    };
    let (Some(digest), Some(record_digest), Some(key), Some(record)) = (
        latest.policy_digest.clone(),
        latest.record_digest.clone(),
        latest.signing_key_id.clone(),
        latest.record.clone(),
    ) else {
        return Ok(DeployOutcome::Unverifiable {
            reason: "receipt-incomplete".to_owned(),
            detail: format!(
                "the applied receipt {} carries no digest, record or key",
                latest.receipt_id
            ),
        });
    };
    // When the record says it was applied: the signed line's own `ts`, which is what the reader reports.
    let applied_at = serde_json::from_str::<Value>(&record)
        .ok()
        .and_then(|v| v["ts"].as_str().map(str::to_owned))
        .and_then(|ts| chrono::DateTime::parse_from_rfc3339(&ts).ok())
        .map(|t| t.with_timezone(&chrono::Utc).to_rfc3339())
        .unwrap_or_else(|| latest.recorded_at.to_rfc3339());

    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for (from, name) in [
        (paths.applied_dir(), "applied"),
        (paths.signed_dir(), "signed"),
        (paths.receipts_dir(), "receipts"),
    ] {
        if from.is_dir() {
            copy_dir(&from, &to.join(name))?;
        }
    }
    std::fs::copy(&stream, to.join(POLICY_EVIDENCE_FILE))
        .map_err(|e| format!("copying the stream: {e}"))?;
    if let Some(k) = keys_dir {
        copy_dir(k, &to.join(KEYS_DIR_NAME))?;
    }

    let current = Current {
        schema: CURRENT_SCHEMA.to_owned(),
        schema_version: CURRENT_VERSION,
        policy_digest: digest.to_string(),
        record_digest: record_digest.to_string(),
        receipt_id: latest.receipt_id.to_string(),
        applied_at,
        signed_by: key,
    };
    // Verify what was written with the keys the hook will read, before leaving the pointer in place.
    let pointer = to.join(CURRENT_FILE);
    write_pointer(&pointer, &current)?;
    if let Err(c) = read_dir(to, None) {
        let _ = std::fs::remove_file(&pointer);
        return Ok(DeployOutcome::Unverifiable {
            reason: c.reason,
            detail: c.detail,
        });
    }
    Ok(DeployOutcome::Deployed(current))
}

fn write_pointer(path: &Path, current: &Current) -> Result<(), String> {
    let text = serde_json::to_string_pretty(current).map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", from.display()))?;
        let path = entry.path();
        if path.is_file() {
            std::fs::copy(&path, to.join(entry.file_name()))
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// `telos-hook policy status` as JSON: what the hook reads right now, with the tables summarised.
pub fn status_json(loaded: &Loaded) -> Value {
    let tables = policy_tables::tables();
    let mut v = json!({
        "outcome": match loaded {
            Loaded::Deployed(_) => "deployed",
            Loaded::Bootstrap { .. } => "bootstrap",
            Loaded::Closed(_) => "closed",
        },
        "policy": match loaded {
            Loaded::Deployed(d) => PolicyOrigin::Deployed((**d).clone()).record(),
            Loaded::Bootstrap { looked } => PolicyOrigin::Bootstrap { looked: looked.clone() }.record(),
            Loaded::Closed(c) => json!({"source": "closed", "path": c.path, "reason": c.reason, "detail": c.detail}),
        },
    });
    if loaded.closed().is_some() {
        return v;
    }
    v["tables"] = json!({
        "pools": tables.pools.iter().map(|p| json!({"provider": p.name, "state": p.state, "until": p.until})).collect::<Vec<_>>(),
        "models": tables.models.iter().map(|m| json!({"id": m.name, "state": m.state, "until": m.until})).collect::<Vec<_>>(),
        "absolute_bans": tables.absolute_bans,
        "loop_phrases": tables.loop_phrases.len(),
        "rules": tables.rules.iter().map(|r| r.id).collect::<Vec<_>>(),
        "destructive_classes": tables.destructive.iter().map(|c| c.id).collect::<Vec<_>>(),
        "placement": tables.placement.as_ref().map(|p| p.0.source).map(|s| match s {
            PolicySource::Deployed { digest, documentation } => json!({"source": "deployed", "digest": digest, "documentation": documentation}),
            _ => json!({"source": "other"}),
        }),
        "remote_build": tables.remote_build.as_ref().map(|r| json!({"mode": if r.is_strict() { "strict" } else { "advisory" }, "builders": r.builders().len()})),
    });
    v
}

/// One line for a human: what the hook reads right now.
pub fn status_line(loaded: &Loaded) -> String {
    match loaded {
        Loaded::Deployed(d) => format!(
            "policy: deployed {} (receipt {}, applied {}, signed by {}, vocabulary {}) read from {}",
            d.digest, d.receipt_id, d.applied_at, d.signed_by, d.vocabulary, d.path
        ),
        Loaded::Bootstrap { looked } => {
            format!("policy: bootstrap (the compiled-in tables); no deployment at {}", looked.join(" or "))
        }
        Loaded::Closed(c) => format!("policy: CLOSED at {}: {}: {}", c.path.display(), c.reason, c.detail),
    }
}

/// The artefact's content digest, for a deployer or a test: SHA-256 of the exact bytes.
pub fn artefact_digest(bytes: &[u8]) -> Digest {
    caretaker_domain::harness_policy::artefact_digest(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn the_deployment_paths_are_the_variable_alone_or_the_user_path_then_the_system_path() {
        let got = deployment_paths(&env(&[("TELOS_POLICY_DIR", "/d")]));
        assert_eq!(got, vec![PathBuf::from("/d")]);
        let got = deployment_paths(&env(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/h")]));
        assert_eq!(
            got,
            vec![
                PathBuf::from("/xdg/telos/deployed-policy"),
                PathBuf::from("/etc/telos/deployed-policy")
            ]
        );
        let got = deployment_paths(&env(&[("HOME", "/h")]));
        assert_eq!(
            got,
            vec![
                PathBuf::from("/h/.config/telos/deployed-policy"),
                PathBuf::from("/etc/telos/deployed-policy")
            ]
        );
        let got = deployment_paths(&env(&[]));
        assert_eq!(got, vec![PathBuf::from("/etc/telos/deployed-policy")]);
        // An empty variable is unset.
        let got = deployment_paths(&env(&[("TELOS_POLICY_DIR", "  "), ("HOME", "/h")]));
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn an_explicit_missing_directory_is_closed_and_no_directory_at_all_is_bootstrap() {
        let t = std::env::temp_dir().join(format!("t4-reader-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        let missing = t.join("missing");
        let loaded = load_from(std::slice::from_ref(&missing), true, None);
        let c = loaded.closed().unwrap();
        assert_eq!(c.reason, "deployment-missing");
        assert!(c.detail.contains(DEPLOY_DIR_ENV), "{}", c.detail);
        // The same missing paths with no explicit deployment: the bootstrap case.
        let loaded = load_from(&[t.join("a"), t.join("b")], false, None);
        assert!(
            matches!(&loaded, Loaded::Bootstrap { looked } if looked.len() == 2),
            "{loaded:?}"
        );
        assert!(loaded.in_force().contains("compiled-in bootstrap tables"));
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_directory_with_no_pointer_is_closed_with_the_pointer_named() {
        let t = std::env::temp_dir().join(format!("t4-reader-nopointer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        let loaded = load_from(std::slice::from_ref(&t), false, None);
        let c = loaded.closed().unwrap();
        assert_eq!(c.reason, "deployment-missing-pointer");
        assert!(c.detail.contains("current"), "{}", c.detail);
        assert!(c
            .message()
            .starts_with("[policy] closed: the deployed policy at"));
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_bad_pointer_is_refused_by_what_is_wrong_with_it() {
        let t = std::env::temp_dir().join(format!("t4-reader-badptr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        std::fs::write(t.join("current"), "not json").unwrap();
        assert_eq!(
            load_from(std::slice::from_ref(&t), false, None)
                .closed()
                .unwrap()
                .reason,
            "pointer-invalid"
        );
        std::fs::write(
            t.join("current"),
            serde_json::to_string(&json!({
                "schema": "caretaker/harness-policy-deployment", "schema_version": 2,
                "policy_digest": "sha256:x", "record_digest": "sha256:y", "receipt_id": "polrec_1",
                "applied_at": "t", "signed_by": "k"
            }))
            .unwrap(),
        )
        .unwrap();
        let loaded = load_from(std::slice::from_ref(&t), false, None);
        let c = loaded.closed().unwrap();
        assert!(c.detail.contains("schema_version"), "{}", c.detail);
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn a_pointer_with_no_keys_is_closed_as_unsigned() {
        let t = std::env::temp_dir().join(format!("t4-reader-nokeys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(&t).unwrap();
        std::fs::write(
            t.join("current"),
            serde_json::to_string(&Current {
                schema: CURRENT_SCHEMA.to_owned(),
                schema_version: CURRENT_VERSION,
                policy_digest: format!("sha256:{}", "ab".repeat(32)),
                record_digest: format!("sha256:{}", "cd".repeat(32)),
                receipt_id: "polrec_01J".to_owned(),
                applied_at: "2026-12-17T00:00:00Z".to_owned(),
                signed_by: "ed25519:1".to_owned(),
            })
            .unwrap(),
        )
        .unwrap();
        let loaded = load_from(std::slice::from_ref(&t), false, None);
        let c = loaded.closed().unwrap();
        assert_eq!(c.reason, "no-trusted-keys");
        assert!(c.detail.contains("keys"), "{}", c.detail);
        std::fs::create_dir_all(t.join("keys")).unwrap();
        assert_eq!(
            load_from(std::slice::from_ref(&t), false, None)
                .closed()
                .unwrap()
                .reason,
            "no-trusted-keys"
        );
        let _ = std::fs::remove_dir_all(&t);
    }

    #[test]
    fn the_engine_paths_root_at_the_deployment_directory() {
        let p = paths_for(Path::new("/d/deploy"));
        assert_eq!(p.evidence_file(), PathBuf::from("/d/deploy/evidence.jsonl"));
        assert_eq!(p.applied_dir(), PathBuf::from("/d/deploy/applied"));
        let p = paths_for(Path::new("/"));
        assert!(p.evidence_file().ends_with("evidence.jsonl"));
        let p = paths_for(Path::new("rel"));
        assert_eq!(p.evidence_file(), PathBuf::from("rel/evidence.jsonl"));
    }
}
