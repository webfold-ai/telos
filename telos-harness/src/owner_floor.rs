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
//! * R-C workstation        mechanical: local cargo/rustc/nix/docker/downloads on the workstation; over-cap local
//!                          sessions (tools only, the lead is exempt); running a memory sidecar directly
//! * R-D decide             advisory
//! * R-E CT/VM limits       mechanical: `pct|qm create|clone` without --cpuunits, --cpulimit and --memory
//! * R-F no memory stores   mechanical for writing an MCP server entry named memory*; the rest is advisory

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
    ("R-A", Enforcement::Mechanical, "Reporting: every undelivered part of a plan is stated with action, owner and an absolute-clock estimate; a slip is posted with its cause, next action and an absolute time BEFORE the target passes. Outbound reports that mention a slip without all three are refused. Reading status from the instruments before reporting is advisory."),
    ("R-B", Enforcement::Advisory, "No idle: a worker idle on an open task is woken, or its stall is named, in the same cycle. ADVISORY: no hook can observe idleness."),
    ("R-C", Enforcement::Mechanical, "Workstation protection: no cargo, rustc, nix, docker, vendor, fetch, clone or download runs on the workstation; builds run on the cluster (ssh, cargo-slot, box-run stay allowed). Local agent sessions are capped (TELOS_LOCAL_SESSION_CAP, default 1: the lead); tools in an over-cap session are refused. MCP sidecars are thin bindings and are never run directly to probe them."),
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

/// What the rules need to know about the machine and the session. Injected so tests are deterministic.
#[derive(Clone, Debug, Default)]
pub struct Host {
    /// This machine is the owner's workstation (R-C applies).
    pub workstation: bool,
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
    /// From the environment: `TELOS_WORKSTATION=1` (or the hostname listed in `TELOS_WORKSTATION_HOSTS`),
    /// `TELOS_LOCAL_SESSION_CAP`, `TELOS_LEAD_SESSION=1` (this session is the lead) and the marker file
    /// `$HOME/.local/state/telos/lead-session` (its existence says a lead is designated).
    pub fn from_env() -> Host {
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        let listed = env("TELOS_WORKSTATION_HOSTS")
            .map(|l| l.split(',').any(|h| h.trim() == hostname.trim()))
            .unwrap_or(false);
        let marker = env("HOME")
            .map(|h| std::path::Path::new(&h).join(".local/state/telos/lead-session").exists())
            .unwrap_or(false);
        let is_lead = env("TELOS_LEAD_SESSION").map(|v| v == "1").unwrap_or(false);
        Host {
            workstation: env("TELOS_WORKSTATION").map(|v| v == "1").unwrap_or(false) || listed,
            local_sessions: count_local_sessions(),
            session_cap: env("TELOS_LOCAL_SESSION_CAP").and_then(|v| v.parse().ok()).unwrap_or(0),
            is_lead,
            lead_marked: marker || is_lead,
        }
    }
}

/// Live local agent sessions: processes whose command name is a known agent CLI. Unreadable /proc counts as 0 (fail open
/// for the cap only; every other rule is unaffected).
fn count_local_sessions() -> usize {
    let Ok(dir) = std::fs::read_dir("/proc") else { return 0 };
    dir.flatten()
        .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        .filter(|e| {
            std::fs::read_to_string(e.path().join("comm"))
                .map(|c| matches!(c.trim(), "claude" | "codex" | "pi" | "opencode"))
                .unwrap_or(false)
        })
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
    let mut out: Vec<Vec<String>> = Vec::new();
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
                    if have {
                        words.push(std::mem::take(&mut cur));
                        have = false;
                    }
                    if !words.is_empty() {
                        out.push(std::mem::take(&mut words));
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
        out.push(words);
    }
    out
}

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The command word of a segment, past env assignments and transparent wrappers; plus the words after it.
fn command_of(words: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        let is_assign = w.contains('=') && !w.starts_with('-') && w.split('=').next().map(|k| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).unwrap_or(false);
        if is_assign || matches!(base(w), "env" | "nice" | "time" | "command" | "exec" | "nohup" | "ionice") {
            i += 1;
            // `nice -n 10`, `ionice -c 3`: skip a dash option and its number
            while i < words.len() && words[i].starts_with('-') {
                i += 1;
                if i < words.len() && words[i].chars().all(|c| c.is_ascii_digit()) {
                    i += 1;
                }
            }
            continue;
        }
        return Some((base(w), &words[i + 1..]));
    }
    None
}

/// Commands that may run locally even though their name looks like a build tool.
const CLUSTER_TOOLS: &[&str] = &["ssh", "scp", "rsync", "cargo-slot", "box-run", "lane-status", "orca", "gh", "git", "pct", "qm"];

fn workstation_refusal(cmd: &str, args: &[String]) -> Option<String> {
    let name = cmd;
    if CLUSTER_TOOLS.contains(&name) && !(name == "git" && args.first().map(String::as_str) == Some("clone")) {
        return None;
    }
    let refused = match name {
        "cargo" | "rustc" | "rustup" | "nix" | "nix-build" | "nix-shell" | "nix-env" | "docker" | "podman" | "docker-compose" | "wget" => true,
        "git" => true, // only `git clone` reaches here
        "curl" => args.iter().any(|a| matches!(a.as_str(), "-o" | "-O" | "--output" | "--remote-name") || a.starts_with("-o") && a.len() > 2),
        n if n.starts_with("cargo-") => true,
        _ => false,
    };
    refused.then(|| format!("`{name}` is not run on the workstation: run it on the cluster (ssh to the build box or CT, cargo-slot, box-run). No cargo, rustc, nix, docker, vendor, fetch, clone or download here."))
}

/// R-E: the whole command text is scanned, quotes included, because `ssh mini 'pct create ...'` still creates a CT.
fn limits_refusal(command: &str) -> Option<String> {
    let lower = command.to_ascii_lowercase();
    let creates = ["pct create", "qm create", "pct clone", "qm clone"].iter().any(|p| lower.contains(p));
    if !creates {
        return None;
    }
    let missing: Vec<&str> = ["--cpuunits", "--cpulimit", "--memory"]
        .into_iter()
        .filter(|f| !flag_has_number(&lower, f))
        .collect();
    (!missing.is_empty()).then(|| format!("a CT/VM is created without {}: pass --cpuunits (20 for build workloads), --cpulimit and --memory with numbers.", missing.join(", ")))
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

/// R-A: a report that mentions a slip must carry a cause, a next action and an absolute time.
pub fn lint_report(text: &str) -> Result<(), String> {
    let words = word_set(text);
    let slip = words.iter().any(|w| matches!(w.as_str(), "slip" | "slips" | "slipped" | "slipping" | "delayed" | "delay" | "missed"));
    if !slip {
        return Ok(());
    }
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

/// The text flags whose value is a report.
const REPORT_FLAGS: &[&str] = &["--body", "--text", "--question", "--subject"];

fn report_texts(words: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if let Some(v) = REPORT_FLAGS.iter().find_map(|f| w.strip_prefix(&format!("{f}="))) {
            out.push(v);
        } else if REPORT_FLAGS.contains(&w.as_str()) {
            if let Some(v) = words.get(i + 1) {
                out.push(v.as_str());
            }
        }
    }
    out
}

fn is_report_command(cmd: &str, args: &[String]) -> bool {
    cmd == "orca" && matches!(args.first().map(String::as_str), Some("orchestration") | Some("bot"))
}

/// R-F: an MCP server entry named memory* in a harness config, as JSON key or TOML table.
fn memory_server_entry(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("[mcp_servers.memory") {
        return true;
    }
    let b = lower.as_bytes();
    let mut i = 0;
    while let Some(p) = lower[i..].find("\"memory") {
        let start = i + p + 1;
        if let Some(q) = lower[start..].find('"') {
            let after = lower[start + q + 1..].trim_start();
            if after.starts_with(':') && lower.contains("\"command\"") | lower.contains("\"url\"") | lower.contains("mcpservers") {
                return true;
            }
            i = start + q + 1;
        } else {
            break;
        }
        if i >= b.len() {
            break;
        }
    }
    false
}

fn is_mcp_config_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with("settings.json") || p.ends_with("settings.local.json") || p.ends_with(".mcp.json") || p.ends_with("mcp.json") || p.ends_with("config.toml") || p.ends_with(".claude.json") || p.ends_with("mcp_config.json")
}

/// The decision for one tool call. `tool` is the runtime's tool name (any case), `input` its arguments.
pub fn check(tool: &str, input: &Value, host: &Host) -> Result<(), Refusal> {
    let name = tool.to_ascii_lowercase();
    let is_shell = matches!(name.as_str(), "bash" | "shell" | "exec");
    let is_edit = matches!(name.as_str(), "edit" | "write" | "notebookedit" | "apply_patch" | "multiedit");

    // R-C session cap: tools only. The lead is exempt, and with no lead designated the cap refuses nobody.
    if host.workstation && (is_shell || is_edit) {
        let cap = if host.session_cap == 0 { 1 } else { host.session_cap };
        if host.lead_marked && !host.is_lead && host.local_sessions > cap {
            return Err(Refusal::new("R-C", format!("{} local agent sessions are running and the cap is {cap}; this session is not the lead, so its tools are refused. Close a session or run the work in a cluster VM.", host.local_sessions)));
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

    if !is_shell {
        return Ok(());
    }
    let command = input.get("command").and_then(Value::as_str).unwrap_or("");
    if command.trim().is_empty() {
        return Ok(());
    }
    if let Some(m) = limits_refusal(command) {
        return Err(Refusal::new("R-E", m));
    }
    check_command(command, host, 0)
}

fn check_command(command: &str, host: &Host, depth: u8) -> Result<(), Refusal> {
    for words in segments(command) {
        let Some((cmd, args)) = command_of(&words) else { continue };
        if matches!(cmd, "memoryfold_mcp" | "memoryfold-mcp") {
            return Err(Refusal::new("R-C", "an MCP sidecar is a thin binding and is never run directly to probe it (memoryfold-mcp replays its whole log into RAM)."));
        }
        if matches!(cmd, "claude" | "codex") && args.windows(2).any(|w| w[0] == "mcp" && w[1] == "add") && args.iter().any(|a| a.to_ascii_lowercase().starts_with("memory")) {
            return Err(Refusal::new("R-F", "no separate memory stores: an MCP server named memory* is not added to a harness."));
        }
        if is_report_command(cmd, args) {
            for t in report_texts(args) {
                if let Err(m) = lint_report(t) {
                    return Err(Refusal::new("R-A", m));
                }
            }
        }
        if host.workstation {
            if let Some(m) = workstation_refusal(cmd, args) {
                return Err(Refusal::new("R-C", m));
            }
            // `sh -c "cargo build"` is still a local cargo.
            if depth < 2 && matches!(cmd, "sh" | "bash" | "zsh") {
                if let Some(i) = args.iter().position(|a| a == "-c") {
                    if let Some(inner) = args.get(i + 1) {
                        check_command(inner, host, depth + 1)?;
                    }
                }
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
        Host { workstation: true, local_sessions: 1, session_cap: 0, is_lead: false, lead_marked: false }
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
            "ssh root@10.0.103.2 'pct exec 591 -- cargo build --release'", "cargo-slot build", "box-run cargo test", "lane-status x",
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
}
