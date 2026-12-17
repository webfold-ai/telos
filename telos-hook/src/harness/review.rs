//! Submit a verified checkout through the native task graph without loading it in every host.
use super::Ctx;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    error::Error,
    fs,
    io::ErrorKind,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    task_id: String,
    repository: String,
    branch: String,
    pull: u64,
    tenant: String,
    agent: String,
    heartbeat_interval_ms: u64,
    max_retries: u32,
    retry_delay_ms: u64,
}

pub(super) fn error(e: impl std::fmt::Display) -> std::process::ExitCode {
    eprintln!("telos-hook review: {e}");
    std::process::ExitCode::from(1)
}

fn binding_path(ctx: &Ctx) -> PathBuf {
    ctx.key
        .log_path(ctx.store.dir())
        .with_extension("review.json")
}

impl Binding {
    fn request(&self, ctx: &Ctx) -> Result<Value> {
        Ok(
            json!({"state_dir":fs::canonicalize(ctx.store.dir())?.join("review-plans"),
            "scope":{"tenant":self.tenant,"repo":self.repository.to_ascii_lowercase()},
            "actor":{"task":ctx.key.task,"agent":self.agent}, "command":"task_graph"}),
        )
    }
    fn validate(&self, ctx: &Ctx) -> Result<()> {
        if self.task_id != ctx.key.task
            || self.repository != ctx.key.repo
            || self.pull == 0
            || self.branch.trim().is_empty()
            || self.agent.trim().is_empty()
            || self.tenant.trim().is_empty()
            || self.heartbeat_interval_ms == 0
        {
            return Err("invalid review binding or task/repository mismatch".into());
        }
        Ok(())
    }
}

pub(super) fn bind(ctx: &Ctx, input: &Path) -> Result<()> {
    let binding: Binding = serde_json::from_slice(&fs::read(input)?)?;
    binding.validate(ctx)?;
    let path = binding_path(ctx);
    let parent = path.parent().ok_or("invalid review binding path")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(&mut temp, &binding)?;
    temp.as_file().sync_all()?;
    match temp.persist_noclobber(&path) {
        Ok(_) => {
            #[cfg(unix)]
            fs::File::open(parent)?.sync_all()?;
            Ok(())
        }
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
            let previous: Binding = serde_json::from_slice(&fs::read(path)?)?;
            if binding == previous {
                Ok(())
            } else {
                Err("task already has a different review binding".into())
            }
        }
        Err(e) => Err(e.error.into()),
    }
}

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err("could not verify the bound Git checkout".into());
    }
    Ok(String::from_utf8(output.stdout)?.trim_end().into())
}

fn head(root: &Path, binding: &Binding) -> Result<String> {
    if git(root, &["symbolic-ref", "--short", "HEAD"])? != binding.branch
        || !git(root, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty()
    {
        return Err("review qualification requires the clean bound branch".into());
    }
    git(root, &["rev-parse", "--verify", "HEAD^{commit}"])
}

pub(super) struct Qualified {
    binding: Binding,
    head: String,
}

pub(super) fn before(ctx: &Ctx, verified_root: &Path) -> Result<Option<Qualified>> {
    let data = match fs::read(binding_path(ctx)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        data => data?,
    };
    let binding: Binding = serde_json::from_slice(&data)?;
    binding.validate(ctx)?;
    if fs::canonicalize(verified_root)? != fs::canonicalize(&ctx.root)? {
        return Err("review binding and verification use different checkouts".into());
    }
    Ok(Some(Qualified {
        head: head(&ctx.root, &binding)?,
        binding,
    }))
}

// Tracker completion has its own checks; a bound review adds this prerequisite.
pub(super) fn outstanding(ctx: &Ctx) -> Result<Option<Value>> {
    let Some(qualified) = before(ctx, &ctx.root)? else {
        return Ok(None);
    };
    let b = qualified.binding;
    let id = format!(
        "review:{}#{}@{}",
        b.repository.to_ascii_lowercase(),
        b.pull,
        qualified.head
    );
    let rows = graph(&b.request(ctx)?, json!({"action":"get","id":id}))?;
    let row = rows
        .as_array()
        .and_then(|rows| rows.first())
        .ok_or("missing review")?;
    let completion = &row["task"]["work"]["completion"];
    let ready = row["state"] == "completed"
        && row["task"]["owner"]["agent"]
            .as_str()
            .is_some_and(|agent| agent != b.agent)
        && completion["result"] == "merge_ready"
        && completion["files"]
            .as_array()
            .is_some_and(|files| !files.is_empty());
    Ok((!ready)
        .then(|| json!({"state":"awaiting_review","review_id":id,"review_state":row["state"]})))
}

pub(super) enum Qualification {
    VerifiedNow,
    PreviouslyVerified,
}

impl Qualified {
    pub(super) fn handoff(self, ctx: &Ctx, qualification: Qualification) -> Result<Value> {
        if head(&ctx.root, &self.binding)? != self.head {
            return Err("qualified revision changed during verification".into());
        }
        let b = self.binding;
        let request = b.request(ctx)?;
        if matches!(qualification, Qualification::PreviouslyVerified) {
            let source = format!(
                "qualified:{}#{}@{}",
                b.repository.to_ascii_lowercase(),
                b.pull,
                self.head
            );
            // An unknown head errors. Only a completed source can be replayed by its author.
            let rows = graph(&request, json!({"action":"get","id":source}))?;
            if rows[0]["state"] != "completed" || rows[0]["task"]["owner"]["agent"] != b.agent {
                return Err("no matching qualification to resume".into());
            }
        }
        let submission = graph(
            &request,
            json!({"action":"submit_review","repository":b.repository,"pull":b.pull,"head":self.head,
                    "recovery":{"heartbeat_interval_ms":b.heartbeat_interval_ms,"max_retries":b.max_retries,
                                "retry_delay_ms":b.retry_delay_ms}}),
        )?;
        let mut rows = submission
            .as_array()
            .filter(|rows| rows.len() == 2)
            .ok_or("invalid qualification receipt")?
            .clone();
        let id = rows[1]["task"]["spec"]["id"]
            .as_str()
            .ok_or("missing qualified review id")?
            .to_owned();
        if rows[1]["state"] == "ready" {
            // A wake is only a hint. Ask the journal whether anyone actually took the work.
            let bin = std::env::var_os("TELOS_REVIEW_WAKE_BIN").ok_or_else(|| {
                format!("review {id} is ready without a reviewer; configure TELOS_REVIEW_WAKE_BIN")
            })?;
            let mut wake = Command::new(bin)
                .arg(
                    request["state_dir"]
                        .as_str()
                        .ok_or("missing review store")?,
                )
                .arg(&b.tenant)
                .arg(b.repository.to_ascii_lowercase())
                .arg(&id)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()?;
            let deadline = Instant::now() + Duration::from_secs(15);
            let sent = loop {
                if let Some(status) = wake.try_wait()? {
                    break status.success();
                }
                if Instant::now() >= deadline {
                    let _ = wake.kill();
                    wake.wait()?;
                    break false;
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            // A message transport can return before the reviewer has received it.
            let mut delay = Duration::from_millis(100);
            loop {
                rows[1] = graph(&request, json!({"action":"get","id":id}))?
                    .as_array()
                    .and_then(|records| records.first())
                    .cloned()
                    .ok_or("review missing after wake")?;
                let remaining = deadline.saturating_duration_since(Instant::now());
                if !sent || rows[1]["state"] != "ready" || remaining.is_zero() {
                    break;
                }
                std::thread::sleep(delay.min(remaining));
                delay = (delay * 2).min(Duration::from_secs(2));
            }
        }
        if !matches!(
            rows[1]["state"].as_str(),
            Some("claimed" | "running" | "completed")
        ) || !rows[1]["task"]["owner"]["agent"]
            .as_str()
            .is_some_and(|agent| agent != b.agent)
        {
            return Err(format!(
                "review {id} is {} with no active independent handoff",
                rows[1]["state"]
            )
            .into());
        }
        Ok(Value::Array(rows))
    }
}

fn graph(template: &Value, op: Value) -> Result<Value> {
    let mut request = template.clone();
    request["op"] = op;
    let bin = std::env::var_os("TELOS_WORKSPACE_BIN").unwrap_or_else(|| "telos-workspace".into());
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .ok_or("missing task graph input")?
        .write_all(&serde_json::to_vec(&request)?);
    let out = child.wait_with_output()?;
    written?;
    let reply: Value = serde_json::from_slice(&out.stdout)?;
    if !out.status.success() || reply["ok"] != true {
        return Err(format!("Telos did not acknowledge the review: {}", reply["error"]).into());
    }
    Ok(reply["result"].clone())
}
