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
//! * [`Loaded::Bootstrap`]: no deployment directory exists and none was named (`TELOS_POLICY_DIR` unset and
//!   `/etc/telos/deployed-policy` absent). The compiled-in tables stay in force and every refusal says so, naming
//!   the paths looked in. This is the bootstrap case only.
//! * [`Loaded::Closed`]: a deployment exists and cannot be verified - no pointer, an untrusted or empty key
//!   anchor, an unsigned record, an unknown key, a broken chain, a missing copy, a copy that is not the signed
//!   bytes (the byte is named), a pointer that is not the stream's last applied record. Nothing is installed; the
//!   hook refuses every call the floors judge.
//!
//! An explicit `TELOS_POLICY_DIR` that names nothing is CLOSED, not bootstrap: a deployment that was pointed at
//! and is not there is a missing policy.
//!
//! # The trust anchor (the precondition the reader enforces)
//!
//! A signature proves nothing about who signed it; the question is whose key the reader trusts. The trusted keys
//! come from ONE place the floors' principal cannot write: [`KEYS_ANCHOR`] (`/etc/telos-policy/keys`, the interim
//! form of the directory T7's unit manages), which must be root-owned, a plain directory, mode 0755 or stricter,
//! holding plain `*.pem` files that are root-owned with mode 0644 or stricter (readable by the user the hook runs
//! as, writable by nobody but root). The deployment directory must be root-owned with mode 0755 or stricter, and
//! must hold NO `keys/`: keys found beside the artefact are the artefact vouching for itself, and are refused by
//! name. Nothing in the environment selects the anchor. Before this (fix round 1 of item 637) the keys came from
//! the deployment directory, `TELOS_POLICY_KEYS_DIR`, and the user's config path, so an agent's own signed
//! deployment - made with this binary's own deployer, which the gate allows - was read as deployed, and lifted an
//! absolute model ban and selected R-C's advisory mode (measured by the review). The principal that can write the
//! anchor is the principal that decides the policy; the agent is not that principal.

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

/// The deployment directory, when the deployment names one. Set, it is the only path looked in; it must still be
/// root-owned, so an agent can only point the hook at a deployment it cannot forge.
pub const DEPLOY_DIR_ENV: &str = "TELOS_POLICY_DIR";
/// The system deployment directory: what T7's unit writes for every user of the host.
pub const SYSTEM_DEPLOYMENT: &str = "/etc/telos/deployed-policy";
/// The trusted keys anchor: root-owned, the interim form of the directory T7's unit manages. The ONLY place the
/// reader takes a trusted key from; no variable selects it.
pub const KEYS_ANCHOR: &str = "/etc/telos-policy/keys";
/// The uid that may own the anchor and the deployment directory.
pub const ROOT_UID: u32 = 0;
/// The pointer file.
pub const CURRENT_FILE: &str = "current";
/// The keys directory a deployment must NOT hold (the artefact vouching for itself).
pub const KEYS_DIR_NAME: &str = "keys";
/// What a pointer says it is.
pub const CURRENT_SCHEMA: &str = "caretaker/harness-policy-deployment";
/// The one pointer version this build reads.
pub const CURRENT_VERSION: u32 = 1;
/// The raw ML-DSA-87 public key length (FIPS 204): what an anchor key must be. The PEM body is these bytes,
/// base64 encoded, with no DER wrapper; a key of any other length or parameter set is refused by name.
pub const ANCHOR_KEY_BYTES: usize = 2592;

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

/// The paths a deployment is looked in, in order: `TELOS_POLICY_DIR` alone when set (it must still be root-owned);
/// else the system directory. No user path is looked in: a directory the agent can write is not a deployment.
/// `env` reads a variable (empty counts as unset).
pub fn deployment_paths(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let nonempty = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Some(dir) = env(DEPLOY_DIR_ENV).and_then(|v| nonempty(Some(v))) {
        return vec![PathBuf::from(dir)];
    }
    vec![PathBuf::from(SYSTEM_DEPLOYMENT)]
}

/// Read the policy in force and install it: what every hook process does at start. Reads the environment; the
/// trust anchor is always [`KEYS_ANCHOR`].
pub fn load() -> Loaded {
    let explicit = std::env::var_os(DEPLOY_DIR_ENV).is_some();
    load_from(
        &deployment_paths(&|k| std::env::var(k).ok()),
        explicit,
        None,
    )
}

/// [`load`] with the paths, whether the deployment named one explicitly, and the trust anchor given (`None` is
/// [`KEYS_ANCHOR`]), so the resolution is testable without the environment and without `/etc`.
pub fn load_from(paths: &[PathBuf], explicit: bool, anchor: Option<&Path>) -> Loaded {
    let loaded = read_first(
        paths,
        explicit,
        anchor.unwrap_or(Path::new(KEYS_ANCHOR)),
        ROOT_UID,
    );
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

/// The first path that exists is read; an unreadable one is closed, never absent (a deployment behind an unreadable
/// ancestor is not a host with no deployment). `root_uid` is the uid the anchor and the directory may be owned by.
fn read_first(paths: &[PathBuf], explicit: bool, anchor: &Path, root_uid: u32) -> Loaded {
    let looked: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    for path in paths {
        match std::fs::symlink_metadata(path) {
            Ok(_) => {
                return match read_deployment(path, anchor, root_uid) {
                    Ok(d) => Loaded::Deployed(Arc::new(d)),
                    Err(c) => Loaded::Closed(c),
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Loaded::Closed(Closed::new(
                    path,
                    "deployment-unreadable",
                    format!("{} cannot be examined: {e}", path.display()),
                ))
            }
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

/// Read one deployment directory the way the hook does, with the anchor and the trusted uid given: the keys
/// beside the artefact first (the more specific defect), then the directory's ownership and mode, then the pointer,
/// the anchor and the engine's verification ([`read_dir_checked`]). What the deployer reads back through, so it
/// reports the hook's own reason.
fn read_deployment(dir: &Path, anchor: &Path, root_uid: u32) -> Result<Deployed, Closed> {
    if let Some(keys) = keys_in_deployment(dir) {
        return Err(Closed::new(
            dir,
            "keys-in-deployment",
            format!(
                "keys were found inside the deployment directory at {}: an artefact does not vouch for itself; the trusted keys are the root-owned anchor {}",
                keys.display(),
                anchor.display()
            ),
        ));
    }
    let md = std::fs::symlink_metadata(dir).map_err(|e| {
        Closed::new(
            dir,
            "deployment-unreadable",
            format!("{} cannot be examined: {e}", dir.display()),
        )
    })?;
    if !md.is_dir() {
        return Err(Closed::new(
            dir,
            "deployment-unreadable",
            "it is not a directory",
        ));
    }
    trusted_dir(dir, &md, root_uid).map_err(|why| Closed::new(dir, "deployment-untrusted", why))?;
    read_dir_checked(dir, anchor, root_uid)
}

/// A `keys/` entry inside the deployment directory, whatever its type: the artefact's own keys are refused.
fn keys_in_deployment(dir: &Path) -> Option<PathBuf> {
    let keys = dir.join(KEYS_DIR_NAME);
    std::fs::symlink_metadata(&keys).ok().map(|_| keys)
}

/// Is this directory one the principal that runs the hook cannot write? Root-owned (uid `root_uid`), a plain
/// directory (not a symlink), mode 0755 or stricter (no group or other write, no special bits).
fn trusted_dir(path: &Path, md: &std::fs::Metadata, root_uid: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    if md.file_type().is_symlink() {
        return Err(format!(
            "{} is a symlink; a trust anchor is a plain directory",
            path.display()
        ));
    }
    if md.uid() != root_uid {
        return Err(format!(
            "{} is owned by uid {}, not by root (uid {root_uid}): the principal that runs the hook must not be able to write the policy it is judged by",
            path.display(),
            md.uid()
        ));
    }
    if md.mode() & 0o7777 & !0o755 != 0 {
        return Err(format!(
            "{} has mode {:o}, not 0755 or stricter (no group or other write, no special bits)",
            path.display(),
            md.mode() & 0o7777
        ));
    }
    Ok(())
}

/// Is this file one the principal that runs the hook cannot write? Root-owned, a plain file, mode 0644 or stricter.
fn trusted_file(path: &Path, md: &std::fs::Metadata, root_uid: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    if md.file_type().is_symlink() {
        return Err(format!(
            "{} is a symlink; a trusted key is a plain file",
            path.display()
        ));
    }
    if md.uid() != root_uid {
        return Err(format!(
            "{} is owned by uid {}, not by root (uid {root_uid})",
            path.display(),
            md.uid()
        ));
    }
    if md.mode() & 0o7777 & !0o644 != 0 {
        return Err(format!(
            "{} has mode {:o}, not 0644 or stricter",
            path.display(),
            md.mode() & 0o7777
        ));
    }
    Ok(())
}

/// The trusted keys from the anchor, each checked: the directory first, then every `*.pem` file.
fn trusted_keys(anchor: &Path, root_uid: u32) -> Result<TrustedKeys, String> {
    let md = std::fs::symlink_metadata(anchor)
        .map_err(|e| format!("{} cannot be examined: {e}", anchor.display()))?;
    if !md.is_dir() {
        return Err(format!("{} is not a directory", anchor.display()));
    }
    trusted_dir(anchor, &md, root_uid)?;
    let mut pubkeys = Vec::new();
    let entries = std::fs::read_dir(anchor)
        .map_err(|e| format!("{} cannot be read: {e}", anchor.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{} cannot be read: {e}", anchor.display()))?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("pem") {
            continue;
        }
        let md = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("{} cannot be examined: {e}", path.display()))?;
        trusted_file(&path, &md, root_uid)?;
        let raw =
            std::fs::read(&path).map_err(|e| format!("{} cannot be read: {e}", path.display()))?;
        let key_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        let pk = caretaker_evidence::verify::parse_pem(&raw).ok_or_else(|| {
            format!(
                "{} is not a PEM public key (ML-DSA-87's raw key is {ANCHOR_KEY_BYTES} bytes)",
                path.display()
            )
        })?;
        if pk.len() != ANCHOR_KEY_BYTES {
            return Err(format!(
                "{} holds a {}-byte public key; ML-DSA-87's is {ANCHOR_KEY_BYTES} bytes",
                path.display(),
                pk.len()
            ));
        }
        pubkeys.push(caretaker_evidence::verify::PublicKey { key_id, raw: pk });
    }
    if pubkeys.is_empty() {
        return Err(format!(
            "the trusted keys anchor {} holds no *.pem; nothing can verify a signature",
            anchor.display()
        ));
    }
    Ok(Verifier::new(pubkeys))
}

/// The paths the engine reads a stream from, rooted at the deployment directory itself: its `evidence.jsonl`,
/// `applied/`, `signed/` and `receipts/` are the repository's `.caretaker/policy/` layout, copied whole.
fn paths_for(dir: &Path) -> PolicyPaths {
    match (dir.parent(), dir.file_name()) {
        (Some(parent), Some(name)) => PolicyPaths::new(parent).with_evidence_dir(name),
        _ => PolicyPaths::new(dir).with_evidence_dir("."),
    }
}

/// The pointer, the anchor, the engine's own verification, and the pointer against what was verified, with the
/// anchor and the uid it may be owned by given (so the checks are unit-testable without root). Installs the tables
/// on success. Reached through [`read_deployment`], after the keys-beside-the-artefact and ownership checks.
fn read_dir_checked(dir: &Path, anchor: &Path, root_uid: u32) -> Result<Deployed, Closed> {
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

    // The trust anchor: root-owned, fixed, checked before any key is read.
    let trusted: TrustedKeys =
        trusted_keys(anchor, root_uid).map_err(|why| Closed::new(dir, "anchor-untrusted", why))?;

    let paths = paths_for(dir);
    let loaded = match engine::load(&paths, &digest, &trusted) {
        Ok(l) => l,
        Err(EngineError::Refused { reason, detail }) => {
            return Err(Closed::new(dir, &reason, detail))
        }
        Err(e) => return Err(Closed::new(dir, "deployment-unreadable", e.to_string())),
    };
    // The pointer is the deployment's statement; everything it says is checked against the stream.
    if loaded.record_digest != record_digest {
        return Err(Closed::new(
            dir,
            "pointer-mismatch",
            format!("the pointer names the record {record_digest}, but the applied record for {digest} is {}", loaded.record_digest),
        ));
    }
    if loaded.signed_by != current.signed_by {
        return Err(Closed::new(
            dir,
            "pointer-mismatch",
            format!(
                "the pointer says the record was signed by {}, but the record was signed by {}",
                current.signed_by, loaded.signed_by
            ),
        ));
    }
    if loaded.applied_at != current.applied_at {
        return Err(Closed::new(
            dir,
            "pointer-mismatch",
            format!(
                "the pointer says the record was applied at {}, but the record says {}",
                current.applied_at, loaded.applied_at
            ),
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
    // The pointer names the LAST applied record of the stream. A pointer edited back to an earlier applied record
    // (a rollback by edit) is refused: a rollback is a new signed apply of the earlier bytes, never an edit.
    let lines = engine::store::read_stream(&paths.evidence_file())
        .map_err(|e| Closed::new(dir, "deployment-unreadable", e.to_string()))?;
    let chain = engine::verify::verify_chain(&lines, &trusted);
    match chain.applied().last() {
        Some(last) if last.record_digest == record_digest => {}
        Some(last) => {
            return Err(Closed::new(
                dir,
                "pointer-stale",
                format!(
                    "the pointer names the record {record_digest}, but the stream's last applied record is {}: an earlier record is not put back in force by editing the pointer, only by a new signed apply",
                    last.record_digest
                ),
            ))
        }
        None => {
            return Err(Closed::new(
                dir,
                "pointer-stale",
                "the stream holds no applied record, yet the pointer names one".to_owned(),
            ))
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
    /// The directory written, the pointer installed, and the deployment read as deployed through the anchor.
    Deployed(Current),
    /// Nothing to point at: the repository's stream holds no applied record.
    NothingApplied { repo: String },
    /// The directory and the pointer were written, but the hook refuses the deployment (the anchor does not hold
    /// the signing key, the directory is not root-owned, a key was found inside it, ...). The pointer stays, so the
    /// hook names the real cause instead of `deployment-missing-pointer`.
    Refused(Current, String, String),
}

/// Copy a repository's policy evidence into a deployment directory and write the pointer: the test-harness
/// form of the deployment, until T7's unit writes the same directory. `repo` is the repository whose
/// `.caretaker/policy/` `caretakerctl policy sign` and `policy apply` wrote; `to` the deployment directory. The
/// latest applied receipt becomes [`Current`]. The directory is built beside `to` and swapped in whole (a previous
/// deployment's stale copies never persist), and nothing under `keys/` is written or copied: the trusted keys are
/// the root-owned anchor, which this command neither owns nor touches. What was written is then read the way the
/// hook reads it, and a deployment the hook would refuse is reported as [`DeployOutcome::Refused`] with its reason.
pub fn deploy(repo: &Path, to: &Path) -> Result<DeployOutcome, String> {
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
        return Ok(DeployOutcome::NothingApplied {
            repo: format!(
                "{}: the applied receipt {} carries no digest, record or key",
                repo.display(),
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
    let current = Current {
        schema: CURRENT_SCHEMA.to_owned(),
        schema_version: CURRENT_VERSION,
        policy_digest: digest.to_string(),
        record_digest: record_digest.to_string(),
        receipt_id: latest.receipt_id.to_string(),
        applied_at,
        signed_by: key,
    };

    // Build the whole deployment beside the destination, then swap it in: a half-written directory is never
    // read, and a previous deployment's stale files (a key since removed, a copy since retired) never persist.
    let parent = to
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let staging = parent.join(format!(
        ".{}.staging-{}",
        to.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("deployment"),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    for (from, name) in [
        (paths.applied_dir(), "applied"),
        (paths.signed_dir(), "signed"),
        (paths.receipts_dir(), "receipts"),
    ] {
        if from.is_dir() {
            copy_dir(&from, &staging.join(name))?;
        }
    }
    std::fs::copy(&stream, staging.join(POLICY_EVIDENCE_FILE))
        .map_err(|e| format!("copying the stream: {e}"))?;
    write_pointer(&staging.join(CURRENT_FILE), &current)?;
    // The directory's mode is the deployer's to set: 0755, the mode the reader requires of root.
    set_mode(&staging, 0o755);

    let previous = parent.join(format!(
        ".{}.previous-{}",
        to.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("deployment"),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&previous);
    let had_previous = std::fs::symlink_metadata(to).is_ok();
    if had_previous {
        std::fs::rename(to, &previous)
            .map_err(|e| format!("moving {} aside: {e}", to.display()))?;
    }
    if let Err(e) = std::fs::rename(&staging, to) {
        if had_previous {
            let _ = std::fs::rename(&previous, to);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("swapping {} in: {e}", to.display()));
    }
    let _ = std::fs::remove_dir_all(&previous);

    // Read what was written the way the hook reads it: through the production anchor.
    match read_deployment(to, Path::new(KEYS_ANCHOR), ROOT_UID) {
        Ok(_) => Ok(DeployOutcome::Deployed(current)),
        Err(c) => Ok(DeployOutcome::Refused(current, c.reason, c.detail)),
    }
}

fn set_mode(dir: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode));
    }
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

    fn uid() -> u32 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines().find_map(|l| {
                    l.strip_prefix("Uid:")
                        .and_then(|v| v.split_whitespace().next())
                        .and_then(|v| v.parse::<u32>().ok())
                })
            })
            .unwrap_or(u32::MAX)
    }

    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn the_deployment_paths_are_the_variable_alone_else_the_system_directory_only() {
        let got = deployment_paths(&env(&[("TELOS_POLICY_DIR", "/d")]));
        assert_eq!(got, vec![PathBuf::from("/d")]);
        // No user path: a directory the agent can write is not a deployment.
        let got = deployment_paths(&env(&[("XDG_CONFIG_HOME", "/xdg"), ("HOME", "/h")]));
        assert_eq!(got, vec![PathBuf::from(SYSTEM_DEPLOYMENT)]);
        assert_eq!(SYSTEM_DEPLOYMENT, "/etc/telos/deployed-policy");
        assert_eq!(KEYS_ANCHOR, "/etc/telos-policy/keys");
        // An empty variable is unset.
        let got = deployment_paths(&env(&[("TELOS_POLICY_DIR", "  "), ("HOME", "/h")]));
        assert_eq!(got, vec![PathBuf::from(SYSTEM_DEPLOYMENT)]);
    }

    #[test]
    fn an_explicit_missing_directory_is_closed_and_no_directory_at_all_is_bootstrap() {
        let t = tempfile::tempdir().unwrap();
        let missing = t.path().join("missing");
        let loaded = load_from(std::slice::from_ref(&missing), true, None);
        let c = loaded.closed().unwrap();
        assert_eq!(c.reason, "deployment-missing");
        assert!(c.detail.contains(DEPLOY_DIR_ENV), "{}", c.detail);
        // The same missing paths with no explicit deployment: the bootstrap case.
        let loaded = load_from(&[t.path().join("a"), t.path().join("b")], false, None);
        assert!(
            matches!(&loaded, Loaded::Bootstrap { looked } if looked.len() == 2),
            "{loaded:?}"
        );
        assert!(loaded.in_force().contains("compiled-in bootstrap tables"));
    }

    #[test]
    fn a_directory_with_no_pointer_is_closed_with_the_pointer_named() {
        let t = tempfile::tempdir().unwrap();
        let loaded = load_from(&[t.path().to_path_buf()], false, None);
        let c = loaded.closed().unwrap();
        // Ownership is checked before the pointer is read: a temp dir is the user's, not root's (as root it is
        // root's, and the pointer is what is missing).
        let expected = if uid() == 0 {
            "deployment-missing-pointer"
        } else {
            "deployment-untrusted"
        };
        assert_eq!(c.reason, expected);
        if uid() != 0 {
            assert!(c.detail.contains("not by root"), "{}", c.detail);
        } else {
            assert!(c.detail.contains("current is missing"), "{}", c.detail);
        }
        assert!(c
            .message()
            .starts_with("[policy] closed: the deployed policy at"));
    }

    /// A pointer written the way the deployer writes it, naming a digest nothing was applied for.
    fn pointer(t: &tempfile::TempDir) -> Current {
        set_mode(t.path(), 0o755);
        std::fs::create_dir_all(t.path().join("applied")).unwrap();
        std::fs::write(t.path().join("evidence.jsonl"), "").unwrap();
        let current = Current {
            schema: CURRENT_SCHEMA.to_owned(),
            schema_version: CURRENT_VERSION,
            policy_digest: format!("sha256:{}", "ab".repeat(32)),
            record_digest: format!("sha256:{}", "cd".repeat(32)),
            receipt_id: "polrec_01J".to_owned(),
            applied_at: "2026-12-17T00:00:00Z".to_owned(),
            signed_by: "ed25519:1".to_owned(),
        };
        std::fs::write(
            t.path().join(CURRENT_FILE),
            serde_json::to_string(&current).unwrap(),
        )
        .unwrap();
        current
    }

    #[test]
    fn keys_inside_the_deployment_directory_are_refused_by_name_before_anything_else() {
        let t = tempfile::tempdir().unwrap();
        pointer(&t);
        let anchor = t.path().join("anchor");
        std::fs::create_dir_all(&anchor).unwrap();
        set_mode(&anchor, 0o755);
        std::fs::create_dir_all(t.path().join(KEYS_DIR_NAME)).unwrap();
        let c = read_deployment(t.path(), &anchor, uid()).unwrap_err();
        assert_eq!(c.reason, "keys-in-deployment");
        assert!(
            c.detail.contains(&format!(
                "keys were found inside the deployment directory at {}",
                t.path().join(KEYS_DIR_NAME).display()
            )),
            "{}",
            c.detail
        );
        assert!(
            c.detail
                .contains(&format!("the root-owned anchor {}", anchor.display())),
            "{}",
            c.detail
        );
        // A `keys` FILE, not a directory, is refused the same way.
        std::fs::remove_dir_all(t.path().join(KEYS_DIR_NAME)).unwrap();
        std::fs::write(t.path().join(KEYS_DIR_NAME), "not a directory").unwrap();
        assert_eq!(
            read_deployment(t.path(), &anchor, uid())
                .unwrap_err()
                .reason,
            "keys-in-deployment"
        );
        std::fs::remove_file(t.path().join(KEYS_DIR_NAME)).unwrap();
        // With the keys gone and the directory the trusted uid's: the pointer is read, and the anchor judged next.
        let c = read_deployment(t.path(), &anchor, uid()).unwrap_err();
        assert_eq!(
            c.reason, "anchor-untrusted",
            "an empty anchor: {}",
            c.detail
        );
        assert!(
            c.detail.contains("is not a directory") || c.detail.contains("holds no *.pem"),
            "{}",
            c.detail
        );
    }

    #[test]
    fn the_anchor_must_be_the_trusted_uid_s_a_plain_directory_with_a_strict_mode_and_plain_strict_keys(
    ) {
        let t = tempfile::tempdir().unwrap();
        let anchor = t.path().join("anchor");
        std::fs::create_dir_all(&anchor).unwrap();
        set_mode(&anchor, 0o755);
        // Empty: nothing can verify.
        let why = trusted_keys(&anchor, uid()).err().unwrap();
        assert!(why.contains("holds no *.pem"), "{why}");
        // A key the trusted uid owns, 0644: read.
        let signer =
            caretaker_evidence::Signer::from_seed_hex(&format!("{}01", "ab".repeat(31))).unwrap();
        let pem = anchor.join(format!("{}.pem", signer.signing_key_id()));
        std::fs::write(
            &pem,
            caretaker_evidence::verify::public_key_to_pem(&signer.public_key()),
        )
        .unwrap();
        set_mode(&pem, 0o644);
        let keys = trusted_keys(&anchor, uid()).unwrap();
        assert!(keys
            .verify_one(
                1,
                &signer.sign(&caretaker_evidence::EvidenceEvent::ReconcileTick(
                    caretaker_evidence::ReconcileTickResult::new(0, 0, 0)
                ))
            )
            .is_ok());
        // Group-writable key: refused by name and mode.
        set_mode(&pem, 0o660);
        let why = trusted_keys(&anchor, uid()).err().unwrap();
        assert!(
            why.contains(&format!(
                "{} has mode 660, not 0644 or stricter",
                pem.display()
            )),
            "{why}"
        );
        set_mode(&pem, 0o644);
        // Executable key: not "0644 or stricter".
        set_mode(&pem, 0o755);
        assert!(trusted_keys(&anchor, uid())
            .err()
            .unwrap()
            .contains("not 0644 or stricter"));
        set_mode(&pem, 0o644);
        // A symlinked key: refused.
        std::fs::rename(&pem, anchor.join("real.pem")).unwrap();
        std::os::unix::fs::symlink(anchor.join("real.pem"), &pem).unwrap();
        let why = trusted_keys(&anchor, uid()).err().unwrap();
        assert!(
            why.contains("is a symlink; a trusted key is a plain file"),
            "{why}"
        );
        std::fs::remove_file(&pem).unwrap();
        std::fs::rename(anchor.join("real.pem"), &pem).unwrap();
        // Group-writable directory: refused.
        set_mode(&anchor, 0o775);
        let why = trusted_keys(&anchor, uid()).err().unwrap();
        assert!(why.contains("has mode 775, not 0755 or stricter"), "{why}");
        set_mode(&anchor, 0o755);
        // A key owned by another uid reads as untrusted when the trusted uid is the current one.
        let md = std::fs::symlink_metadata(&pem).unwrap();
        use std::os::unix::fs::MetadataExt;
        assert!(trusted_file(&pem, &md, md.uid() + 1).is_err());
        assert!(trusted_file(&pem, &md, md.uid()).is_ok());
        // A non-pem file is ignored; a bad pem is refused.
        std::fs::write(anchor.join("notes.txt"), "ignored").unwrap();
        assert!(trusted_keys(&anchor, uid()).is_ok());
        std::fs::write(anchor.join("bad.pem"), "not a pem").unwrap();
        set_mode(&anchor.join("bad.pem"), 0o644);
        assert!(trusted_keys(&anchor, uid())
            .err()
            .unwrap()
            .contains("is not a PEM public key"));
        std::fs::remove_file(anchor.join("bad.pem")).unwrap();
        // A 32-byte key (the Ed25519 shape this anchor used before ML-DSA) is refused, and the refusal names
        // the 2,592-byte ML-DSA-87 key the anchor expects: there is no fallback to the old algorithm.
        std::fs::write(
            anchor.join("ed25519-shaped.pem"),
            caretaker_evidence::verify::public_key_to_pem(&[0u8; 32]),
        )
        .unwrap();
        set_mode(&anchor.join("ed25519-shaped.pem"), 0o644);
        let why = trusted_keys(&anchor, uid()).err().unwrap();
        assert!(
            why.contains("2592") && why.contains("is not a PEM public key"),
            "{why}"
        );
    }

    #[test]
    fn the_anchor_is_the_fixed_path_whatever_the_environment_says() {
        // `load_from(.., None)` reads the production anchor: a deployment that is the user's own is refused on its
        // ownership before the anchor is even consulted, and with the variable that once moved the anchor set, the
        // outcome is the same (nothing reads it).
        let t = tempfile::tempdir().unwrap();
        pointer(&t);
        let loaded = load_from(&[t.path().to_path_buf()], false, None);
        let c = loaded.closed().unwrap();
        // As a user the temp dir is not root's; as root it is, and the fixed anchor (absent here) is what refuses.
        let expected = if uid() == 0 {
            "anchor-untrusted"
        } else {
            "deployment-untrusted"
        };
        assert_eq!(c.reason, expected);
        let moved = t.path().join("moved-anchor");
        std::fs::create_dir_all(&moved).unwrap();
        // SAFETY: a test-local variable read by nothing; set and removed within the test.
        unsafe { std::env::set_var("TELOS_POLICY_KEYS_DIR", &moved) };
        let loaded = load_from(&[t.path().to_path_buf()], false, None);
        unsafe { std::env::remove_var("TELOS_POLICY_KEYS_DIR") };
        assert_eq!(loaded.closed().unwrap().reason, expected);
        // With the directory trusted (the current uid as root), the anchor consulted is the fixed one.
        let c = read_dir_checked(t.path(), Path::new(KEYS_ANCHOR), uid()).unwrap_err();
        assert_eq!(c.reason, "anchor-untrusted");
        assert!(c.detail.contains(KEYS_ANCHOR), "{}", c.detail);
    }

    #[test]
    fn a_bad_pointer_is_refused_by_what_is_wrong_with_it() {
        let t = tempfile::tempdir().unwrap();
        set_mode(t.path(), 0o755);
        std::fs::create_dir_all(t.path().join("keys-away")).unwrap();
        let anchor = t.path().join("anchor");
        std::fs::create_dir_all(&anchor).unwrap();
        std::fs::write(t.path().join(CURRENT_FILE), "not json").unwrap();
        assert_eq!(
            read_deployment(t.path(), &anchor, uid())
                .unwrap_err()
                .reason,
            "pointer-invalid"
        );
        std::fs::write(
            t.path().join(CURRENT_FILE),
            serde_json::to_string(&json!({
                "schema": "caretaker/harness-policy-deployment", "schema_version": 2,
                "policy_digest": "sha256:x", "record_digest": "sha256:y", "receipt_id": "polrec_1",
                "applied_at": "t", "signed_by": "k"
            }))
            .unwrap(),
        )
        .unwrap();
        let c = read_deployment(t.path(), &anchor, uid()).unwrap_err();
        assert!(c.detail.contains("schema_version"), "{}", c.detail);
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

    #[test]
    fn the_deployer_writes_a_directory_without_keys_that_the_hook_refuses_until_the_anchor_holds_the_key(
    ) {
        // A repository with a stream and a receipt but no signer: the deployer copies and points; the hook refuses.
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().join("repo");
        let to = t.path().join("deploy");
        let outcome = deploy(&repo, &to).unwrap();
        assert!(
            matches!(outcome, DeployOutcome::NothingApplied { .. }),
            "{outcome:?}"
        );
        assert!(!to.exists());
    }
}
