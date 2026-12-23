//! The Orca launch route for the fleet supervisor (`docs/SWARM.md` §8).
//!
//! The OpenCode route ([`crate::opencode`]) deploys a worker as an OpenCode
//! session. This route deploys it as a supervised Orca worker instead, which is
//! how agents on this host actually run: one orchestration task per fleet task,
//! then `orchestration worker-start` launches an agent (Pi by default) in the
//! task's first owned path and injects the dispatch, so the worker carries the
//! task, heartbeats, and must answer with `worker_done`.
//!
//! Two CLI calls, both `--json`:
//!
//! - `orchestration task-create --spec <dispatch> --task-title <task> [--run <id>]`
//!   creates the task; `result.task.id` (`task_…`) is the orchestration task.
//! - `orchestration worker-start --task <task_…> --agent <agent>
//!   --worktree path:<dir> --display-name <task>` launches the worker;
//!   `result.dispatchId` (`ctx_…`) is the task↔worker correlation this route
//!   returns, recorded in the ledger like an OpenCode session id.
//!
//! Configuration: `$INTENT_ORCA_BIN` (default `orca-ide`; never bare `orca`,
//! which is the GNOME screen reader on Linux), `$INTENT_ORCA_AGENT` (default
//! `pi`), `$INTENT_ORCA_RUN` (the orchestration run to file tasks under,
//! optional). The fleet task id is the Operately task id by convention, so the
//! dispatch text names it and the worker can read its definition of done.
//!
//! Trust boundary: a tested transport. A missing binary, a non-zero exit, a
//! timeout or a reply without the expected id is a named refusal, never a
//! fabricated dispatch id and never a hang past [`DEFAULT_TIMEOUT`].

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::fleet::{LaunchError, LaunchRequest};
use crate::opencode::dispatch_text;

/// `$INTENT_ORCA_BIN` default.
pub const DEFAULT_BIN: &str = "orca-ide";
/// `$INTENT_ORCA_AGENT` default.
pub const DEFAULT_AGENT: &str = "pi";
/// The bound on one CLI call.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// The supervised Orca worker route.
pub struct OrcaRoute {
    bin: String,
    agent: String,
    run: Option<String>,
    timeout: Duration,
    /// Where the launch record is written: the keyed harness store by default.
    /// A test or an embedding runtime points it at its own state root.
    harness_dir: PathBuf,
}

impl OrcaRoute {
    /// A route over an explicit binary, agent and run, for a test or an embedder.
    pub fn new(
        bin: impl Into<String>,
        agent: impl Into<String>,
        run: Option<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            bin: bin.into(),
            agent: agent.into(),
            run,
            timeout,
            harness_dir: telos_harness::KeyedLogStore::default_dir(),
        }
    }

    /// Point the launch record at a store directory. The record is what a tool
    /// inside the launched lane reads to know its fleet task id without an
    /// environment variable.
    pub fn set_harness_dir(&mut self, dir: PathBuf) {
        self.harness_dir = dir;
    }

    /// The route from the environment. Refused when the binary cannot be run,
    /// so a missing Orca is one start-up line rather than a failure per task.
    pub fn from_env() -> Result<Self, String> {
        let bin = std::env::var("INTENT_ORCA_BIN").unwrap_or_else(|_| DEFAULT_BIN.to_string());
        let agent =
            std::env::var("INTENT_ORCA_AGENT").unwrap_or_else(|_| DEFAULT_AGENT.to_string());
        let run = std::env::var("INTENT_ORCA_RUN")
            .ok()
            .filter(|run| !run.is_empty());
        let route = Self::new(bin, agent, run, DEFAULT_TIMEOUT);
        route.probe()?;
        Ok(route)
    }

    /// A one-line description naming the binary, agent and run.
    pub fn describe(&self) -> String {
        format!(
            "{} (agent `{}`, run {})",
            self.bin,
            self.agent,
            self.run.as_deref().unwrap_or("default")
        )
    }

    /// `<bin> status --json` answers: the runtime is reachable.
    pub fn probe(&self) -> Result<(), String> {
        self.call(&["status", "--json"]).map(|_| ())
    }

    /// Deploy one fleet task as a supervised Orca worker. The `Ok` is the
    /// dispatch id (`ctx_…`); an unreachable runtime is
    /// [`LaunchError::Unavailable`], a refused create or start is
    /// [`LaunchError::Dispatch`].
    pub fn launch(&mut self, request: &LaunchRequest) -> Result<Option<String>, LaunchError> {
        let dir = request
            .paths
            .first()
            .ok_or_else(|| {
                LaunchError::Dispatch(format!(
                    "task `{}` owns no path, so there is no worktree to launch in",
                    request.task
                ))
            })?
            .clone();
        let spec = worker_brief(request);
        let mut create: Vec<String> = vec![
            "orchestration".into(),
            "task-create".into(),
            "--spec".into(),
            spec,
            "--task-title".into(),
            request.task.clone(),
            "--display-name".into(),
            request.task.clone(),
            "--json".into(),
        ];
        if let Some(run) = &self.run {
            create.push("--run".into());
            create.push(run.clone());
        }
        let created = self
            .call(&create.iter().map(String::as_str).collect::<Vec<_>>())
            .map_err(LaunchError::Unavailable)?;
        let task_id = string_at(&created, &[&["result", "task", "id"], &["result", "id"]])
            .ok_or_else(|| {
                LaunchError::Dispatch(format!(
                    "task-create returned no task id: {}",
                    preview(&created.to_string())
                ))
            })?;
        let worktree = format!("path:{}", dir.display());
        let started = self
            .call(&[
                "orchestration",
                "worker-start",
                "--task",
                &task_id,
                "--agent",
                &self.agent,
                "--worktree",
                &worktree,
                "--display-name",
                &request.task,
                "--json",
            ])
            .map_err(LaunchError::Dispatch)?;
        let dispatch = string_at(
            &started,
            &[&["result", "dispatchId"], &["result", "dispatch", "id"]],
        )
        .ok_or_else(|| {
            LaunchError::Dispatch(format!(
                "worker-start returned no dispatch id: {}",
                preview(&started.to_string())
            ))
        })?;
        // The launch record: the lane's own identity, keyed by the work
        // directory it runs in, so the vent tool does not depend on an
        // environment variable no spawn exports. A record that cannot be
        // written does not un-launch the worker, but it is said, not hidden.
        if let Err(error) = telos_harness::launch::record(
            &self.harness_dir,
            &dir,
            &request.task,
            Some(&dispatch),
            None,
        ) {
            eprintln!(
                "orca launch: no launch record for task `{}`: {error}",
                request.task
            );
        }
        Ok(Some(dispatch))
    }

    /// Run one CLI call bounded by the route's timeout and parse its JSON. A
    /// reply with `"ok": false` is a refusal carrying the CLI's own message.
    fn call(&self, args: &[&str]) -> Result<serde_json::Value, String> {
        let mut child = Command::new(&self.bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{} could not be started: {error}", self.bin))?;
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "{} {} timed out after {:?}",
                        self.bin,
                        args.first().copied().unwrap_or(""),
                        self.timeout
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => return Err(format!("{} wait failed: {error}", self.bin)),
            }
        };
        let mut stdout = String::new();
        if let Some(mut out) = child.stdout.take() {
            let _ = out.read_to_string(&mut stdout);
        }
        let mut stderr = String::new();
        if let Some(mut err) = child.stderr.take() {
            let _ = err.read_to_string(&mut stderr);
        }
        let value: serde_json::Value = serde_json::from_str(stdout.trim()).map_err(|error| {
            format!(
                "{} exited {status} with unparseable output ({error}): {} {}",
                self.bin,
                preview(&stdout),
                preview(&stderr)
            )
        })?;
        if value.get("ok") == Some(&serde_json::Value::Bool(false)) {
            let message = value
                .pointer("/error/message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("refused");
            return Err(format!("{} refused: {message}", self.bin));
        }
        if !status.success() {
            return Err(format!("{} exited {status}: {}", self.bin, preview(&stderr)));
        }
        Ok(value)
    }
}

/// The brief a launched worker receives: the fleet dispatch plus the rules the
/// worker is held to. The fleet task id is the Operately task id.
///
/// The completion contract is the task's own definition of done, not a fixed
/// checklist. A worker on a docs task cannot honestly produce "test counts
/// compared with a named baseline", so a fixed checklist only produces filler
/// ("clippy: N/A — stated rather than invented"), which reads like evidence and
/// is not. Nor may a worker that has finished be told to pull another task:
/// "finished, nothing changed" is a result, and re-running a check whose input
/// has not changed is not verification.
pub fn worker_brief(request: &LaunchRequest) -> String {
    format!(
        "{}\nOperately task: {} (space and definition of done are in its description; read it first \
         with the Operately MCP and bind it).\nWork only inside the owned paths. Done means \
         worker_done carrying the PR or commit, the task id, and the evidence this work needs: \
         the task's own definition of done decides which — a test count for code, a rendered \
         artefact and its measured properties for a document, a number for a measurement. Do not \
         carry a checklist into a task that does not ask for it, and do not invent a number to \
         fill a slot. If nothing changed since your last report, say `state: unchanged since \
         <sha>` and carry the evidence already recorded: that is a result, not idleness, and \
         re-running a check whose input has not changed is not verification. Blocked: record it \
         on the task and stop.",
        dispatch_text(request),
        request.task
    )
}

fn string_at(value: &serde_json::Value, paths: &[&[&str]]) -> Option<String> {
    paths.iter().find_map(|path| {
        let mut node = value;
        for key in *path {
            node = node.get(*key)?;
        }
        node.as_str().filter(|s| !s.is_empty()).map(str::to_string)
    })
}

fn preview(text: &str) -> String {
    let trimmed = text.trim();
    let cut: String = trimmed.chars().take(240).collect();
    if cut.len() < trimmed.len() {
        format!("{cut}…")
    } else {
        cut
    }
}

/// Whether `bin` names an executable we could run (absolute path that exists,
/// or a bare name looked up on `PATH`).
pub fn bin_available(bin: &str) -> bool {
    if bin.contains('/') {
        return Path::new(bin).exists();
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(bin).exists()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// A fake `orca-ide` that answers each subcommand with a canned JSON reply
    /// and records its argv, so the route is tested without a running Orca.
    fn fake_orca(dir: &Path, task_create: &str, worker_start: &str) -> PathBuf {
        let bin = dir.join("orca-ide");
        let log = dir.join("argv.log");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\ncase \"$1 $2\" in\n  'status --json') echo '{{\"ok\":true}}';;\n  'orchestration task-create') echo '{task_create}';;\n  'orchestration worker-start') echo '{worker_start}';;\n  *) echo '{{\"ok\":false,\"error\":{{\"message\":\"unknown\"}}}}'; exit 1;;\nesac\n",
            log = log.display()
        );
        fs::write(&bin, script).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("intent-orca-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn request(paths: Vec<PathBuf>) -> LaunchRequest {
        LaunchRequest {
            task: "zdr-provisioning-webfold-B6lhbWoHxvApKo04MKZOlX".into(),
            generation: 3,
            paths,
            base_revision: "4bdde58".into(),
        }
    }

    /// The brief a worker receives is the operating rules every worker is held
    /// to. The negative control: the old text demanded a fixed Rust checklist
    /// ("test counts compared with a named baseline") from every task, which a
    /// docs task cannot produce honestly, and told a finished worker to pull
    /// another task instead of stopping. Reverting or loosening the rule makes
    /// this fail.
    #[test]
    fn worker_brief_points_at_the_tasks_own_definition_of_done() {
        let brief = worker_brief(&request(vec![PathBuf::from("/tmp/worktree")]));
        assert!(brief.contains("the task's own definition of done decides which"));
        assert!(brief.contains("state: unchanged since"));
        // the fixed Rust checklist is gone
        assert!(!brief.contains("test counts compared with a named baseline"));
        assert!(!brief.contains("a negative control"));
        // and a finished worker is told to stop, not to pull another task
        assert!(!brief.contains("pull the next ready task"));
        // the task id is still in the brief
        assert!(brief.contains("zdr-provisioning-webfold-B6lhbWoHxvApKo04MKZOlX"));
    }

    #[test]
    fn launch_creates_the_task_then_starts_the_worker_and_returns_the_dispatch() {
        let dir = scratch("ok");
        let bin = fake_orca(
            &dir,
            r#"{"ok":true,"result":{"task":{"id":"task_abc"}}}"#,
            r#"{"ok":true,"result":{"dispatchId":"ctx_123"}}"#,
        );
        let mut route = OrcaRoute::new(
            bin.display().to_string(),
            "pi",
            Some("run_x".into()),
            Duration::from_secs(10),
        );
        let got = route.launch(&request(vec![dir.join("wt")])).unwrap();
        assert_eq!(got.as_deref(), Some("ctx_123"));
        let argv = fs::read_to_string(dir.join("argv.log")).unwrap();
        assert!(argv.contains("orchestration task-create"));
        assert!(argv.contains("--run run_x"));
        assert!(argv.contains("orchestration worker-start --task task_abc --agent pi"));
        assert!(argv.contains(&format!("--worktree path:{}", dir.join("wt").display())));
        assert!(argv.contains("Operately task: zdr-provisioning-webfold-B6lhbWoHxvApKo04MKZOlX"));
    }

    /// The gating seam through the REAL worker spawn: `OrcaRoute::launch` writes
    /// the launch record, the vent tool in the launched lane reads it (no
    /// environment variable, nothing injected), and the coordinator's status
    /// pass prints the vent by the fleet task id.
    #[test]
    fn a_vent_from_a_launched_lane_reaches_the_status_pass_without_an_env_var() {
        use telos_agent::host::SessionHost;
        use telos_agent::types::{ApprovalMode, Host as _, ToolCall, Toolset};

        let dir = scratch("vent-e2e");
        let wt = dir.join("wt");
        fs::create_dir_all(&wt).unwrap();
        let harness = dir.join("harness");
        let bin = fake_orca(
            &dir,
            r#"{"ok":true,"result":{"task":{"id":"task_abc"}}}"#,
            r#"{"ok":true,"result":{"dispatchId":"ctx_123"}}"#,
        );
        let mut route = OrcaRoute::new(
            bin.display().to_string(),
            "pi",
            None,
            Duration::from_secs(10),
        );
        route.set_harness_dir(harness.clone());
        let request = request(vec![wt.clone()]);
        let task = request.task.clone();
        assert_eq!(route.launch(&request).unwrap().as_deref(), Some("ctx_123"));

        // The record the spawn wrote is the lane's identity.
        let record = telos_harness::launch::read(&harness, &wt).expect("the launch record");
        assert_eq!(record.task_id, task);
        assert_eq!(record.dispatch_id.as_deref(), Some("ctx_123"));

        // A session in that lane, with nothing injected: `set_vent_task(None)`
        // clears even an environment value, so the record is the only source.
        let mut host = SessionHost::open(
            &wt.join("events.jsonl"),
            &wt,
            "mock/recorded",
            telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
            Toolset::Coding,
            "ses_lane",
            None,
        )
        .unwrap();
        host.set_vent_dir(harness.clone());
        host.set_vent_task(None);
        let result = host.execute(&ToolCall {
            call_id: "c".into(),
            name: "vent".into(),
            args: serde_json::json!({"frustrated_by": "a flaky test"}),
        });
        assert!(result.ok, "{:?}", result.error);

        // The status pass looks up the fleet task id.
        let state = crate::fleet::FleetState {
            path: PathBuf::from("/work/fleet.toml"),
            config: crate::fleet::FleetConfig::default(),
            tasks: vec![crate::fleet::FleetTask::new(
                task.clone(),
                vec![wt.clone()],
                "base-rev",
            )],
        };
        let verdict = crate::fleet::fold(&state);
        let vents =
            crate::fleet::read_vents(&verdict, &telos_harness::KeyedLogStore::new(&harness));
        assert_eq!(
            vents.get(&task).len(),
            1,
            "the pass MUST print the lane's vent: {vents:?}"
        );
        assert!(vents.lines()[0].starts_with(&format!("fleet: vent: task `{task}`")));
    }

    #[test]
    fn a_refused_worker_start_is_a_dispatch_error_never_a_fabricated_id() {
        let dir = scratch("refused");
        let bin = fake_orca(
            &dir,
            r#"{"ok":true,"result":{"task":{"id":"task_abc"}}}"#,
            r#"{"ok":false,"error":{"code":"terminal_worktree_mismatch","message":"no such worktree"}}"#,
        );
        let mut route = OrcaRoute::new(bin.display().to_string(), "pi", None, Duration::from_secs(10));
        match route.launch(&request(vec![dir.join("wt")])) {
            Err(LaunchError::Dispatch(why)) => assert!(why.contains("no such worktree"), "{why}"),
            other => panic!("expected a dispatch error, got {other:?}"),
        }
    }

    #[test]
    fn a_task_create_without_an_id_is_refused() {
        let dir = scratch("noid");
        let bin = fake_orca(&dir, r#"{"ok":true,"result":{}}"#, r#"{"ok":true,"result":{"dispatchId":"ctx_1"}}"#);
        let mut route = OrcaRoute::new(bin.display().to_string(), "pi", None, Duration::from_secs(10));
        assert!(matches!(
            route.launch(&request(vec![dir.join("wt")])),
            Err(LaunchError::Dispatch(_))
        ));
    }

    #[test]
    fn a_task_with_no_owned_path_is_refused_before_any_call() {
        let dir = scratch("nopath");
        let bin = fake_orca(&dir, "{}", "{}");
        let mut route = OrcaRoute::new(bin.display().to_string(), "pi", None, Duration::from_secs(10));
        assert!(matches!(route.launch(&request(vec![])), Err(LaunchError::Dispatch(_))));
        assert!(!dir.join("argv.log").exists());
    }

    #[test]
    fn a_missing_binary_is_unavailable() {
        let mut route = OrcaRoute::new("/nonexistent/orca-ide", "pi", None, Duration::from_secs(5));
        assert!(matches!(
            route.launch(&request(vec![PathBuf::from("/x")])),
            Err(LaunchError::Unavailable(_))
        ));
        assert!(!bin_available("/nonexistent/orca-ide"));
    }
}
