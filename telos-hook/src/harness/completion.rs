//! Transport stays in conduit's existing tracker adapter; the keyed harness owns identity.
use super::Ctx;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::{Command, ExitCode},
};

fn log_path(ctx: &Ctx) -> PathBuf {
    ctx.key
        .log_path(ctx.store.dir())
        .with_extension("completion.log")
}

pub(super) fn lifecycle(ctx: &Ctx) -> Result<Value, ExitCode> {
    if !log_path(ctx).exists() {
        return Ok(json!({"state":"not_bound"}));
    }
    invoke(ctx, "reconcile", None)
}

pub(super) fn invoke(ctx: &Ctx, verb: &str, binding: Option<&str>) -> Result<Value, ExitCode> {
    let fail = |message: &str| {
        eprintln!("telos-hook completion: {message}; completion remains outstanding");
        ExitCode::from(1)
    };
    if !matches!(verb, "bind" | "amend" | "reconcile" | "backfill") {
        return Err(fail("expected bind or reconcile"));
    }
    if matches!(verb, "reconcile" | "backfill") {
        if let Some(pending) = super::review::outstanding(ctx).map_err(super::review::error)? {
            return Ok(pending);
        }
    }
    let bin =
        std::env::var_os("TELOS_COMPLETION_BIN").unwrap_or_else(|| "conduit-completion".into());
    let mut cmd = Command::new(bin);
    cmd.arg(verb)
        .arg("--log")
        .arg(log_path(ctx))
        .arg("--task-id")
        .arg(&ctx.key.task)
        .arg("--repo")
        .arg(&ctx.key.repo)
        .current_dir(&ctx.root);
    if matches!(verb, "bind" | "amend") {
        let path = binding.ok_or_else(|| fail("bind needs --binding <owner-approved JSON>"))?;
        // Refuse mismatched identity before even spawning the transport process.
        let bytes = std::fs::read(path).map_err(|_| fail("cannot read binding"))?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| fail("invalid binding JSON"))?;
        if v["task_id"].as_str() != Some(&ctx.key.task) || v["repo"].as_str() != Some(&ctx.key.repo)
        {
            return Err(fail("binding task/repo does not match harness key"));
        }
        cmd.arg("--binding").arg(path);
    }
    let output = cmd
        .output()
        .map_err(|_| fail("tracker adapter not installed/reachable"))?;
    if !output.status.success() {
        return Err(fail(
            "tracker reconciliation failed (retry via completion reconcile)",
        ));
    }
    serde_json::from_slice(&output.stdout).map_err(|_| fail("invalid tracker readback"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_harness::{HarnessKey, KeyedLogStore};
    #[test]
    fn log_is_task_and_repo_keyed_and_never_the_harness_log() {
        let t = tempfile::tempdir().unwrap();
        let make = |task: &str, repo: &str| Ctx {
            key: HarnessKey::new(repo, task),
            root: t.path().into(),
            session: None,
            store: KeyedLogStore::new(t.path()),
        };
        let a = make("task-a", "owner/repo");
        assert_ne!(log_path(&a), a.key.log_path(a.store.dir()));
        assert_ne!(log_path(&a), log_path(&make("task-b", "owner/repo")));
        assert_ne!(log_path(&a), log_path(&make("task-a", "other/repo")));
        assert_eq!(lifecycle(&a).unwrap()["state"], "not_bound");
    }
    #[test]
    fn mismatched_binding_is_refused_before_transport() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("binding.json");
        std::fs::write(&p, r#"{"task_id":"other","repo":"owner/repo"}"#).unwrap();
        let ctx = Ctx {
            key: HarnessKey::new("owner/repo", "task-a"),
            root: t.path().into(),
            session: None,
            store: KeyedLogStore::new(t.path()),
        };
        assert!(invoke(&ctx, "bind", Some(p.to_str().unwrap())).is_err());
    }
}
