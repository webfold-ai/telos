//! publish-gate: the checks a repository must pass before it is made public.
//!
//! Every subcommand prints rule, file and line only. It never prints the text that matched, so a
//! report can be pasted anywhere without leaking what it found.
//!
//!   publish-gate secrets  <repo> [--history]   credential-shaped strings, in the tree or in every commit
//!   publish-gate hosts    <repo>               hosted-service hostnames in shipped source (default endpoints)
//!   publish-gate hygiene  <repo>               private paths/IPs, internal names, process files, build output
//!   publish-gate offline  -- <cmd> [args...]   run a command with no network (user+net namespace)
//!   publish-gate noconnect -- <cmd> [args...]  run a command under strace and fail on any connect() to a non-loopback address
//!   publish-gate peek <repo> [<rev>@]<path>:<line>   one line with every long token cut to four characters
//!
//! Configuration lives in `<repo>/.publish-gate/`:
//!   hosts.deny      one hostname suffix per line (`example.com` also matches `a.example.com`)
//!   hosts.allow     `path-prefix  reason`  : paths where a denied host is expected and explained
//!   hygiene.deny    `name = regex`  (matches file contents)   or   `path:name = regex`  (matches file paths)
//!   hygiene.allow   `name:path-prefix  reason`
//!   secrets.allow   `path-prefix  reason`  : test fixtures and rule files that contain secret-shaped strings
//! A line starting with `#` is a comment. An allow entry without a reason is rejected.

use regex::Regex;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const MAX_FILE: u64 = 8 * 1024 * 1024;
const MAX_LINE: usize = 20_000;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("secrets") if args.len() >= 2 => secrets(Path::new(&args[1]), args.iter().any(|a| a == "--history")),
        Some("hosts") if args.len() == 2 => hosts(Path::new(&args[1])),
        Some("hygiene") if args.len() == 2 => hygiene(Path::new(&args[1])),
        Some("offline") => offline(&args[1..]),
        Some("noconnect") => noconnect(&args[1..]),
        Some("peek") if args.len() == 3 => peek(Path::new(&args[1]), &args[2]),
        _ => {
            eprintln!("usage: publish-gate secrets <repo> [--history] | hosts <repo> | hygiene <repo> | offline -- <cmd> [args]");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(0) => ExitCode::SUCCESS,
        Ok(n) => {
            eprintln!("publish-gate: {n} finding(s)");
            ExitCode::from(1)
        }
        Err(e) => {
            eprintln!("publish-gate: error: {e}");
            ExitCode::from(2)
        }
    }
}

// ---------------------------------------------------------------- shared

fn tracked(repo: &Path) -> Result<Vec<String>, String> {
    let out = Command::new("git").arg("-C").arg(repo).args(["ls-files", "-z"]).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("git ls-files failed".into());
    }
    Ok(out.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect())
}

fn read_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn config(repo: &Path, name: &str) -> Result<Vec<String>, String> {
    let p = repo.join(".publish-gate").join(name);
    match std::fs::read_to_string(&p) {
        Ok(s) => Ok(s.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()),
        Err(_) => Ok(vec![]),
    }
}

/// `key  reason` entries. The reason is mandatory: an exemption nobody can explain is a hole.
fn allow(repo: &Path, name: &str) -> Result<Vec<String>, String> {
    let mut v = vec![];
    for l in config(repo, name)? {
        let mut it = l.splitn(2, char::is_whitespace);
        let key = it.next().unwrap_or("").to_string();
        let reason = it.next().unwrap_or("").trim();
        if reason.len() < 8 {
            return Err(format!(".publish-gate/{name}: entry `{key}` has no reason"));
        }
        v.push(key);
    }
    Ok(v)
}

fn allowed(list: &[String], key: &str) -> bool {
    list.iter().any(|p| key.starts_with(p.as_str()))
}

fn shipped_source(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("");
    if !matches!(ext, "rs" | "ts" | "tsx" | "js" | "mjs" | "toml" | "sh" | "json" | "yml" | "yaml" | "py" | "nix") {
        return false;
    }
    let skip = ["/tests/", "/test/", "/fixtures/", "/node_modules/", "/vendor/", "/examples/", "/testdata/"];
    let wrapped = format!("/{path}");
    !skip.iter().any(|s| wrapped.contains(s))
        && !path.ends_with("package-lock.json")
        && !path.ends_with(".min.js")
        && !path.starts_with("vendor/")
        && !path.starts_with("tests/")
        && !path.ends_with("_tests.rs")
        && !path.ends_with("/tests.rs")
}

// ---------------------------------------------------------------- secrets

fn secret_rules() -> Vec<(&'static str, Regex)> {
    let r = |n, p: &str| (n, Regex::new(p).expect("rule compiles"));
    vec![
        r("private-key", r"-----BEGIN (?:RSA |EC |OPENSSH |DSA |PGP |ENCRYPTED )?PRIVATE KEY-----"),
        r("aws-access-key", r"\bAKIA[0-9A-Z]{16}\b"),
        r("github-token", r"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,})\b"),
        r("slack-token", r"\bxox[baprs]-[0-9A-Za-z-]{10,}"),
        r("llm-api-key", r"\b(?:sk-ant-|sk-proj-|sk-or-v1-)[A-Za-z0-9_-]{20,}|\bsk-[A-Za-z0-9]{40,}\b"),
        r("google-api-key", r"\bAIza[0-9A-Za-z_-]{35}\b"),
        r("jwt", r"\beyJ[A-Za-z0-9_-]{15,}\.eyJ[A-Za-z0-9_-]{15,}\.[A-Za-z0-9_-]{10,}"),
        r(
            "credential-assignment",
            r#"(?i)\b(?:password|passwd|secret|api[_-]?key|access[_-]?token|auth[_-]?token)\b["']?\s*[:=]\s*["'][A-Za-z0-9+/_=.-]{20,}["']"#,
        ),
        r("url-with-credentials", r"https?://[^/\s:@]+:[^/\s:@]{3,}@[A-Za-z0-9.-]+"),
    ]
}

fn secrets(repo: &Path, history: bool) -> Result<usize, String> {
    let rules = secret_rules();
    let allow = allow(repo, "secrets.allow")?;
    let mut findings = 0usize;
    let mut exempt = 0usize;
    if !history {
        for path in tracked(repo)? {
            let Some(text) = read_text(&repo.join(&path)) else { continue };
            for (i, line) in text.lines().enumerate() {
                if line.len() > MAX_LINE {
                    continue;
                }
                for (name, re) in &rules {
                    if re.is_match(line) {
                        if allowed(&allow, &path) {
                            exempt += 1;
                        } else {
                            findings += 1;
                            println!("{name} {path}:{}", i + 1);
                        }
                    }
                }
            }
        }
        println!("secrets(tree): {findings} finding(s), {exempt} in allow-listed paths");
        return Ok(findings);
    }
    // History: every added line in every commit on every ref. One row per (rule, path): first commit and commit count.
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["log", "--all", "--no-color", "--no-ext-diff", "--reverse", "-p", "--format=@@COMMIT %H"])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let rd = BufReader::new(child.stdout.take().ok_or("no stdout")?);
    let (mut commit, mut path) = (String::new(), String::new());
    let mut new_line = 0usize;
    let mut rows: BTreeMap<(String, String), (String, usize, usize)> = BTreeMap::new();
    let mut seen_in_commit: std::collections::HashSet<(String, String, String)> = Default::default();
    let hunk = Regex::new(r"^@@ -\d+(?:,\d+)? \+(\d+)").unwrap();
    for raw in rd.split(b'\n') {
        let raw = raw.map_err(|e| e.to_string())?;
        let line = String::from_utf8_lossy(&raw);
        if let Some(h) = line.strip_prefix("@@COMMIT ") {
            commit = h.trim().to_string();
            continue;
        }
        if let Some(p) = line.strip_prefix("+++ b/") {
            path = p.to_string();
            continue;
        }
        if line.starts_with("--- ") || line.starts_with("diff --git") || line.starts_with("+++ ") {
            continue;
        }
        if let Some(c) = hunk.captures(&line) {
            new_line = c[1].parse().unwrap_or(1);
            continue;
        }
        let Some(first) = line.chars().next() else { continue };
        match first {
            '+' => {
                let body = &line[1..];
                if body.len() <= MAX_LINE {
                    for (name, re) in &rules {
                        if re.is_match(body) {
                            let key = (name.to_string(), path.clone());
                            if seen_in_commit.insert((name.to_string(), path.clone(), commit.clone())) {
                                let e = rows.entry(key).or_insert((commit.clone(), new_line, 0));
                                e.2 += 1;
                            }
                        }
                    }
                }
                new_line += 1;
            }
            ' ' => new_line += 1,
            _ => {}
        }
    }
    let _ = child.wait();
    let (mut live, mut ex) = (0usize, 0usize);
    for ((name, p), (c, ln, n)) in &rows {
        if allowed(&allow, p) {
            ex += 1;
        } else {
            live += 1;
            println!("{name} {p} first={} line={ln} commits={n}", &c[..c.len().min(8)]);
        }
    }
    println!("secrets(history): {live} (rule,path) pair(s) outside allow-list, {ex} inside");
    findings += live;
    Ok(findings)
}

// ---------------------------------------------------------------- hosts

fn hosts(repo: &Path) -> Result<usize, String> {
    let deny = config(repo, "hosts.deny")?;
    if deny.is_empty() {
        return Err("no .publish-gate/hosts.deny: refusing to pass vacuously".into());
    }
    let allow = allow(repo, "hosts.allow")?;
    let url = Regex::new(r"(?i)\b[a-z][a-z0-9+.-]*://(?:[^/\s@]*@)?([a-z0-9][a-z0-9.-]*[a-z0-9])").unwrap();
    let mut findings = 0;
    let mut exempt = 0;
    for path in tracked(repo)? {
        if !shipped_source(&path) {
            continue;
        }
        let Some(text) = read_text(&repo.join(&path)) else { continue };
        for (i, line) in text.lines().enumerate() {
            if line.len() > MAX_LINE {
                continue;
            }
            for c in url.captures_iter(line) {
                let h = c[1].to_ascii_lowercase();
                if deny.iter().any(|d| h == *d || h.ends_with(&format!(".{d}"))) {
                    if allowed(&allow, &path) {
                        exempt += 1;
                    } else {
                        findings += 1;
                        println!("hosted-default {path}:{} host={h}", i + 1);
                    }
                }
            }
        }
    }
    println!("hosts: {findings} finding(s), {exempt} in allow-listed paths, deny-list of {} suffix(es)", deny.len());
    Ok(findings)
}

// ---------------------------------------------------------------- hygiene

fn hygiene(repo: &Path) -> Result<usize, String> {
    let rules = config(repo, "hygiene.deny")?;
    if rules.is_empty() {
        return Err("no .publish-gate/hygiene.deny: refusing to pass vacuously".into());
    }
    let allow = allow(repo, "hygiene.allow")?;
    let mut content: Vec<(String, Regex)> = vec![];
    let mut paths: Vec<(String, Regex)> = vec![];
    for r in rules {
        let (lhs, rhs) = r.split_once('=').ok_or_else(|| format!("hygiene.deny: no `=` in `{r}`"))?;
        let re = Regex::new(rhs.trim()).map_err(|e| format!("hygiene.deny `{lhs}`: {e}"))?;
        match lhs.trim().strip_prefix("path:") {
            Some(n) => paths.push((n.to_string(), re)),
            None => content.push((lhs.trim().to_string(), re)),
        }
    }
    let mut findings = 0;
    let mut exempt = 0;
    for path in tracked(repo)? {
        // The gate's own configuration names the patterns it forbids; it must not flag itself.
        if path.starts_with(".publish-gate/") {
            continue;
        }
        for (n, re) in &paths {
            if re.is_match(&path) {
                if allowed(&allow, &format!("{n}:{path}")) {
                    exempt += 1;
                } else {
                    findings += 1;
                    println!("{n} {path}");
                }
            }
        }
        let Some(text) = read_text(&repo.join(&path)) else { continue };
        for (i, line) in text.lines().enumerate() {
            if line.len() > MAX_LINE {
                continue;
            }
            for (n, re) in &content {
                if re.is_match(line) {
                    if allowed(&allow, &format!("{n}:{path}")) {
                        exempt += 1;
                    } else {
                        findings += 1;
                        println!("{n} {path}:{}", i + 1);
                    }
                }
            }
        }
    }
    println!("hygiene: {findings} finding(s), {exempt} allow-listed");
    Ok(findings)
}

// ---------------------------------------------------------------- peek

/// `peek <repo> <path>:<line>`: show the line with every run of 8+ token characters cut to its first four, so a
/// finding can be classified (fixture, placeholder, real) without the value ever being printed.
fn peek(repo: &Path, loc: &str) -> Result<usize, String> {
    // `<rev>@<path>:<line>` reads that path as of a commit (history findings print `first=<rev>`).
    let (rev, loc) = match loc.split_once('@') {
        Some((r, rest)) => (Some(r), rest),
        None => (None, loc),
    };
    let (path, line) = loc.rsplit_once(':').ok_or("peek: expected path:line")?;
    let n: usize = line.parse().map_err(|_| "peek: bad line number")?;
    let text = match rev {
        None => read_text(&repo.join(path)),
        Some(r) => {
            let o = Command::new("git").arg("-C").arg(repo).arg("show").arg(format!("{r}:{path}")).output().map_err(|e| e.to_string())?;
            if o.status.success() && !o.stdout[..o.stdout.len().min(8192)].contains(&0) {
                Some(String::from_utf8_lossy(&o.stdout).into_owned())
            } else {
                None
            }
        }
    }
    .ok_or("peek: unreadable or binary")?;
    let l = text.lines().nth(n.saturating_sub(1)).ok_or("peek: line out of range")?;
    let mask = Regex::new(r"([A-Za-z0-9_+/=.-]{4})[A-Za-z0-9_+/=.-]{4,}").unwrap();
    let shown: String = mask.replace_all(l, "$1…").chars().take(200).collect();
    println!("{path}:{n}: {shown}");
    Ok(0)
}

// ---------------------------------------------------------------- noconnect

/// Addresses `connect()` was called with that are neither loopback nor a unix socket. Input is `strace -f -e trace=connect` output.
fn foreign_connects(trace: &str) -> Vec<String> {
    let v4 = Regex::new(r#"sa_family=AF_INET, sin_port=htons\((\d+)\), sin_addr=inet_addr\("([0-9.]+)"\)"#).unwrap();
    let v6 = Regex::new(r#"sa_family=AF_INET6, sin6_port=htons\((\d+)\), sin6_flowinfo=[^,]*, inet_pton\(AF_INET6, "([0-9a-fA-F:.]+)""#).unwrap();
    let mut out = vec![];
    for line in trace.lines().filter(|l| l.contains("connect(")) {
        for c in v4.captures_iter(line) {
            if !c[2].starts_with("127.") && &c[2] != "0.0.0.0" {
                out.push(format!("{}:{}", &c[2], &c[1]));
            }
        }
        for c in v6.captures_iter(line) {
            if &c[2] != "::1" && &c[2] != "::" {
                out.push(format!("[{}]:{}", &c[2], &c[1]));
            }
        }
    }
    out
}

/// Runs the command under `strace -f -e trace=connect` and fails if it tried to reach any non-loopback IP.
/// Fails closed when strace is missing. DNS through a loopback stub resolver is not visible to this check, so it is
/// complementary to `hosts` (static) and `offline` (no route at all), not a replacement.
fn noconnect(rest: &[String]) -> Result<usize, String> {
    let cmd: Vec<&String> = rest.iter().skip_while(|a| a.as_str() == "--").collect();
    let first = cmd.first().ok_or("noconnect: no command")?;
    let log = std::env::current_dir().map_err(|e| e.to_string())?.join(format!(".publish-gate-trace-{}.log", std::process::id()));
    let status = Command::new("strace")
        .args(["-f", "-qq", "-e", "trace=connect", "-o"])
        .arg(&log)
        .arg("--")
        .args(cmd.iter().map(|s| s.as_str()))
        .status()
        .map_err(|e| format!("noconnect: cannot run strace ({e}); not running the command"))?;
    let trace = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let foreign = foreign_connects(&trace);
    let total = trace.lines().filter(|l| l.contains("connect(")).count();
    for f in &foreign {
        println!("outbound-connect {f}");
    }
    println!("noconnect: `{first}` exit={status}; {total} connect() call(s), {} to non-loopback addresses", foreign.len());
    if !status.success() {
        return Err(format!("noconnect: `{first}` itself failed ({status}); the result would be vacuous"));
    }
    Ok(foreign.len())
}

// ---------------------------------------------------------------- offline

/// Run a command inside a fresh user+network namespace: only a loopback device that is down, so any
/// outbound connection attempt fails. Fails closed if namespaces are unavailable, so it can never pass vacuously.
fn offline(rest: &[String]) -> Result<usize, String> {
    let cmd: Vec<&String> = rest.iter().skip_while(|a| a.as_str() == "--").collect();
    let first = cmd.first().ok_or("offline: no command")?;
    let probe = Command::new("unshare").args(["-rn", "sh", "-c", "[ \"$(ls /sys/class/net | tr -d '\\n')\" = lo ] || [ -z \"$(ls /sys/class/net)\" ]"]).status();
    match probe {
        Ok(s) if s.success() => {}
        _ => return Err("offline: cannot create a network namespace here (unshare -rn failed); not running the command".into()),
    }
    let status = Command::new("unshare").args(["-rn", "--"]).args(cmd.iter().map(|s| s.as_str())).status().map_err(|e| format!("{first}: {e}"))?;
    if status.success() {
        println!("offline: `{first}` exited 0 with no network");
        Ok(0)
    } else {
        println!("offline: `{first}` failed with no network ({status})");
        Ok(1)
    }
}

#[allow(dead_code)]
fn _unused(_: PathBuf) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_with(files: &[(&str, &str)], cfg: &[(&str, &str)]) -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::current_dir().unwrap().join("target").join(format!("pg-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".publish-gate")).unwrap();
        for (p, c) in files {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, c).unwrap();
        }
        for (p, c) in cfg {
            std::fs::write(dir.join(".publish-gate").join(p), c).unwrap();
        }
        let g = |a: &[&str]| assert!(Command::new("git").arg("-C").arg(&dir).args(a).output().unwrap().status.success());
        g(&["init", "-q"]);
        g(&["-c", "user.email=t@t", "-c", "user.name=t", "add", "-A"]);
        g(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "x"]);
        dir
    }

    #[test]
    fn host_gate_flags_hosted_default_and_honours_allow_with_reason() {
        let files = [("src/a.rs", "const U: &str = \"https://edge.zeron.sh\";\n"), ("edge/b.ts", "fetch('https://api.workos.com/x')\n")];
        let r = repo_with(&files, &[("hosts.deny", "zeron.sh\nworkos.com\n")]);
        assert_eq!(hosts(&r).unwrap(), 2);
        let r = repo_with(&files, &[("hosts.deny", "zeron.sh\nworkos.com\n"), ("hosts.allow", "src/ default is replaced by an opt-in\nedge/ separate hosted service source\n")]);
        assert_eq!(hosts(&r).unwrap(), 0);
    }

    #[test]
    fn host_gate_refuses_empty_deny_list_and_reasonless_allow() {
        let r = repo_with(&[("src/a.rs", "x\n")], &[]);
        assert!(hosts(&r).is_err());
        let r = repo_with(&[("src/a.rs", "x\n")], &[("hosts.deny", "a.com\n"), ("hosts.allow", "src/\n")]);
        assert!(hosts(&r).is_err());
    }

    #[test]
    fn secret_scan_reports_location_not_text() {
        let key = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
        let r = repo_with(&[("a.txt", &format!("x\nid = {key}\n"))], &[]);
        assert_eq!(secrets(&r, false).unwrap(), 1);
        assert_eq!(secrets(&r, true).unwrap(), 1);
    }

    #[test]
    fn trace_parser_flags_only_foreign_addresses() {
        let t = "123 connect(3, {sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr(\"203.0.113.9\")}, 16) = 0\n\
                 123 connect(4, {sa_family=AF_INET, sin_port=htons(8080), sin_addr=inet_addr(\"127.0.0.1\")}, 16) = 0\n\
                 123 connect(5, {sa_family=AF_UNIX, sun_path=\"/run/x\"}, 110) = 0\n\
                 123 connect(6, {sa_family=AF_INET6, sin6_port=htons(443), sin6_flowinfo=htonl(0), inet_pton(AF_INET6, \"2001:db8::1\", &sin6_addr), sin6_scope_id=0}, 28) = 0\n\
                 123 connect(7, {sa_family=AF_INET6, sin6_port=htons(1), sin6_flowinfo=htonl(0), inet_pton(AF_INET6, \"::1\", &sin6_addr), sin6_scope_id=0}, 28) = 0\n";
        assert_eq!(foreign_connects(t), vec!["203.0.113.9:443".to_string(), "[2001:db8::1]:443".to_string()]);
    }

    #[test]
    fn hygiene_flags_paths_and_content() {
        let r = repo_with(&[("CLEANROOM.md", "hi\n"), ("a.rs", "// /home/someone/x\n")], &[("hygiene.deny", "path:process-file = (^|/)CLEANROOM[^/]*$\nhome-path = /home/[a-z]+/\n")]);
        assert_eq!(hygiene(&r).unwrap(), 2);
    }
}
