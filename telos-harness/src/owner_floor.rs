//! The owner's corrections, compiled into the machine floor (Orca item 189).
//!
//! Pure functions over a tool call and a [`Host`]: no I/O, so every rule is tested with an injected host. The hook
//! (`telos-hook gate`, `telos-hook check-for-pi`) builds the host from the environment and calls [`check`] before any
//! harness state is read, so the verdict does not depend on a task key, a repository or `TELOS_HARNESS_GATE`.
//!
//! Each rule is either MECHANICAL (a tool call is refused) or ADVISORY (delivered as text only); [`RULES`] says which,
//! and [`constraints`] puts both kinds into the harness constraint list so Claude Code, Codex, Pi and Peregrine all
//! receive them.
//!
//! * R-A reporting          mechanical lint on outbound reports (`orca orchestration ...`, `orca bot item comment`)
//! * R-B no idle            advisory
//! * R-C workstation        mechanical: local cargo/rustc/nix/docker/downloads and every JS runner (bun, npm, pnpm, yarn,
//!                          node, deno, vitest, tsc, ...; help and version forms excepted) on the workstation; over-cap local
//!                          sessions (tools only, the lead is exempt); running a memory sidecar directly
//! * R-D decide             advisory
//! * R-E CT/VM limits       mechanical: `pct|qm create|clone` without --cpuunits, --cpulimit and --memory
//! * R-F no memory stores   mechanical for writing an MCP server entry named memory*; the rest is advisory

use std::path::Path;

use serde_json::Value;

use crate::record::Constraint;

/// How a rule is enforced. Stated plainly in the delivered text so nobody mistakes advice for a gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enforcement {
    Mechanical,
    Advisory,
}

/// (id, enforcement, text). The text is what the agent reads.
pub const RULES: &[(&str, Enforcement, &str)] = &[
    ("R-A", Enforcement::Mechanical, "Reporting: every undelivered part of a plan is stated with action, owner and an absolute-clock estimate; a slip is posted with its cause, next action and an absolute time BEFORE the target passes. Outbound reports that mention a slip without all three are refused. KNOWN LIMIT: a `--body-file` written earlier in the SAME shell command does not exist yet when the hook runs, so it is not linted then (it is linted when a later command names it). Reading status from the instruments before reporting is advisory."),
    ("R-B", Enforcement::Advisory, "No idle: a worker idle on an open task is woken, or its stall is named, in the same cycle. ADVISORY: no hook can observe idleness."),
    ("R-C", Enforcement::Mechanical, "Workstation protection: no cargo, rustc, nix, docker, vendor, fetch, clone or download runs on the workstation; builds run on the cluster: ssh to CT591/CT597/the build box, box-run (runs on the box) and pct exec over ssh. cargo-slot and cargo-slot2 build ON the workstation (they only gate memory), so they are refused like cargo. Package installs (pip, uv, npm, pnpm, yarn, bun), `git clone` and `gh repo clone` are refused too. So is every JavaScript runner (bun, bunx, npm, pnpm, yarn, corepack, node, deno, tsx, ts-node, vitest, jest, tsc, eslint, next, vite, webpack, rollup, esbuild and the other test, build and lint runners in JS_RUNNERS) whatever it is asked to do: test, check, build, lint, dev, `npm run <anything>`, `node file.js`, `bun file.ts`; only --help, -h, --version or -v as the ONLY argument is allowed. A run on the cluster (`ssh host bun test`, box-run, pct exec) stays allowed. R-C is ON by default on a recognised owner workstation (a desktop session, WAYLAND_DISPLAY or XDG_SESSION_TYPE x11/wayland and not a bare Xvfb DISPLAY, not over ssh, on the owner home layout or inside the Orca desktop app) and OFF on hosts with no display session (build box, containers, VMs, headless orca serve); TELOS_WORKSTATION=1 forces it on, TELOS_WORKSTATION_HOSTS lists hostnames, there is NO opt-out (an agent could give it to itself; the escape is the cluster: ssh to the build box, box-run, pct exec) and a child agent runtime is not launched with a scrubbed environment (env -i, env -u WAYLAND_DISPLAY, TELOS_WORKSTATION=0 claude); every R-C refusal says which signal made it active. This is a command classifier, NOT a complete gate: not covered are `git fetch|pull`, commands built by `$(...)`, variables or scripts (a shell script that calls bun), `xargs`/`find -exec` launches, an `env -S` string, and any binary renamed or run through an interpreter other than sh/bash/zsh/dash/ksh/ash -c and eval. tests/r_c_table.tsv lists every spelling that is covered; a spelling that is not in the table is not known to be covered. Local agent sessions are capped (TELOS_LOCAL_SESSION_CAP, default 1: the lead); tools in an over-cap session are refused except ssh, scp, kill and the closing/inspecting orca subcommands (agent|terminal close, status, list, worktree ps, bot item|work|chats reads, orchestration check|reply and send --type status|reply), so a session can be closed but cannot launch more. MCP sidecars are thin bindings and are never run directly to probe them."),
    ("R-D", Enforcement::Advisory, "Decide, do not ask routine questions; escalate only a missing owner-held secret, naming its exact slot. ADVISORY: no hook can judge a question's necessity."),
    ("R-E", Enforcement::Mechanical, "Every new CT or VM is created with CPU and memory limits: `pct|qm create|clone` must carry --cpuunits, --cpulimit and --memory (cgroup v2 default weight is 100; use cpuunits 20 and a cpulimit for build workloads)."),
    ("R-F", Enforcement::Mechanical, "No separate memory stores: memory, session and folder search are iotaDB + telos + webfold search + agentvfs with conduit. Writing an MCP server entry named memory* or memoryfold* into a harness config is refused; creating other stores is ADVISORY."),
];

/// The rules as harness constraints. Mechanical ones are rank 0 with a `check`; advisory ones are rank 1 with none.
pub fn constraints() -> Vec<Constraint> {
    RULES
        .iter()
        .map(|(id, enforcement, text)| Constraint {
            id: (*id).into(),
            rank: if *enforcement == Enforcement::Mechanical { 0 } else { 1 },
            source: "owner rules".into(),
            text: format!(
                "{text} [{}]",
                if *enforcement == Enforcement::Mechanical { "mechanical" } else { "advisory" }
            ),
            check: (*enforcement == Enforcement::Mechanical).then(|| format!("owner:{id}")),
        })
        .collect()
}

/// The facts the gate has about the machine, with no config file: injected so every recognition signal is a table row.
#[derive(Clone, Debug, Default)]
pub struct Signals {
    /// `TELOS_WORKSTATION` (non-empty): `1` forces R-C on; anything else is "unset". There is no opt-out: an agent could give it to itself.
    pub var: Option<String>,
    /// The hostname is listed in `TELOS_WORKSTATION_HOSTS`.
    pub host_listed: bool,
    /// An interactive desktop session: `WAYLAND_DISPLAY` set, or `XDG_SESSION_TYPE` x11 or wayland. A bare `DISPLAY` is NOT
    /// one: a headless `orca serve` runs under Xvfb (peregrine1, CT117: `DISPLAY=:100` and the owner home layout, no session type).
    pub display: bool,
    /// The session came in over ssh (`SSH_CONNECTION`, `SSH_CLIENT` or `SSH_TTY`): a forwarded `DISPLAY` on a server is
    /// not a desktop.
    pub ssh: bool,
    /// An ancestor process runs from an Orca desktop AppImage mount (`/.mount_orca`): the desktop app's session tree,
    /// not a headless `orca serve`.
    pub orca_desktop: bool,
    /// The owner's home layout: `$HOME/orca/workspaces` is a directory.
    pub owner_home: bool,
}

impl Signals {
    /// Collect the signals. `env` reads a variable (empty counts as unset), `proc_root` is `/proc`, `home` the home
    /// directory, `hostname` the machine's, `pid` the process whose ancestors are examined.
    pub fn gather(env: &dyn Fn(&str) -> Option<String>, proc_root: &Path, home: Option<&Path>, hostname: &str, pid: u32) -> Signals {
        let set = |k: &str| env(k).map(|v| !v.trim().is_empty()).unwrap_or(false);
        Signals {
            var: env("TELOS_WORKSTATION").map(|v| v.trim().to_string()),
            host_listed: env("TELOS_WORKSTATION_HOSTS").map(|l| l.split(',').any(|h| h.trim() == hostname.trim() && !h.trim().is_empty())).unwrap_or(false),
            display: set("WAYLAND_DISPLAY") || matches!(env("XDG_SESSION_TYPE").as_deref().map(str::trim), Some("x11" | "wayland")),
            ssh: set("SSH_CONNECTION") || set("SSH_CLIENT") || set("SSH_TTY"),
            orca_desktop: ancestor_matches(proc_root, pid, |dir| in_orca_mount(dir)),
            owner_home: home.map(|h| h.join("orca/workspaces").is_dir()).unwrap_or(false),
        }
    }
}

/// Is the process at `dir` (a `/proc/<pid>`) running from an Orca desktop AppImage mount?
fn in_orca_mount(dir: &Path) -> bool {
    let exe = std::fs::read_link(dir.join("exe")).map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let argv0 = std::fs::read(dir.join("cmdline")).map(|b| String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or(&[])).into_owned()).unwrap_or_default();
    exe.contains("/.mount_orca") || argv0.contains("/.mount_orca")
}

/// Does `start` or any ancestor (bounded depth) satisfy `pred`? Reads `status` PPid lines under `proc_root`.
pub fn ancestor_matches(proc_root: &Path, start: u32, pred: impl Fn(&Path) -> bool) -> bool {
    let mut pid = start;
    for _ in 0..64 {
        if pid <= 1 {
            return false;
        }
        let dir = proc_root.join(pid.to_string());
        if pred(&dir) {
            return true;
        }
        let ppid = std::fs::read_to_string(dir.join("status")).ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("PPid:").and_then(|v| v.trim().parse::<u32>().ok())));
        match ppid {
            Some(p) => pid = p,
            None => return false,
        }
    }
    false
}

/// Is R-C on, and why. The reason is printed with every R-C refusal so an exit 2 is attributable.
pub fn recognise(s: &Signals) -> (bool, &'static str) {
    match s.var.as_deref() {
        Some("1") => return (true, "TELOS_WORKSTATION=1 (forced on)"),
        _ => {}
    }
    if s.host_listed {
        return (true, "this hostname is listed in TELOS_WORKSTATION_HOSTS");
    }
    // The default: a desktop display session that did not come in over ssh, on the owner's home layout or inside the Orca
    // desktop app's process tree. No display session (the build box, containers, VMs, a headless `orca serve`) is never
    // a workstation, whatever else is true of it.
    if s.display && !s.ssh && (s.owner_home || s.orca_desktop) {
        return (true, "default: desktop session recognised as the owner's workstation");
    }
    (false, "not a recognised workstation")
}

/// What the rules need to know about the machine and the session. Injected so tests are deterministic.
#[derive(Clone, Debug, Default)]
pub struct Host {
    /// This machine is the owner's workstation (R-C applies).
    pub workstation: bool,
    /// Why `workstation` is what it is (printed with every R-C refusal). Empty for an injected host.
    pub workstation_why: &'static str,
    /// Live local agent sessions, this one included.
    pub local_sessions: usize,
    /// The cap; 0 means "use the default of 1".
    pub session_cap: usize,
    /// This session is the lead (explicit marker).
    pub is_lead: bool,
    /// A lead marker exists at all. Without one the cap refuses nobody, so the rule can never lock out every session.
    pub lead_marked: bool,
}

impl Host {
    /// From the environment: R-C is on when `TELOS_WORKSTATION=1`, when the hostname is listed in `TELOS_WORKSTATION_HOSTS`,
    /// or by default on a recognised desktop (see [`recognise`]); there is no opt-out. Also
    /// `TELOS_LOCAL_SESSION_CAP`, and the lead: `TELOS_LEAD_SESSION=1`, or the marker file
    /// `$HOME/.local/state/telos/lead-session` holding the PID of the lead session. The marker only counts while that PID
    /// is alive (a stale marker designates nobody, so the cap refuses nobody), and this process is the lead when that
    /// PID is one of its ancestors.
    pub fn from_env() -> Host {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        let home = env("HOME");
        let signals = Signals::gather(&env, Path::new("/proc"), home.as_deref().map(Path::new), &hostname, std::process::id());
        let (workstation, workstation_why) = recognise(&signals);
        let proc = Path::new("/proc");
        let marker_pid = env("HOME")
            .and_then(|h| std::fs::read_to_string(Path::new(&h).join(".local/state/telos/lead-session")).ok())
            .and_then(|c| live_marker_pid(proc, &c));
        let env_lead = env("TELOS_LEAD_SESSION").map(|v| v == "1").unwrap_or(false);
        let is_lead = env_lead || marker_pid.map(|p| has_ancestor(proc, std::process::id(), p)).unwrap_or(false);
        Host {
            workstation,
            workstation_why,
            local_sessions: count_sessions_in(proc),
            session_cap: env("TELOS_LOCAL_SESSION_CAP").and_then(|v| v.parse().ok()).unwrap_or(0),
            is_lead,
            lead_marked: env_lead || marker_pid.is_some(),
        }
    }
}

/// The PID in a lead marker, only if that process is alive under `proc_root`.
pub fn live_marker_pid(proc_root: &Path, content: &str) -> Option<u32> {
    let mut it = content.split_whitespace();
    let pid: u32 = it.next()?.parse().ok()?;
    let dir = proc_root.join(pid.to_string());
    if !dir.exists() {
        return None;
    }
    // PID reuse: a marker written as "<pid> <starttime>" must match the process's starttime; a bare pid must still be
    // an agent process (a reused pid is usually some other program).
    match it.next() {
        Some(t) => (starttime(&dir).as_deref() == Some(t)).then_some(pid),
        None => is_agent_process(&dir).then_some(pid),
    }
}

/// Is `target` an ancestor of (or equal to) `start` under `proc_root`? Reads `status` PPid lines; bounded depth.
pub fn has_ancestor(proc_root: &Path, start: u32, target: u32) -> bool {
    let mut pid = start;
    for _ in 0..64 {
        if pid == target {
            return true;
        }
        if pid <= 1 {
            return false;
        }
        let ppid = std::fs::read_to_string(proc_root.join(pid.to_string()).join("status"))
            .ok()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PPid:").and_then(|v| v.trim().parse::<u32>().ok())));
        match ppid {
            Some(p) => pid = p,
            None => return false,
        }
    }
    false
}

/// Is the process at `dir` (a `/proc/<pid>`) an agent CLI? Claude Code runs as `.../claude/versions/<ver>`, so its `comm`
/// is the version string; the executable path (or `comm == claude`) identifies it. codex, pi and opencode are named by
/// `comm`. There is NO cmdline fallback: Orca's `orca-provider-exec` wrappers carry `--output-format stream-json` too and
/// are not sessions, so they are excluded by comm/argv0 before anything else.
fn is_agent_process(dir: &Path) -> bool {
    let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
    // Orca's wrapper. The kernel truncates `comm` to 15 bytes, so it reads `orca-provider-e`, never the full name:
    // match the truncated comm, the basename of either of the first two argv words (the wrapper may be run through
    // node), and the exe basename.
    const WRAPPER: &str = "orca-provider-exec";
    let base_is_wrapper = |s: &str| s.rsplit('/').next() == Some(WRAPPER);
    let argv_wrapper = std::fs::read(dir.join("cmdline"))
        .map(|b| b.split(|c| *c == 0).take(2).any(|w| base_is_wrapper(&String::from_utf8_lossy(w))))
        .unwrap_or(false);
    let exe_wrapper = std::fs::read_link(dir.join("exe")).map(|e| base_is_wrapper(&e.to_string_lossy())).unwrap_or(false);
    if comm.trim() == &WRAPPER[..15] || argv_wrapper || exe_wrapper {
        return false;
    }
    if matches!(comm.trim(), "claude" | "codex" | "pi" | "opencode") {
        return true;
    }
    if let Ok(exe) = std::fs::read_link(dir.join("exe")) {
        let exe = exe.to_string_lossy();
        if exe.contains("/claude/versions/") || exe.ends_with("/claude") {
            return true;
        }
    }
    false
}

/// Field 22 (starttime) of `/proc/<pid>/stat`.
fn starttime(dir: &Path) -> Option<String> {
    let stat = std::fs::read_to_string(dir.join("stat")).ok()?;
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(19).map(str::to_string)
}

/// Live local agent sessions under `proc_root`. An unreadable /proc counts as 0 (fail open for the cap only; every other
/// rule is unaffected).
pub fn count_sessions_in(proc_root: &Path) -> usize {
    let Ok(dir) = std::fs::read_dir(proc_root) else { return 0 };
    dir.flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .filter(|e| is_agent_process(&e.path()))
        .count()
}

/// A refused call: the rule id and the sentence the agent reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub rule: &'static str,
    pub message: String,
}

impl Refusal {
    fn new(rule: &'static str, message: impl Into<String>) -> Refusal {
        Refusal { rule, message: format!("[owner-floor {rule}] {}", message.into()) }
    }
}

/// Split a shell command into segments of words, honouring single and double quotes (a quoted string is one word, so
/// `ssh host 'cargo build'` is the words `ssh`, `host`, `cargo build`). Separators are `;`, `&`, `|` and newline outside
/// quotes. This is a classifier, not a shell: `$(..)` and backticks are not expanded.
pub fn segments(command: &str) -> Vec<Vec<String>> {
    split_segments(command).into_iter().map(|(w, _)| w).collect()
}

/// [`segments`] plus the separator that FOLLOWS each segment: `|` (a pipe, also `|&`), `o` (`||`), `a` (`&&`), or the
/// separator character itself (`;`, `&`, newline). A word-initial unquoted `#` starts a comment that runs to the end of the
/// line, as in a shell: nothing in it is a command and a `<<` in it is not a heredoc.
pub fn split_segments(command: &str) -> Vec<(Vec<String>, char)> {
    let mut out: Vec<(Vec<String>, char)> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut have = false;
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    have = true;
                }
                '\\' => {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                        have = true;
                    }
                }
                ';' | '&' | '|' | '\n' => {
                    let sep = match c {
                        '|' if chars.peek() == Some(&'|') => {
                            chars.next();
                            'o'
                        }
                        '|' if chars.peek() == Some(&'&') => {
                            chars.next();
                            '|'
                        }
                        '&' if chars.peek() == Some(&'&') => {
                            chars.next();
                            'a'
                        }
                        other => other,
                    };
                    if have {
                        words.push(std::mem::take(&mut cur));
                        have = false;
                    }
                    if !words.is_empty() {
                        out.push((std::mem::take(&mut words), sep));
                    }
                }
                '#' if !have => {
                    // a comment: skip to the end of the line (the newline itself is still a separator)
                    while chars.peek().map(|n| *n != '\n').unwrap_or(false) {
                        chars.next();
                    }
                }
                c if c.is_whitespace() => {
                    if have {
                        words.push(std::mem::take(&mut cur));
                        have = false;
                    }
                }
                c => {
                    cur.push(c);
                    have = true;
                }
            },
        }
    }
    if have {
        words.push(cur);
    }
    if !words.is_empty() {
        out.push((words, ' '));
    }
    out
}

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// Wrappers that run the next command unchanged: skipped to find the real command word.
const WRAPPERS: &[&str] = &["env", "nice", "time", "command", "exec", "nohup", "ionice", "sudo", "stdbuf", "timeout"];

/// Options of a wrapper that take the NEXT word as their value, so the value is not mistaken for the command word
/// (`timeout -s KILL 30 bun test`, `env -u FOO bun test`, `sudo -u x npm test`). A purely numeric value (`nice -n 10`,
/// `ionice -c 3`, `timeout -k 5`) is skipped by the numeric rule in [`command_of`], so only non-numeric values are listed.
fn wrapper_takes_value(wrapper: &str, opt: &str) -> bool {
    match wrapper {
        "sudo" => matches!(opt, "-u" | "-g" | "-h" | "-p" | "-C" | "-D" | "-r" | "-t" | "-U"),
        "env" => matches!(opt, "-u" | "-C" | "--unset" | "--chdir"),
        "timeout" => matches!(opt, "-s" | "-k" | "--signal" | "--kill-after"),
        "ionice" => matches!(opt, "-c" | "--class"),
        "stdbuf" => matches!(opt, "-i" | "-o" | "-e" | "--input" | "--output" | "--error"),
        "time" => matches!(opt, "-f" | "-o" | "--format" | "--output"),
        "exec" => opt == "-a",
        _ => false,
    }
}

/// The command word of a segment, past env assignments, transparent wrappers and group openers (`(`, `{`, `!`); plus the
/// words after it. `command -v|-V x` only looks `x` up, so it has no command word.
fn command_of(words: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0;
    while i < words.len() {
        let w = words[i].trim_start_matches('(');
        if w.is_empty() || w == "{" || w == "!" {
            i += 1;
            continue;
        }
        let is_assign = w.contains('=') && !w.starts_with('-') && w.split('=').next().map(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).unwrap_or(false);
        let wrapper = base(w);
        if is_assign || WRAPPERS.contains(&wrapper) {
            i += 1;
            // `nice -n 10`, `ionice -c 3`, `sudo -u x`, `timeout -s KILL 30`: skip dash options and the value after one
            while i < words.len() && words[i].starts_with('-') {
                let opt = words[i].as_str();
                i += 1;
                if wrapper == "command" && matches!(opt, "-v" | "-V") {
                    return None;
                }
                if i < words.len() && (wrapper_takes_value(wrapper, opt) || words[i].chars().all(|c| c.is_ascii_digit())) {
                    i += 1;
                }
            }
            // `timeout 30 cargo build`: the duration
            if wrapper == "timeout" && i < words.len() && words[i].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                i += 1;
            }
            continue;
        }
        return Some((base(w), &words[i + 1..]));
    }
    None
}

/// The variables the gate reads to recognise the workstation (and the opt-in variables). A launch that changes them for a
/// child agent runtime would run that runtime's gate with R-C off, so on a workstation it is refused (item 220: there is no
/// agent-reachable opt-out). The escapes that already pass are `box-run`, `ssh`, `pct exec`.
fn is_recognition_var(name: &str) -> bool {
    name.starts_with("TELOS_WORKSTATION") || matches!(name, "WAYLAND_DISPLAY" | "XDG_SESSION_TYPE" | "SSH_CONNECTION" | "SSH_CLIENT" | "SSH_TTY" | "HOME")
}

/// Agent runtimes and the orchestrator that starts them: each one runs its own gate from its own environment.
const AGENT_RUNTIMES: &[&str] = &["claude", "codex", "pi", "opencode", "orca", "orca-ide"];

/// Does the part of a segment before the command word clear or change the recognition variables: an assignment
/// (`WAYLAND_DISPLAY= claude`), `env -i|--ignore-environment|-`, `env -u VAR|--unset VAR|--unset=VAR`?
fn scrubs_recognition(prefix: &[String]) -> bool {
    let mut in_env = false;
    let mut k = 0;
    while k < prefix.len() {
        let w = prefix[k].trim_start_matches('(');
        if base(w) == "env" {
            in_env = true;
        } else if let Some((name, _)) = w.split_once('=').filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')) {
            if is_recognition_var(name) {
                return true;
            }
        } else if in_env {
            match w {
                "-i" | "--ignore-environment" | "-" => return true,
                "-u" | "--unset" => {
                    if prefix.get(k + 1).map(|v| is_recognition_var(v)).unwrap_or(false) {
                        return true;
                    }
                }
                _ => {
                    if w.strip_prefix("--unset=").map(is_recognition_var).unwrap_or(false) || w.strip_prefix("-u").filter(|r| !r.is_empty() && !r.starts_with('-')).map(is_recognition_var).unwrap_or(false) {
                        return true;
                    }
                }
            }
        }
        k += 1;
    }
    false
}

/// `export|unset NAME...` of a recognition variable: pointless unless a later command in the same shell inherits it.
fn changes_recognition_var(cmd: &str, args: &[String]) -> bool {
    matches!(cmd, "export" | "unset") && args.iter().any(|a| is_recognition_var(a.split('=').next().unwrap_or("")))
}

/// Commands that run on or talk to another machine, or are not builds. `cargo-slot` and `cargo-slot2` are deliberately
/// NOT here: they build on the workstation and only gate its memory. `box-run` runs its command on the build box.
const CLUSTER_TOOLS: &[&str] = &["ssh", "scp", "rsync", "box-run", "lane-status", "orca", "orca-ide", "gh", "git", "pct", "qm", "kill"];

fn has_arg(args: &[String], any: &[&str]) -> bool {
    args.iter().any(|a| any.contains(&a.as_str()))
}

/// JavaScript package managers, runtimes, bundlers, compilers, test runners and linters (Orca item 220). On the
/// workstation each of these is refused unless it is a help or version form ([`js_help_or_version`]): a test, check,
/// build, lint, dev server, `npm run <anything>`, `node file.js` or `bun file.ts` is the same memory hog `cargo` is, and a
/// list of verbs cannot know what a package script compiles. One entry per runner, each with its own row in
/// `tests/r_c_table.tsv`.
const JS_RUNNERS: &[&str] = &[
    "bun", "bunx", "npm", "pnpm", "pnpx", "yarn", "yarnpkg", "corepack", "node", "nodejs", "deno", "tsx", "ts-node", "ts-node-esm", "vitest", "jest", "tsc",
    "tsc-watch", "eslint", "next", "nuxt", "nuxi", "vite", "webpack", "webpack-cli", "rollup", "esbuild", "parcel", "tsup", "turbo", "nx", "mocha", "ava",
    "playwright", "cypress", "prettier", "biome", "stylelint", "astro", "babel", "swc", "gulp", "grunt", "ng", "react-scripts", "gatsby", "storybook", "lerna",
    "rspack", "remix", "svelte-kit", "svelte-check", "vue-tsc", "wrangler", "nodemon", "prisma", "drizzle-kit", "postcss", "tailwindcss", "sass", "pm2", "knip",
    "vitepress", "docusaurus", "serve", "http-server", "concurrently", "npm-run-all", "tsserver",
];

/// A word of a classified command without a trailing redirection (`test>log` is `test`) or a closing group (`)`).
fn js_arg(a: &str) -> &str {
    a.split(['>', '<']).next().unwrap_or("").trim_end_matches([')', '}'])
}

/// `--help`, `-h`, `--version` or `-v` as the ONLY argument (redirections do not count). Anything else is a run: a flag
/// after a script (`node build.js -v`, `bun run build -- --help`) is that script's argument, and a flag before one
/// (`grunt -v build`, `ava -v`, `npm -v test`) does not stop the tool from running the rest.
fn js_help_or_version(name: &str, args: &[String]) -> bool {
    let mut real = args.iter().filter(|raw| {
        let a = js_arg(raw);
        !(a != raw.as_str() && (a.is_empty() || a.chars().all(|c| c.is_ascii_digit()))) // a redirection (`> out`, `2>/dev/null`)
    });
    match (real.next(), real.next()) {
        (Some(only), None) => match js_arg(only) {
            "--help" | "-h" | "--version" => true,
            "-v" => !matches!(name, "ava" | "grunt"), // ava and grunt spell --verbose `-v`: that runs
            _ => false,
        },
        _ => false,
    }
}

fn js_refusal(name: &str, args: &[String]) -> bool {
    JS_RUNNERS.contains(&name) && !js_help_or_version(name, args)
}

/// curl writes a file with `-o FILE`, `-O`, `--output FILE`, `--remote-name`, `--remote-name-all`, or either short flag
/// inside a cluster (`-sSLo x`, `-sO`, `-ox`). A cluster is read left to right and stops at a flag that takes a value
/// (`-XPOST`, `-HAccept:o`), whose rest is that value. An output to `/dev/null` writes nothing (a status probe).
fn curl_downloads(args: &[String]) -> bool {
    let to_null = |v: Option<&String>| v.map(String::as_str) == Some("/dev/null");
    for (i, a) in args.iter().enumerate() {
        let a = a.as_str();
        if matches!(a, "--remote-name" | "--remote-name-all") {
            return true;
        }
        if a == "--output" {
            if !to_null(args.get(i + 1)) {
                return true;
            }
            continue;
        }
        if let Some(v) = a.strip_prefix("--output=") {
            if v != "/dev/null" {
                return true;
            }
            continue;
        }
        if a.len() > 1 && a.starts_with('-') && !a.starts_with("--") {
            for (j, c) in a[1..].char_indices() {
                if c == 'O' {
                    return true;
                }
                if c == 'o' {
                    let rest = &a[1 + j + 1..];
                    let null = if rest.is_empty() { to_null(args.get(i + 1)) } else { rest == "/dev/null" };
                    if !null {
                        return true;
                    }
                    break;
                }
                if "AbcCdDeEFHKmPQrTuUwXxyYzt".contains(c) {
                    break;
                }
            }
        }
    }
    false
}


/// The inner command of `sh -c '...'`, `bash -lc '...'`, `sh -ec '...'`: the word after the first option cluster that
/// contains `c`.
fn shell_inner(args: &[String]) -> Option<&String> {
    let i = args.iter().position(|a| a == "-c" || (a.starts_with('-') && !a.starts_with("--") && a.len() > 2 && a[1..].chars().all(|c| c.is_ascii_alphabetic()) && a.contains('c')))?;
    args.get(i + 1)
}

fn workstation_refusal(cmd: &str, args: &[String]) -> Option<String> {
    let name = cmd;
    let clones = (name == "git" && args.first().map(String::as_str) == Some("clone")) || (name == "gh" && args.first().map(String::as_str) == Some("repo") && args.get(1).map(String::as_str) == Some("clone"));
    if CLUSTER_TOOLS.contains(&name) && !clones {
        return None;
    }
    let js = js_refusal(name, args);
    let refused = clones
        || js
        || match name {
            "cargo" | "rustc" | "rustup" | "nix" | "nix-build" | "nix-shell" | "nix-env" | "docker" | "podman" | "docker-compose" | "wget" | "npx" => true,
            "pip" | "pip3" | "pipx" => has_arg(args, &["install"]),
            "uv" => has_arg(args, &["install", "add", "sync", "pip", "tool"]),
            "npm" | "pnpm" | "yarn" | "bun" => has_arg(args, &["install", "i", "add", "ci"]),
            "curl" => curl_downloads(args),
            n if n.starts_with("cargo-") => true,
            _ => false,
        };
    refused.then(|| {
        if js && !(matches!(name, "npm" | "pnpm" | "yarn" | "bun") && has_arg(args, &["install", "i", "add", "ci"])) {
            format!("`{name}` runs JavaScript tooling (test, check, build, lint, dev, a package script, a bundle or a script file) ON the workstation, so it is refused like cargo: run it on the cluster (ssh to CT591/CT597/the build box, box-run, or pct exec over ssh). Only --help, -h, --version or -v as the only argument is allowed here.")
        } else if name.starts_with("cargo-slot") {
            format!("`{name}` builds ON the workstation (it only gates memory), so it is refused like cargo: run the build on the cluster (ssh to CT591/CT597/the build box, box-run, or pct exec over ssh).")
        } else {
            format!("`{name}` is not run on the workstation: run it on the cluster (ssh to CT591/CT597/the build box, box-run, or pct exec over ssh). No cargo, rustc, nix, docker, package install, vendor, fetch, clone or download here.")
        }
    })
}

/// R-E: the whole command text is scanned, quotes included, because `ssh mini 'pct create ...'` still creates a CT.
/// `create` must carry the three limits itself; `clone` accepts none of them, so a clone must be chained with a
/// `pct set|qm set` in the same command text that carries them.
fn limits_refusal(command: &str) -> Option<String> {
    let lower = command.to_ascii_lowercase();
    let missing = |lower: &str| -> Vec<&'static str> {
        ["--cpuunits", "--cpulimit", "--memory"].into_iter().filter(|f| !flag_has_number(lower, f)).collect()
    };
    for kind in ["pct", "qm"] {
        if lower.contains(&format!("{kind} create")) {
            let m = missing(&lower);
            if !m.is_empty() {
                return Some(format!("a CT/VM is created without {}: pass --cpuunits (20 for build workloads), --cpulimit and --memory with numbers.", m.join(", ")));
            }
        }
        if lower.contains(&format!("{kind} clone")) {
            let m = missing(&lower);
            if !lower.contains(&format!("{kind} set")) || !m.is_empty() {
                return Some(format!("`{kind} clone` accepts no --cpuunits/--cpulimit/--memory: chain `&& {kind} set <id> --cpuunits N --cpulimit N --memory N` in the SAME command so the clone is limited (missing: {}).", if m.is_empty() { format!("a `{kind} set`") } else { m.join(", ") }));
            }
        }
    }
    None
}

fn flag_has_number(text: &str, flag: &str) -> bool {
    let mut from = 0;
    while let Some(i) = text[from..].find(flag) {
        let rest = &text[from + i + flag.len()..];
        let rest = rest.strip_prefix('=').or_else(|| rest.strip_prefix(' ')).unwrap_or("");
        if rest.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
            return true;
        }
        from += i + flag.len();
    }
    false
}

fn word_set(text: &str) -> Vec<String> {
    text.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn has_clock(text: &str) -> bool {
    let b = text.as_bytes();
    let hhmm = (0..b.len().saturating_sub(3)).any(|i| {
        b[i].is_ascii_digit() && (b[i + 1] == b':' && b[i + 2].is_ascii_digit() && b[i + 3].is_ascii_digit() || (b[i + 1].is_ascii_digit() && i + 4 < b.len() && b[i + 2] == b':' && b[i + 3].is_ascii_digit() && b[i + 4].is_ascii_digit()))
    });
    let iso = (0..b.len().saturating_sub(9)).any(|i| {
        b[i..i + 4].iter().all(u8::is_ascii_digit) && b[i + 4] == b'-' && b[i + 5].is_ascii_digit() && b[i + 6].is_ascii_digit() && b[i + 7] == b'-' && b[i + 8].is_ascii_digit() && b[i + 9].is_ascii_digit()
    });
    let words = word_set(text);
    let zone = words.iter().any(|w| matches!(w.as_str(), "aedt" | "aest" | "utc" | "gmt" | "z"));
    iso || (hhmm && zone)
}

/// A report is about a slip when it says so: the word slip/slipped/slips/slipping, or a phrase naming a missed or late
/// target. A bare `delay` or `delayed` (a TCP delay, a delayed ack) is NOT a slip.
fn is_slip(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let words = word_set(text);
    words.iter().any(|w| matches!(w.as_str(), "slip" | "slips" | "slipped" | "slipping"))
        || ["missed target", "missed the target", "missed deadline", "missed the deadline", "late against", "running late", "behind schedule", "past the target", "past target"]
            .iter()
            .any(|p| lower.contains(p))
}

/// R-A: a report that mentions a slip must carry a cause, a next action and an absolute time.
pub fn lint_report(text: &str) -> Result<(), String> {
    if !is_slip(text) {
        return Ok(());
    }
    let words = word_set(text);
    let lower = text.to_ascii_lowercase();
    let mut missing = Vec::new();
    if !(words.iter().any(|w| matches!(w.as_str(), "cause" | "because" | "due")) ) {
        missing.push("a cause (\"cause: ...\")");
    }
    if !(lower.contains("next action") || lower.contains("next step") || lower.contains("next:")) {
        missing.push("a next action (\"next action: ...\")");
    }
    if !has_clock(text) {
        missing.push("an absolute time (e.g. 21:00 AEDT or 2026-12-05)");
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("a slip report must state {}.", missing.join(", ")))
    }
}

/// The text flags whose value is a report, and the flags that name a file holding one.
const REPORT_FLAGS: &[&str] = &["--body", "--text", "--question", "--subject"];
const REPORT_FILE_FLAGS: &[&str] = &["--body-file", "--text-file", "--question-file"];
/// A named report file is read up to this many bytes.
const REPORT_FILE_MAX: u64 = 64 * 1024;

fn read_bounded(path: &str) -> Option<String> {
    use std::io::Read;
    if path == "-" || path.is_empty() {
        return None;
    }
    let mut buf = Vec::new();
    std::fs::File::open(path).ok()?.take(REPORT_FILE_MAX).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn report_texts(words: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let inline = REPORT_FLAGS.iter().find_map(|f| w.strip_prefix(&format!("{f}=")).map(str::to_string));
        let file = REPORT_FILE_FLAGS.iter().find_map(|f| w.strip_prefix(&format!("{f}=")).map(str::to_string));
        if let Some(v) = inline {
            out.push(v);
        } else if let Some(p) = file {
            out.extend(read_bounded(&p));
        } else if REPORT_FLAGS.contains(&w.as_str()) {
            if let Some(v) = words.get(i + 1) {
                out.push(v.clone());
            }
        } else if REPORT_FILE_FLAGS.contains(&w.as_str()) {
            if let Some(p) = words.get(i + 1) {
                out.extend(read_bounded(p));
            }
        }
    }
    out
}

fn is_report_command(cmd: &str, args: &[String]) -> bool {
    cmd == "orca" && matches!(args.first().map(String::as_str), Some("orchestration") | Some("bot"))
}

/// R-F: an MCP server entry named memory* in a harness config. TOML: a `[mcp_servers.memory*]` table. JSON: a key
/// `"memory*"` whose value is an object that opens with a server field (`command`, `url`, `type`, `args`, `transport`);
/// a `"command"` elsewhere in the edit (hook entries use it) is not enough.
fn memory_server_entry(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("[mcp_servers.memory") {
        return true;
    }
    let mut from = 0;
    while let Some(p) = lower[from..].find("\"memory") {
        let start = from + p + 1;
        let Some(q) = lower[start..].find('"') else { break };
        let after = lower[start + q + 1..].trim_start();
        from = start + q + 1;
        let Some(after) = after.strip_prefix(':') else { continue };
        let Some(after) = after.trim_start().strip_prefix('{') else { continue };
        let Some(after) = after.trim_start().strip_prefix('"') else { continue };
        let key: String = after.chars().take_while(|c| *c != '"').collect();
        if matches!(key.as_str(), "command" | "url" | "type" | "args" | "transport") {
            return true;
        }
    }
    false
}

/// R-F for shell: a command that writes a known harness settings file (a `>` redirect whose target is one, `tee`,
/// `sed -i`, `jq`, `cp`, `mv`, `perl`) and names a memory* server. A classifier on the command text, not a parser.
fn memory_config_write(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    const TARGETS: &[&str] = &["settings.json", "settings.local.json", ".claude.json", "config.toml", "mcp.json", "mcp_config.json"];
    if !TARGETS.iter().any(|t| lower.contains(t)) {
        return false;
    }
    let names_memory = lower.contains("memoryfold") || lower.contains("mcp_servers.memory") || lower.contains("\"memory") || lower.contains("\\\"memory");
    if !names_memory {
        return false;
    }
    let redirect = lower.rfind('>').map(|i| TARGETS.iter().any(|t| lower[i..].contains(t))).unwrap_or(false);
    let tool_write = segments(command).iter().any(|w| match command_of(w) {
        Some((c, a)) => match c {
            "tee" | "jq" | "perl" | "cp" | "mv" => a.iter().any(|x| TARGETS.iter().any(|t| x.to_ascii_lowercase().contains(t))),
            "sed" => a.iter().any(|x| x.starts_with("-i")),
            _ => false,
        },
        None => false,
    });
    redirect || tool_write
}

fn is_mcp_config_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with("settings.json") || p.ends_with("settings.local.json") || p.ends_with(".mcp.json") || p.ends_with("mcp.json") || p.ends_with("config.toml") || p.ends_with(".claude.json") || p.ends_with("mcp_config.json")
}

/// Commands an over-cap session may always run, so it can always close sessions and reach the cluster.
const CAP_EXEMPT: &[&str] = &["ssh", "scp", "kill"];

/// `orca`/`orca-ide` subcommands an over-cap session may run: closing and inspecting, replying to the coordinator. NOT
/// `agent launch`, `terminal create`/`split`, `worktree create` or `orchestration worker-start`, which add sessions.
fn orca_exempt(args: &[String]) -> bool {
    let a = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match a(0) {
        "status" | "list" => true,
        "agent" => matches!(a(1), "close" | "stop" | "status" | "list" | "read" | "show"),
        "terminal" => matches!(a(1), "close" | "stop" | "list" | "read" | "show" | "status"),
        "worktree" => matches!(a(1), "ps" | "list" | "show"),
        "bot" => matches!(a(1), "item" | "work" | "chats") && matches!(a(2), "list" | "show" | ""),
        "orchestration" => match a(1) {
            "check" | "reply" => true,
            // a status/reply send only; a handoff or question send re-opens and wakes a worker
            "send" => args.windows(2).any(|w| w[0] == "--type" && matches!(w[1].as_str(), "status" | "reply")) || args.iter().any(|x| x == "--type=status" || x == "--type=reply"),
            _ => false,
        },
        _ => false,
    }
}

fn cap_exempt(command: &str) -> bool {
    let segs = segments(command);
    !segs.is_empty()
        && segs.iter().all(|w| match command_of(w) {
            Some((c, args)) if matches!(c, "orca" | "orca-ide") => orca_exempt(args),
            Some((c, _)) => CAP_EXEMPT.contains(&c),
            None => false,
        })
}

/// The decision for one tool call. `tool` is the runtime's tool name (any case), `input` its arguments.
pub fn check(tool: &str, input: &Value, host: &Host) -> Result<(), Refusal> {
    check_inner(tool, input, host).map_err(|mut r| {
        // One line says WHY R-C is active, so an exit 2 is attributable (recognised workstation vs the variable).
        if r.rule == "R-C" && !host.workstation_why.is_empty() {
            r.message.push_str(&format!(" [R-C is active here: {}]", host.workstation_why));
        }
        r
    })
}

fn check_inner(tool: &str, input: &Value, host: &Host) -> Result<(), Refusal> {
    let name = tool.to_ascii_lowercase();
    let is_edit = matches!(name.as_str(), "edit" | "write" | "notebookedit" | "apply_patch" | "multiedit");
    let command_text = find_command(input, 0, shellish(&name));
    let command = command_text.as_deref().unwrap_or("");
    // A shell tool by name (Bash, shell, exec_command, local_shell, run_shell_command, an MCP shell tool, ...) or any
    // other tool that carries a command string.
    let is_shell = shellish(&name) || (!is_edit && !command.is_empty());

    // R-C session cap: tools only. The lead is exempt; with no live lead designated the cap refuses nobody; orca, ssh,
    // scp and kill always run so an over-cap session can be closed.
    if host.workstation && (is_shell || is_edit) && !(is_shell && cap_exempt(command)) {
        let cap = if host.session_cap == 0 { 1 } else { host.session_cap };
        if host.lead_marked && !host.is_lead && host.local_sessions > cap {
            return Err(Refusal::new("R-C", format!("{} local agent sessions are running and the cap is {cap}; this session is not the lead, so its tools are refused (closing and inspecting orca commands, ssh, scp and kill still run, to close sessions). Close a session or run the work in a cluster VM.", host.local_sessions)));
        }
    }

    if is_edit {
        let path = input.get("file_path").or_else(|| input.get("path")).and_then(Value::as_str).unwrap_or("");
        if is_mcp_config_path(path) {
            let content = ["new_string", "content", "new_str", "patch", "input"].iter().filter_map(|k| input.get(*k).and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
            if memory_server_entry(&content) {
                return Err(Refusal::new("R-F", "no separate memory stores: an MCP server entry named memory* is not written into a harness config. Memory, session and folder search are iotaDB + telos + webfold search + agentvfs with conduit."));
            }
        }
        return Ok(());
    }

    if !is_shell || command.trim().is_empty() {
        return Ok(());
    }
    if let Some(m) = limits_refusal(command) {
        return Err(Refusal::new("R-E", m));
    }
    if memory_config_write(command) {
        return Err(Refusal::new("R-F", "no separate memory stores: this command writes a memory* MCP server into a harness config."));
    }
    check_command(command, host, 0)
}

/// Heredoc bodies are DATA unless a local shell reads them (Orca item 220). Returns the command with every heredoc body
/// removed (the `<<WORD` operator stays) and, per heredoc, the command line that carries it plus its body. Quote aware
/// (`echo "<<EOF"` is not a heredoc), handles `<<-` and several heredocs on one line, and refuses to guess in two cases
/// so nothing is hidden: `<<` inside `((...))` arithmetic, and a body that is never terminated (the text stays a command).
pub struct Heredoc {
    /// The command line that carries the `<<` operator.
    pub line: String,
    pub body: String,
    /// Which heredoc operator on that line this is (0 for the first).
    pub ord: usize,
    /// The delimiter was quoted or backslashed: the body is not expanded by the shell.
    pub quoted: bool,
}

pub fn split_heredocs(command: &str) -> (String, Vec<Heredoc>) {
    let chars: Vec<char> = command.chars().collect();
    let n = chars.len();
    let mut out = String::new();
    let mut line_start = 0usize;
    let mut docs: Vec<Heredoc> = Vec::new();
    let mut pending: Vec<(String, bool, bool)> = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < n {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            i += 1;
            if c == q {
                quote = None;
            } else if c == '\\' && q == '"' && i < n {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        match c {
            '\\' => {
                out.push(c);
                i += 1;
                if i < n {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            '\'' | '"' => {
                quote = Some(c);
                out.push(c);
                i += 1;
            }
            '\n' => {
                let line = out[line_start..].to_string();
                out.push('\n');
                i += 1;
                if !pending.is_empty() {
                    let mut rest = i;
                    let mut found: Vec<String> = Vec::new();
                    let mut ok = true;
                    for (delim, strip, _) in &pending {
                        let mut body = String::new();
                        let mut terminated = false;
                        while rest < n {
                            let mut j = rest;
                            while j < n && chars[j] != '\n' {
                                j += 1;
                            }
                            let l: String = chars[rest..j].iter().collect();
                            rest = if j < n { j + 1 } else { j };
                            let cmp = if *strip { l.trim_start_matches('\t') } else { l.as_str() };
                            if cmp == delim {
                                terminated = true;
                                break;
                            }
                            body.push_str(&l);
                            body.push('\n');
                        }
                        if !terminated {
                            ok = false;
                            break;
                        }
                        found.push(body);
                    }
                    if ok {
                        for (ord, body) in found.into_iter().enumerate() {
                            docs.push(Heredoc { line: line.clone(), body, ord, quoted: pending[ord].2 });
                        }
                        i = rest;
                    } // else: not a heredoc after all; the following text stays visible as commands
                    pending.clear();
                }
                line_start = out.len();
            }
            '<' if chars.get(i + 1) == Some(&'<') && chars.get(i + 2) != Some(&'<') && chars.get(i + 2) != Some(&'(') && arith_depth(&out[line_start..]) == 0 => {
                out.push_str("<<");
                i += 2;
                let mut strip = false;
                if chars.get(i) == Some(&'-') {
                    strip = true;
                    out.push('-');
                    i += 1;
                }
                while i < n && (chars[i] == ' ' || chars[i] == '\t') {
                    out.push(chars[i]);
                    i += 1;
                }
                let mut d = String::new();
                let mut q2: Option<char> = None;
                let mut dquoted = false;
                while i < n {
                    let ch = chars[i];
                    match q2 {
                        Some(q) => {
                            out.push(ch);
                            i += 1;
                            if ch == q {
                                q2 = None;
                            } else {
                                d.push(ch);
                            }
                        }
                        None => {
                            if ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>' | '(' | ')') {
                                break;
                            }
                            out.push(ch);
                            i += 1;
                            if ch == '\'' || ch == '"' {
                                q2 = Some(ch);
                                dquoted = true;
                            } else if ch == '\\' {
                                dquoted = true;
                                if i < n {
                                    d.push(chars[i]);
                                    out.push(chars[i]);
                                    i += 1;
                                }
                            } else {
                                d.push(ch);
                            }
                        }
                    }
                }
                if d.is_empty() {
                    continue;
                }
                pending.push((d, strip, dquoted));
            }
            '#' if out[line_start..].chars().last().map(|p| p.is_whitespace() || matches!(p, ';' | '|' | '&' | '(')).unwrap_or(true) => {
                // a word-initial `#` is a comment to the end of the line: a `<<` in it is not a heredoc
                while i < n && chars[i] != '\n' {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    (out, docs)
}

/// Open `((` minus closed `))` on a line: a `<<` inside arithmetic is a shift, not a heredoc.
fn arith_depth(line: &str) -> i32 {
    line.matches("((").count() as i32 - line.matches("))").count() as i32
}

/// Is the process that reads this heredoc a LOCAL shell? `line` is the command line that carries the `<<`: the segment
/// with the `<<` word reads it, or the next segment when it is piped into one (`cat <<EOF | bash`). `ssh box bash <<EOF`
/// and `cat <<EOF | ssh box bash` are remote runs, so their bodies are data.
fn heredoc_read_by_local_shell(line: &str, ord: usize) -> bool {
    let is_shell = |w: &[String]| command_of(w).map(|(c, _)| matches!(c, "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash" | "source" | ".")).unwrap_or(false);
    let segs = split_segments(line);
    // This heredoc's own operator: the `ord`-th word that contains `<<` (`bash 3<<EOF` has the word `3<<EOF`).
    let mut seen = 0;
    let mut at = None;
    'find: for (idx, (words, _)) in segs.iter().enumerate() {
        for w in words {
            if w.contains("<<") {
                if seen == ord {
                    at = Some(idx);
                    break 'find;
                }
                seen += 1;
            }
        }
    }
    let Some(mut i) = at else { return true };
    // Its consumer, then the rest of its pipeline: `cat <<EOF | tee x | bash` feeds the body to bash. `;`, `&&`, `||` and `&`
    // end the pipeline.
    loop {
        if is_shell(&segs[i].0) {
            return true;
        }
        if segs[i].1 == '|' && i + 1 < segs.len() {
            i += 1;
        } else {
            return false;
        }
    }
}

/// The text of every `$(...)` and backtick command substitution in a heredoc body (nested parentheses balanced).
fn command_substitutions(body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    let mut subs = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' {
            i += 2;
            continue;
        }
        if chars[i] == '$' && chars.get(i + 1) == Some(&'(') && chars.get(i + 2) != Some(&'(') {
            let mut depth = 1;
            let mut j = i + 2;
            while j < chars.len() && depth > 0 {
                match chars[j] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let end = if depth == 0 { j - 1 } else { j };
            subs.push(chars[i + 2..end].iter().collect::<String>());
            i += 2; // look inside as well: nested substitutions are scanned again by the recursion on the text
            continue;
        }
        if chars[i] == '`' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '`' {
                j += 1;
            }
            subs.push(chars[i + 1..j.min(chars.len())].iter().collect::<String>());
            i = j + 1;
            continue;
        }
        i += 1;
    }
    subs
}

fn check_command(command: &str, host: &Host, depth: u8) -> Result<(), Refusal> {
    let (stripped, docs) = split_heredocs(command);
    for words in segments(&stripped) {
        let Some((cmd, args)) = command_of(&words) else { continue };
        if matches!(cmd, "memoryfold_mcp" | "memoryfold-mcp") {
            return Err(Refusal::new("R-C", "an MCP sidecar is a thin binding and is never run directly to probe it (memoryfold-mcp replays its whole log into RAM)."));
        }
        if matches!(cmd, "claude" | "codex") && args.windows(2).any(|w| w[0] == "mcp" && w[1] == "add") && args.iter().any(|a| a.to_ascii_lowercase().starts_with("memory")) {
            return Err(Refusal::new("R-F", "no separate memory stores: an MCP server named memory* is not added to a harness."));
        }
        if is_report_command(cmd, args) {
            for t in report_texts(args) {
                if let Err(m) = lint_report(&t) {
                    return Err(Refusal::new("R-A", m));
                }
            }
        }
        if host.workstation {
            // No agent-reachable opt-out: the recognition variables are not changed for a child agent runtime.
            let prefix = &words[..words.len().saturating_sub(args.len() + 1)];
            if (AGENT_RUNTIMES.contains(&cmd) && scrubs_recognition(prefix)) || changes_recognition_var(cmd, args) {
                return Err(Refusal::new("R-C", format!("`{cmd}` would change the variables the workstation gate reads (TELOS_WORKSTATION*, WAYLAND_DISPLAY, XDG_SESSION_TYPE, SSH_*, HOME) for a child agent runtime or a later command, which is an opt-out an agent could give itself: there is none. Run the work on the cluster instead (ssh to the build box, box-run, pct exec).")));
            }
            if let Some(m) = workstation_refusal(cmd, args) {
                return Err(Refusal::new("R-C", m));
            }
            // `sh -c "cargo build"` is still a local cargo.
            // `bash -lc`, `sh -ec`, `eval "..."` and a nested `sh -c "sh -c '...'"` are the same local run.
            if depth < 4 && matches!(cmd, "sh" | "bash" | "zsh" | "dash" | "ksh" | "ash") {
                if let Some(inner) = shell_inner(args) {
                    check_command(inner, host, depth + 1)?;
                }
            }
            if depth < 4 && cmd == "eval" {
                check_command(&args.join(" "), host, depth + 1)?;
            }
        }
    }
    // A heredoc body is data, unless a local shell reads it: then it is a script and every line is a command.
    if host.workstation && depth < 4 {
        for doc in docs {
            // An unquoted delimiter means the local shell expands the body BEFORE any consumer sees it, so a `$(cmd)` or
            // backtick in it runs here whoever reads the body (`ssh box bash <<EOF` included).
            if !doc.quoted {
                for sub in command_substitutions(&doc.body) {
                    check_command(&sub, host, depth + 1)?;
                }
            }
            if heredoc_read_by_local_shell(&doc.line, doc.ord) {
                check_command(&doc.body, host, depth + 1)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ws() -> Host {
        Host { workstation: true, workstation_why: "", local_sessions: 1, session_cap: 0, is_lead: false, lead_marked: false }
    }
    fn bash(c: &str) -> Value {
        json!({ "command": c })
    }
    fn refused(c: &str, host: &Host) -> Option<&'static str> {
        check("Bash", &bash(c), host).err().map(|r| r.rule)
    }

    #[test]
    fn r_c_local_builds_downloads_and_nix_are_refused_on_the_workstation() {
        for c in [
            "cargo build --release", "cargo test -p telos-harness", "cargo vendor vendor", "cargo fetch", "rustc x.rs",
            "nix build .#x", "nix-shell -p git", "docker run x", "wget https://example.org/x", "curl -o x https://example.org/x",
            "curl -O https://example.org/x", "git clone https://github.com/a/b", "cd x && cargo check", "CARGO_HOME=/x nice cargo build",
            "sh -c 'cargo build'", "cargo-nextest run",
        ] {
            assert_eq!(refused(c, &ws()), Some("R-C"), "{c}");
        }
    }

    #[test]
    fn r_c_the_cluster_and_read_only_tools_stay_allowed() {
        for c in [
            "ssh root@10.0.103.2 'pct exec 591 -- cargo build --release'", "box-run cargo test", "lane-status x",
            "ssh a 'tar -cf - src' | ssh b 'cat > f'", "git status", "git log --oneline", "gh api repos/a/b", "ls -la", "curl -s https://example.org/x",
            "rsync -a x host:/y",
        ] {
            assert_eq!(refused(c, &ws()), None, "{c}");
        }
    }

    #[test]
    fn r_c_is_inert_off_the_workstation() {
        let off = Host { workstation: false, ..ws() };
        assert_eq!(refused("cargo build", &off), None);
    }

    #[test]
    fn r_c_session_cap_refuses_tools_of_a_non_lead_session_only_when_a_lead_is_designated() {
        let over = Host { local_sessions: 3, lead_marked: true, ..ws() };
        assert_eq!(refused("ls", &over), Some("R-C"), "non-lead over cap");
        assert!(check("Edit", &json!({"file_path": "/x/a.rs"}), &over).is_err());
        let lead = Host { is_lead: true, ..over.clone() };
        assert_eq!(refused("ls", &lead), None, "the lead is exempt");
        let no_lead = Host { lead_marked: false, ..over.clone() };
        assert_eq!(refused("ls", &no_lead), None, "no lead designated: the cap refuses nobody");
        let cap3 = Host { session_cap: 3, ..over };
        assert_eq!(refused("ls", &cap3), None, "at the cap");
    }

    #[test]
    fn r_c_a_memory_sidecar_is_never_run_directly() {
        assert_eq!(refused("/home/u/.local/bin/memoryfold-mcp", &ws()), Some("R-C"));
        assert_eq!(refused("memoryfold_mcp --probe", &Host::default()), Some("R-C"));
    }

    #[test]
    fn r_e_pct_and_qm_create_need_cpu_and_memory_limits() {
        let ok = "pct create 700 local:vztmpl/x.tar.zst --cpuunits 20 --cpulimit 3 --memory 8192";
        assert_eq!(refused(ok, &Host::default()), None);
        assert_eq!(refused("ssh root@mini 'pct create 700 t --cpuunits=20 --cpulimit=3 --memory=8192'", &Host::default()), None);
        for bad in [
            "pct create 700 local:vztmpl/x.tar.zst",
            "pct create 700 t --cpuunits 20 --memory 8192",
            "qm create 800 --cpulimit 2 --memory 4096",
            "ssh root@mini 'qm clone 1 2 --memory 2048'",
            "pct create 700 t --cpuunits 20 --cpulimit 3 --memory",
        ] {
            assert_eq!(refused(bad, &Host::default()), Some("R-E"), "{bad}");
        }
        assert_eq!(refused("pct list", &Host::default()), None);
    }

    #[test]
    fn r_a_a_slip_report_needs_cause_next_action_and_an_absolute_time() {
        let good = "orca orchestration send --type status --body 'slip: PR1 build late. cause: queue behind iotadb tests. next action: rerun at 21:00 AEDT'";
        assert_eq!(refused(good, &Host::default()), None);
        let no_cause = "orca orchestration send --body 'slip: PR1 missed. next action: rerun at 21:00 AEDT'";
        let no_action = "orca orchestration send --body 'slip: PR1 delayed because the queue is long, 21:00 AEDT'";
        let no_time = "orca bot item comment 187 --text 'slip: delayed, cause: queue, next action: rerun soon'";
        for bad in [no_cause, no_action, no_time] {
            assert_eq!(refused(bad, &Host::default()), Some("R-A"), "{bad}");
        }
        // a report that is not about a slip is not linted, and `--body=...` form is read too
        assert_eq!(refused("orca orchestration send --body 'PR1 merged'", &Host::default()), None);
        assert_eq!(refused("orca orchestration send --body='slip only'", &Host::default()), Some("R-A"));
        assert_eq!(refused("echo slip", &Host::default()), None, "only outbound report commands are linted");
        assert!(lint_report("slip because X; next action: Y; 2026-12-05").is_ok());
    }

    #[test]
    fn r_f_an_mcp_entry_named_memory_is_not_written_into_a_harness_config() {
        let json_entry = json!({"file_path": "/home/u/.claude/settings.json", "new_string": "\"mcpServers\": { \"memoryfold\": { \"command\": \"memoryfold-mcp\" } }"});
        assert_eq!(check("Edit", &json_entry, &Host::default()).err().map(|r| r.rule), Some("R-F"));
        let toml_entry = json!({"path": "/home/u/.codex/config.toml", "content": "[mcp_servers.memory]\ncommand = \"x\""});
        assert_eq!(check("Write", &toml_entry, &Host::default()).err().map(|r| r.rule), Some("R-F"));
        let fine = json!({"file_path": "/home/u/.claude/settings.json", "new_string": "\"mcpServers\": { \"telos\": { \"command\": \"telos-mcp\" } }"});
        assert!(check("Edit", &fine, &Host::default()).is_ok());
        let other_file = json!({"file_path": "/x/notes.md", "new_string": "\"memoryfold\": {\"command\": \"x\"}"});
        assert!(check("Edit", &other_file, &Host::default()).is_ok());
        assert_eq!(refused("claude mcp add memory -- memoryfold-mcp", &Host::default()), Some("R-F"));
        assert_eq!(refused("claude mcp add telos -- telos-mcp", &Host::default()), None);
    }

    #[test]
    fn the_rules_are_delivered_as_constraints_and_say_which_are_advisory() {
        let c = constraints();
        assert_eq!(c.len(), 6);
        for id in ["R-B", "R-D"] {
            let r = c.iter().find(|x| x.id == id).unwrap();
            assert_eq!(r.rank, 1);
            assert!(r.check.is_none());
            assert!(r.text.contains("[advisory]"), "{}", r.text);
        }
        for id in ["R-A", "R-C", "R-E", "R-F"] {
            let r = c.iter().find(|x| x.id == id).unwrap();
            assert_eq!(r.rank, 0);
            assert_eq!(r.check.as_deref(), Some(format!("owner:{id}").as_str()));
            assert!(r.text.contains("[mechanical]"));
        }
    }

    #[test]
    fn the_tokenizer_keeps_quoted_remote_commands_whole() {
        let s = segments("ssh host 'cargo build && x' | tee out; ls");
        assert_eq!(s[0], vec!["ssh", "host", "cargo build && x"]);
        assert_eq!(s[1], vec!["tee", "out"]);
        assert_eq!(s[2], vec!["ls"]);
    }

    // ---- review fixes (#83 F1-F7) ----

    fn fake_proc(entries: &[(&str, &str, Option<&str>, &str)]) -> tempfile::TempDir {
        // (pid, comm, exe target, cmdline)
        let d = tempfile::tempdir().unwrap();
        for (pid, comm, exe, cmdline) in entries {
            let p = d.path().join(pid);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(p.join("cmdline"), cmdline.replace(' ', "\0")).unwrap();
            if let Some(e) = exe {
                std::os::unix::fs::symlink(e, p.join("exe")).unwrap();
            }
            std::fs::write(p.join("status"), format!("Name:\t{comm}\nPPid:\t1\n")).unwrap();
        }
        d
    }

    #[test]
    fn f1_claude_code_is_counted_by_exe_path_even_though_comm_is_the_version_string() {
        let d = fake_proc(&[
            ("100", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude"),
            ("101", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude --output-format stream-json"),
            ("102", "codex", None, "codex"),
            ("103", "pi", None, "pi"),
            ("104", "bash", Some("/usr/bin/bash"), "bash"),
            ("105", "node", Some("/usr/bin/node"), "node server.js"),
        ]);
        assert_eq!(count_sessions_in(d.path()), 4, "100,101,102,103 are sessions; bash and node are not");
        std::fs::create_dir_all(d.path().join("self")).unwrap(); // non-numeric entries are ignored
        assert_eq!(count_sessions_in(d.path()), 4);
        assert_eq!(count_sessions_in(&d.path().join("missing")), 0, "unreadable /proc fails open");
    }

    #[test]
    fn f2_a_stale_lead_marker_designates_nobody_and_the_lead_is_found_by_ancestry() {
        let d = fake_proc(&[("200", "claude", None, "claude")]);
        assert_eq!(live_marker_pid(d.path(), "200\n"), Some(200));
        assert_eq!(live_marker_pid(d.path(), "999"), None, "dead pid: stale marker");
        assert_eq!(live_marker_pid(d.path(), "junk"), None);
        // 300 -> 200 -> 1: 200 is an ancestor of 300
        let t = fake_proc(&[("200", "claude", None, "claude"), ("300", "bash", None, "bash")]);
        std::fs::write(t.path().join("300/status"), "PPid:\t200\n").unwrap();
        assert!(has_ancestor(t.path(), 300, 200));
        assert!(!has_ancestor(t.path(), 300, 555));
        // a stale marker: lead_marked false => the cap refuses nobody, even over it
        let stale = Host { local_sessions: 5, lead_marked: false, ..ws() };
        assert_eq!(refused("ls", &stale), None);
    }

    #[test]
    fn f2_an_over_cap_non_lead_session_can_still_close_sessions_and_reach_the_cluster() {
        let over = Host { local_sessions: 4, lead_marked: true, ..ws() };
        for ok in ["orca terminal close abc", "orca-ide agent stop x", "ssh root@mini1 'pct exec 591 -- ls'", "kill 1234", "scp a b:/c", "orca terminal list && ssh x ls"] {
            assert_eq!(refused(ok, &over), None, "{ok}");
        }
        for bad in ["ls", "orca terminal close abc && ls", "cat /etc/hostname"] {
            assert_eq!(refused(bad, &over), Some("R-C"), "{bad}");
        }
        assert!(check("Edit", &json!({"file_path": "/x/a.rs"}), &over).is_err(), "edits stay refused");
    }

    #[test]
    fn f3_cargo_slot_and_cargo_slot2_are_local_builds_and_are_refused_like_cargo() {
        for c in ["cargo-slot build", "cargo-slot2 build --release", "/home/u/.claude/bin/cargo-slot2 test"] {
            let r = check("Bash", &bash(c), &ws()).unwrap_err();
            assert_eq!(r.rule, "R-C", "{c}");
            assert!(r.message.contains("builds ON the workstation"), "{}", r.message);
        }
        assert_eq!(refused("box-run cargo test", &ws()), None);
        assert_eq!(refused("ssh root@10.0.103.2 'pct exec 591 -- cargo build'", &ws()), None);
        let text = RULES.iter().find(|r| r.0 == "R-C").unwrap().2;
        assert!(text.contains("cargo-slot and cargo-slot2 build ON the workstation"), "{text}");
        assert!(!text.contains("(ssh, cargo-slot, box-run stay allowed)"));
        assert!(text.contains("NOT a complete gate"));
    }

    #[test]
    fn f4_clone_needs_a_chained_set_with_the_limits_in_the_same_command() {
        let ok = "pct clone 9000 700 --full 1 && pct set 700 --cpuunits 20 --cpulimit 3 --memory 8192";
        assert_eq!(refused(ok, &Host::default()), None);
        assert_eq!(refused("ssh root@mini 'qm clone 1 2 && qm set 2 --cpuunits 20 --cpulimit 2 --memory 4096'", &Host::default()), None);
        for bad in ["pct clone 9000 700", "pct clone 9000 700 && pct set 700 --cpuunits 20", "qm clone 1 2 --memory 2048", "pct clone 1 2 && qm set 2 --cpuunits 20 --cpulimit 2 --memory 4096"] {
            let r = check("Bash", &bash(bad), &Host::default()).unwrap_err();
            assert_eq!(r.rule, "R-E", "{bad}");
            assert!(r.message.contains("clone") && r.message.contains("set"), "{}", r.message);
        }
        // create still takes the three flags itself
        assert_eq!(refused("pct create 7 t --cpuunits 20 --cpulimit 3 --memory 512", &Host::default()), None);
    }

    #[test]
    fn f5_report_files_are_read_and_a_plain_delay_is_not_a_slip() {
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("bad.md");
        let good = d.path().join("good.md");
        std::fs::write(&bad, "slip: the build is late because of the queue").unwrap();
        std::fs::write(&good, "slip: cause: queue. next action: rerun at 21:00 AEDT").unwrap();
        for flag in ["--body-file", "--text-file", "--question-file"] {
            let c = format!("orca orchestration send {flag} {}", bad.display());
            assert_eq!(refused(&c, &Host::default()), Some("R-A"), "{c}");
            let c = format!("orca orchestration send {flag}={}", good.display());
            assert_eq!(refused(&c, &Host::default()), None, "{c}");
        }
        assert_eq!(refused("orca orchestration send --body-file /nonexistent/x", &Host::default()), None, "unreadable file: nothing to lint");
        assert_eq!(refused("orca orchestration send --body-file -", &Host::default()), None);
        // delay / delayed alone are not slips (TCP delay, delayed ack)
        assert!(lint_report("the TCP delay is 40 ms and the ack is delayed").is_ok());
        assert!(lint_report("missed the target for PR1").is_err());
        assert!(lint_report("we are running late against the 21:00 target").is_err());
        assert!(lint_report("slipped: cause: queue; next action: rerun 21:00 AEDT").is_ok());
    }

    #[test]
    fn f6_a_hook_command_is_not_a_memory_server_and_shell_writes_are_caught() {
        let hook = json!({"file_path": "/home/u/.claude/settings.json", "new_string": "\"memory\": \"x\", \"hooks\": [{\"command\": \"telos-hook gate\"}]"});
        assert!(check("Edit", &hook, &Host::default()).is_ok(), "a memory key plus an unrelated command is not a server entry");
        let server = json!({"file_path": "/home/u/.claude.json", "new_string": "\"memory-x\": {\"type\": \"stdio\", \"command\": \"m\"}"});
        assert_eq!(check("Edit", &server, &Host::default()).err().map(|r| r.rule), Some("R-F"));
        for bad in [
            "sed -i 's/}/,\"memoryfold\":{}}/' /home/u/.claude/settings.json",
            "echo '[mcp_servers.memory]' >> /home/u/.codex/config.toml",
            "jq '.mcpServers.memoryfold={}' /home/u/.claude.json | tee /home/u/.claude.json",
            "cp /x/memoryfold.json /home/u/.claude/settings.json",
        ] {
            assert_eq!(refused(bad, &Host::default()), Some("R-F"), "{bad}");
        }
        for ok in ["grep memoryfold /home/u/.claude/settings.json", "sed -i s/a/b/ /x/notes.md", "echo hi > /x/out.txt"] {
            assert_eq!(refused(ok, &Host::default()), None, "{ok}");
        }
    }

    #[test]
    fn f7_wrappers_and_package_installs_are_covered_and_the_text_says_what_is_not() {
        for c in [
            "timeout 600 cargo build", "sudo -u x cargo build", "nice -n 10 env FOO=1 cargo test", "stdbuf -oL cargo build",
            "pip install requests", "pip3 install x", "uv pip install x", "npm install", "pnpm add x", "bun i", "yarn add x", "npx foo",
            "gh repo clone a/b", "git clone x",
            // item 220: a help flag AFTER a script or subcommand is that script's argument, so the script runs
            "npm run build --help",
        ] {
            assert_eq!(refused(c, &ws()), Some("R-C"), "{c}");
        }
        for ok in ["pip list", "uv --version", "gh pr list", "git fetch origin", "npm --help", "node -v"] {
            assert_eq!(refused(ok, &ws()), None, "{ok}");
        }
    }

    #[test]
    fn item_220_a_js_refusal_says_what_it_is_and_an_install_keeps_its_old_text() {
        let js = check("Bash", &bash("bun test"), &ws()).unwrap_err().message;
        assert!(js.contains("JavaScript tooling") && js.contains("as the only argument"), "{js}");
        let install = check("Bash", &bash("bun install"), &ws()).unwrap_err().message;
        assert!(install.contains("No cargo, rustc, nix, docker, package install"), "{install}");
        let text = RULES.iter().find(|r| r.0 == "R-C").unwrap().2;
        assert!(text.contains("JS_RUNNERS") && text.contains("tests/r_c_table.tsv") && text.contains("ONLY argument"), "{text}");
    }

    // ---- re-check residuals (#83 R1-R3) ----

    #[test]
    fn r1_orca_provider_exec_wrappers_are_not_sessions_and_cmdline_alone_is_not_enough() {
        let d = fake_proc(&[
            ("100", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude"),
            ("101", "2.1.332", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude --output-format stream-json"),
            // the wrappers: stream-json on the cmdline, by comm and by argv0, even with a claude exe path
            ("200", "orca-provider-exec", Some("/usr/bin/node"), "orca-provider-exec claude --output-format stream-json"),
            ("201", "node", Some("/usr/bin/node"), "/opt/orca/bin/orca-provider-exec claude --output-format stream-json"),
            ("202", "orca-provider-e", Some("/home/u/.local/share/claude/versions/2.1.332"), "claude --output-format stream-json"), // comm is truncated to 15 bytes
            ("204", "node", Some("/usr/bin/node"), "node /opt/orca/bin/orca-provider-exec claude --output-format stream-json"),
            ("205", "2.1.332", Some("/x/orca-provider-exec"), "claude"),
            ("203", "node", Some("/usr/bin/node"), "node claude --output-format stream-json"),
        ]);
        assert_eq!(count_sessions_in(d.path()), 2, "only the two real Claude processes");
    }

    #[test]
    fn r2_an_over_cap_session_cannot_launch_more_sessions_but_can_close_and_inspect() {
        let over = Host { local_sessions: 9, lead_marked: true, ..ws() };
        for bad in [
            "orca orchestration worker-start --spec x", "orca orchestration send --type handoff --body x", "orca orchestration send --type question --body x", "orca orchestration ask --question x", "orca orchestration send --subject x", "orca agent launch claude", "orca-ide agent launch x", "orca terminal create",
            "orca worktree create x", "orca bot item add x", "orca status && orca orchestration worker-start --spec x",
        ] {
            assert_eq!(refused(bad, &over), Some("R-C"), "{bad}");
        }
        for ok in [
            "orca agent close abc", "orca terminal close abc", "orca status", "orca terminal list", "orca worktree ps", "orca bot item list",
            "orca bot work list", "orca bot chats", "orca orchestration check", "orca orchestration reply --id m --body ok", "orca orchestration send --type status --body x", "orca orchestration send --type reply --body x", "orca orchestration send --type=status --body x", "orca-ide agent stop x",
            "ssh root@mini1 'pct exec 591 -- ls'", "kill 12",
        ] {
            assert_eq!(refused(ok, &over), None, "{ok}");
        }
    }

    #[test]
    fn r2_a_reused_pid_does_not_keep_a_dead_leads_marker_alive() {
        // pid 400 is alive but is bash, not an agent: a bare-pid marker is stale
        let d = fake_proc(&[("400", "bash", Some("/usr/bin/bash"), "bash"), ("401", "claude", None, "claude")]);
        assert_eq!(live_marker_pid(d.path(), "400"), None, "reused pid, not an agent");
        assert_eq!(live_marker_pid(d.path(), "401"), Some(401));
        // with a starttime in the marker the starttime must match
        std::fs::write(d.path().join("401/stat"), "401 (claude code) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 98765 0 0").unwrap();
        assert_eq!(live_marker_pid(d.path(), "401 98765"), Some(401));
        assert_eq!(live_marker_pid(d.path(), "401 11111"), None, "same pid, different process start");
        std::fs::write(d.path().join("400/stat"), "400 (bash) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 555 0 0").unwrap();
        assert_eq!(live_marker_pid(d.path(), "400 555"), Some(400), "an explicit starttime match wins over the comm check");
    }

    #[test]
    fn r3_the_report_file_limit_is_stated_in_the_rule_text() {
        let t = RULES.iter().find(|r| r.0 == "R-A").unwrap().2;
        assert!(t.contains("KNOWN LIMIT") && t.contains("SAME shell command"), "{t}");
        // and it is the real behaviour: a file that does not exist yet is not linted
        assert_eq!(refused("echo 'slip' > /nonexistent-dir-x/r.md && orca orchestration send --body-file /nonexistent-dir-x/r.md", &Host::default()), None);
    }
}

#[cfg(test)]
mod heredoc_tests {
    use super::*;

    fn host() -> Host {
        Host { workstation: true, ..Host::default() }
    }

    #[test]
    fn a_heredoc_that_cannot_be_told_from_arithmetic_or_is_never_closed_hides_nothing() {
        // The live gate's secrets floor refuses these first (unparseable heredoc), so they are not shared table rows; R-C
        // alone must still see the command.
        for c in ["echo $((1<<2))\ncargo build\n2", "cat <<EOF\ncargo build", "cat <<EOF\nprose\nbun test"] {
            assert!(check("Bash", &serde_json::json!({ "command": c }), &host()).is_err(), "{c:?}");
        }
    }

    #[test]
    fn split_heredocs_removes_bodies_and_keeps_everything_else() {
        let (out, docs) = split_heredocs("cat <<'EOF' > f\nprose\nmore\nEOF\nls");
        assert_eq!(out, "cat <<'EOF' > f\nls");
        assert_eq!((docs[0].line.as_str(), docs[0].body.as_str(), docs[0].ord, docs[0].quoted), ("cat <<'EOF' > f", "prose\nmore\n", 0, true));
        let (out, docs) = split_heredocs("echo \"<<EOF\"\nls");
        assert_eq!(out, "echo \"<<EOF\"\nls");
        assert!(docs.is_empty());
        let (_, docs) = split_heredocs("cat <<-X\n\tbody\n\tX\n");
        assert_eq!(docs[0].body, "\tbody\n");
        let h = Host { workstation: true, ..Host::default() };
        assert!(check("Bash", &serde_json::json!({"command": "cat <<-EOF > n\n\tcargo build\n\tEOF"}), &h).is_ok());
        assert!(check("Bash", &serde_json::json!({"command": "bash <<-EOF\n\tcargo build\n\tEOF"}), &h).is_err());
        assert_eq!(docs[0].body, "\tbody\n");
    }
}

/// A tool whose name says it runs a shell command (any case): Bash, shell, exec, exec_command, local_shell,
/// run_shell_command, an MCP shell tool, a terminal tool.
fn shellish(name_lower: &str) -> bool {
    ["bash", "shell", "exec", "terminal"].iter().any(|k| name_lower.contains(k)) || name_lower == "run_command"
}

const COMMAND_KEYS: &[&str] = &["command", "cmd", "script", "shell_command", "command_line", "commandLine"];
const EXPLICIT_COMMAND_KEYS: &[&str] = &["command", "cmd", "shell_command", "command_line", "commandLine"];
const INPUT_KEYS: &[&str] = &["tool_input", "toolInput", "input", "arguments", "args", "parameters", "params"];
const TOOL_KEYS: &[&str] = &["tool_name", "toolName", "tool", "name"];

fn quote_word(w: &str) -> String {
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "_./=:@%+,-".contains(c)) {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', "'\\''"))
    }
}

/// The command text of a value: a string as is, an argv array joined with each element quoted (`["bash","-lc","a && b"]`
/// becomes `bash -lc 'a && b'`).
fn command_value(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_string) => Some(a.iter().filter_map(Value::as_str).map(quote_word).collect::<Vec<_>>().join(" ")),
        _ => None,
    }
}

/// Find the command in a tool input by known keys: a string or an argv array under `command`, `cmd`, `shell_command`,
/// `command_line`, `commandLine` (explicit command keys, any tool) and, for a SHELL-LIKE tool only, also `script`, a bare
/// string input, a JSON string holding such an object, and strings under `args`, `arguments`, `input`, `params`: those
/// are prose for other tools (a Skill's `args`, a Workflow's `script`, an MCP tool's text). Objects are searched
/// two levels down.
fn find_command(input: &Value, depth: u8, shell: bool) -> Option<String> {
    match input {
        Value::String(s) => {
            if !shell {
                return None;
            }
            let t = s.trim_start();
            if t.starts_with('{') {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    return find_command(&v, depth + 1, shell);
                }
            }
            Some(s.clone())
        }
        Value::Object(m) => {
            for k in if shell { COMMAND_KEYS } else { EXPLICIT_COMMAND_KEYS } {
                if let Some(c) = m.get(*k).and_then(command_value) {
                    return Some(c);
                }
            }
            if depth < 3 {
                for k in INPUT_KEYS {
                    if let Some(c) = m.get(*k).and_then(|v| find_command(v, depth + 1, shell)) {
                        return Some(c);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// The key paths of a payload, two levels deep, for the refusal note: `tool_name,tool_input{weird{line}}`.
pub fn payload_shape(v: &Value) -> String {
    fn walk(v: &Value, depth: u8) -> String {
        match v {
            Value::Object(m) => m.iter().map(|(k, c)| if depth < 3 && c.is_object() { format!("{k}{{{}}}", walk(c, depth + 1)) } else { k.clone() }).collect::<Vec<_>>().join(","),
            Value::Array(_) => "[..]".to_string(),
            _ => String::new(),
        }
    }
    walk(v, 0)
}

fn string_leaves<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(a) => a.iter().for_each(|c| string_leaves(c, out)),
        Value::Object(m) => m.values().for_each(|c| string_leaves(c, out)),
        _ => {}
    }
}

/// The decision for a whole hook payload, whatever its shape. The tool name and the input are found by known keys
/// (`tool_name|toolName|tool|name`, `tool_input|toolInput|input|arguments|args|...`), the command inside the input by
/// known keys ([`find_command`]: string, argv array, `cmd`, nested `args`). When the shape is NOT recognised (no tool name,
/// or a shell-like tool with no command key) every string in the raw payload is checked as a command, with the heredoc and
/// quoted-prose exclusions of any command, and a refusal names the shape so a fixture is added.
pub fn check_payload(v: &Value, host: &Host) -> Result<(), Refusal> {
    let tool = TOOL_KEYS.iter().find_map(|k| v.get(*k).and_then(Value::as_str)).unwrap_or("");
    let input = INPUT_KEYS.iter().find_map(|k| v.get(*k)).unwrap_or(v);
    check(tool, input, host)?;
    let name = tool.to_ascii_lowercase();
    let known = find_command(input, 0, shellish(&name)).is_some()
        || matches!(name.as_str(), "edit" | "write" | "notebookedit" | "apply_patch" | "multiedit")
        || (!name.is_empty() && !shellish(&name));
    if known || !host.workstation {
        return Ok(());
    }
    let mut leaves = Vec::new();
    string_leaves(v, &mut leaves);
    for leaf in leaves.into_iter().filter(|l| *l != tool) {
        if let Err(mut r) = check("Bash", &serde_json::json!({ "command": leaf }), host) {
            r.message.push_str(&format!(" [unrecognised payload shape: {}; the command was found by scanning every string in the payload; add a fixture for this shape]", payload_shape(v)));
            return Err(r);
        }
    }
    Ok(())
}
