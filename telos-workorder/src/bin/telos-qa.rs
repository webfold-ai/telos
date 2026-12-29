//! Local operator QA entry point. Inputs are private, operator-controlled authority exports,
//! not untrusted HTTP request data. No issue publication, upload, or production changes.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    process::Command,
};
use telos_workorder::{
    qa::{
        self, Authority, Build, Case, IssueDraft, Pointer, QaError, RegressionRun, Resolution,
        ReviewedCapture, Source,
    },
    EvidenceLedger,
};
use uuid::Uuid;

type CliResult<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    captures: Vec<ReviewedCapture>,
    builds: Vec<Build>,
    runs: Vec<RegressionRun>,
}
struct LocalAuthority(
    Snapshot,
    std::cell::RefCell<std::collections::BTreeMap<(Uuid, String), Build>>,
);
fn unique<T: Clone>(iter: impl Iterator<Item = T>) -> qa::Result<T> {
    let mut iter = iter;
    let item = iter.next().ok_or(QaError::Unresolved)?;
    if iter.next().is_some() {
        return Err(QaError::Mismatch);
    }
    Ok(item)
}
impl Authority for LocalAuthority {
    fn capture(&self, tenant: Uuid, pointer: &Pointer) -> qa::Result<ReviewedCapture> {
        unique(
            self.0
                .captures
                .iter()
                .filter(|c| c.tenant == tenant && &c.pointer == pointer)
                .cloned(),
        )
    }
    fn build(&self, tenant: Uuid, id: &str) -> qa::Result<Build> {
        let key = (tenant, id.to_owned());
        if let Some(b) = self.1.borrow().get(&key) {
            return Ok(b.clone());
        }
        let b = unique(
            self.0
                .builds
                .iter()
                .filter(|b| b.tenant == tenant && b.deployment_id == id)
                .cloned(),
        )?;
        // Service-owned deployment receipt binds the route/build. gh independently
        // observes PR identity; it does not by itself prove what the page served.
        verify_github(&b)?;
        self.1.borrow_mut().insert(key, b.clone());
        Ok(b)
    }
    fn run(&self, tenant: Uuid, id: &str) -> qa::Result<RegressionRun> {
        unique(
            self.0
                .runs
                .iter()
                .filter(|r| r.tenant == tenant && r.id == id)
                .cloned(),
        )
    }
}
fn err(s: &str) -> Box<dyn std::error::Error> {
    io::Error::other(s).into()
}
fn private_file(path: &str, cap: u64) -> CliResult<fs::File> {
    let p = Path::new(path);
    let m = fs::symlink_metadata(p)?;
    if !m.is_file() || m.file_type().is_symlink() || m.len() > cap {
        return Err(err("expected bounded private regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if m.permissions().mode() & 0o077 != 0 {
            return Err(err("authority and QA inputs must be private (chmod 600)"));
        }
    }
    Ok(fs::File::open(p)?)
}
fn read_json<T: serde::de::DeserializeOwned>(path: &str) -> CliResult<T> {
    let mut data = Vec::new();
    private_file(path, 2 * 1024 * 1024)?
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut data)?;
    if data.len() > 2 * 1024 * 1024 {
        return Err(err("JSON too large"));
    }
    Ok(serde_json::from_slice(&data).map_err(|_| err("invalid private JSON"))?)
}
fn verify_github(b: &Build) -> qa::Result<()> {
    // Validate again before constructing a path; authority file input is bounded,
    // never shell interpreted. Prevent path/query injection and ambiguous repo names.
    let parts: Vec<_> = b.repo.split('/').collect();
    if parts.len() != 2
        || parts.iter().any(|p| {
            p.is_empty()
                || p.len() > 100
                || *p == "."
                || *p == ".."
                || !p
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || b"-_.".contains(&x))
        })
        || b.pr == 0
        || b.commit.len() != 40
        || !b
            .commit
            .bytes()
            .all(|x| x.is_ascii_digit() || (b'a'..=b'f').contains(&x))
    {
        return Err(QaError::Invalid("GitHub identity"));
    }
    let path = format!("repos/{}/pulls/{}", b.repo, b.pr);
    let out = github_get(
        &path,
        "{number,repo:.base.repo.full_name,head:.head.sha,merged,merge:.merge_commit_sha}",
    )?;
    let v: serde_json::Value = serde_json::from_slice(&out).map_err(|_| QaError::Unresolved)?;
    if v["number"].as_u64() != Some(b.pr) || v["repo"].as_str() != Some(b.repo.as_str()) {
        return Err(QaError::Mismatch);
    }
    if v["head"].as_str() == Some(b.commit.as_str())
        || (v["merged"].as_bool() == Some(true) && v["merge"].as_str() == Some(b.commit.as_str()))
    {
        return Ok(());
    }
    // A PR may receive another commit during the fix. Accept a reviewed historical
    // commit only if GitHub still lists it among this exact PR's commits.
    // A force-pushed-away or unlisted historical commit remains unresolved.
    for page in 1..=3 {
        let path = format!(
            "repos/{}/pulls/{}/commits?per_page=100&page={page}",
            b.repo, b.pr
        );
        let out = github_get(&path, "[.[].sha]")?;
        let shas: Vec<String> = serde_json::from_slice(&out).map_err(|_| QaError::Unresolved)?;
        if shas.len() > 100 {
            return Err(QaError::Unresolved);
        }
        if shas.iter().any(|s| s == &b.commit) {
            return Ok(());
        }
        if shas.len() < 100 {
            break;
        }
    }
    Err(QaError::Mismatch)
}
fn github_get(path: &str, jq: &str) -> qa::Result<Vec<u8>> {
    let out = Command::new("timeout")
        .args(["30s", "gh", "api", "--method", "GET", path, "--jq", jq])
        .env_remove("OPERATELY_API_KEY")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .output()
        .map_err(|_| QaError::Unresolved)?;
    if !out.status.success() || out.stdout.len() > 16384 {
        return Err(QaError::Unresolved);
    }
    Ok(out.stdout)
}

fn verify_local_capture(
    c: &ReviewedCapture,
    receipt_path: &str,
    media_path: Option<&str>,
) -> CliResult<()> {
    let r: serde_json::Value = read_json(receipt_path)?;
    match c.pointer.source {
        Source::Cubicle => {
            let expected_media = match c.media {
                qa::Media::Png => "image/png",
                qa::Media::Webm => "video/webm",
                _ => return Err(err("invalid Cubicle media")),
            };
            if r["schema"] != "cubicle.qa.capture.v1"
                || r["source"] != "cubicle"
                || r["surface"] != "native_region"
                || r["capture_id"] != c.pointer.id
                || r["sha256"] != c.digest
                || r["bytes"].as_u64() != Some(c.bytes)
                || r["media_type"] != expected_media
                || r["observed_at"] != c.observed_at
                || r["user_initiated"].as_bool() != Some(true)
                || r["upload"].as_bool() != Some(false)
            {
                return Err(err("Cubicle receipt does not match reviewed authority"));
            }
            let path =
                media_path.ok_or_else(|| err("Cubicle capture requires exact local media path"))?;
            let mut f = private_file(path, 128 * 1024 * 1024)?;
            let mut h = Sha256::new();
            let mut size = 0u64;
            let mut buf = [0u8; 65536];
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                if size > 128 * 1024 * 1024 {
                    return Err(err("media too large"));
                }
                h.update(&buf[..n]);
            }
            if size != c.bytes || format!("{:x}", h.finalize()) != c.digest {
                return Err(err("local capture integrity mismatch"));
            }
        }
        Source::BugDrop => {
            if media_path.is_some()
                || r["id"] != c.pointer.id
                || r["sha"] != c.digest
                || r["size"].as_u64() != Some(c.bytes)
                || r["state"] != "private-evidence"
            {
                return Err(err("BugDrop receipt does not match reviewed authority"));
            }
        }
        Source::Webfold => {
            // The private authority records the outcome of actual webfold-qa visual
            // verify. The local manifest is only matched against that receipt;
            // this CLI neither re-hashes external evidence nor trusts manifest paths.
            if media_path.is_some()
                || r["version"].as_u64() != Some(1)
                || r["root_blake3"] != c.digest
                || !r["entries"].is_array()
            {
                return Err(err("Webfold manifest does not match reviewed authority"));
            }
        }
    }
    Ok(())
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    case: Case,
    ledger: EvidenceLedger,
    issue_draft: IssueDraft,
    resolution: Option<Resolution>,
}
fn source(s: &str) -> CliResult<Source> {
    match s {
        "cubicle" => Ok(Source::Cubicle),
        "bugdrop" => Ok(Source::BugDrop),
        "webfold" => Ok(Source::Webfold),
        _ => Err(err("unknown capture source")),
    }
}
fn main() -> CliResult<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 || (args[0] != "compile" && args[0] != "resolve") {
        return Err(err("usage: telos-qa compile AUTHORITY_JSON TENANT SOURCE ID RECEIPT_JSON [MEDIA_PATH]\n       telos-qa resolve AUTHORITY_JSON TENANT STATE_JSON RED_RUN GREEN_RUN"));
    }
    let snapshot: Snapshot = read_json(&args[1])?;
    if [
        snapshot.captures.len(),
        snapshot.builds.len(),
        snapshot.runs.len(),
    ]
    .iter()
    .any(|n| *n > 512)
    {
        return Err(err("authority record limit"));
    }
    let authority = LocalAuthority(snapshot, Default::default());
    let tenant = Uuid::parse_str(&args[2])?;
    let output = match args[0].as_str() {
        "compile" if (6..=7).contains(&args.len()) => {
            let pointer = Pointer {
                source: source(&args[3])?,
                id: args[4].clone(),
            };
            let case = qa::compile(&authority, tenant, &pointer)?;
            verify_local_capture(&case.capture, &args[5], args.get(6).map(String::as_str))?;
            let mut ledger = EvidenceLedger::new();
            qa::record_intake(&authority, tenant, &case, &mut ledger)?;
            let draft = qa::issue_draft(&authority, tenant, &case)?;
            State {
                case,
                ledger,
                issue_draft: draft,
                resolution: None,
            }
        }
        "resolve" if args.len() == 6 => {
            let mut state: State = read_json(&args[3])?;
            let resolution = qa::resolve(
                &authority,
                tenant,
                &state.case,
                &args[4],
                &args[5],
                &mut state.ledger,
            )?;
            state.issue_draft = qa::issue_draft(&authority, tenant, &state.case)?;
            state.resolution = Some(resolution);
            state
        }
        _ => return Err(err("invalid arguments")),
    };
    // Deliberate local stdout only. Use umask 077 and redirect into private state.
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}
