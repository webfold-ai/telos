//! R-P placement floor regression table, in-process half (Orca item: owner floors in telos-hook). The rows live in
//! `r_p_table.tsv`, shared with `telos-hook/tests/r_p_table.rs`, which runs the same rows through the real `telos-hook`
//! binary (the gate and the pi seam) and requires the three paths to agree.
//!
//! THE TABLE IS THE CONTROL. A rule is not reviewed by reading it: it is reviewed by its table. Every spelling a rule
//! must refuse has a row, and the row is red on main (nothing in main refuses any of these), so the table is the
//! difference between the floor existing and the floor being claimed.
//!
//! R-P is ALWAYS on: these rows are checked with a default `Host` (not a workstation), because the segment a guest
//! lands on is the owner's decision wherever the command is typed.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use telos_harness::owner_floor::{check, Host};

pub const TABLE: &str = include_str!("r_p_table.tsv");

/// The COMMITTED `.telos/placement-allow` of the `{ALLOW}` fixture.
const COMMITTED: &str = "deploy/README.md # says the address is forbidden\n";

/// A fixture repository with a real commit, so the floor can compare a write with `git show HEAD:<path>`.
///
/// `committed` is the allow-list that goes INTO the commit (`None`: the commit does not contain it at all);
/// `working` is what the working tree carries afterwards (`None`: unchanged).
pub fn allow_fixture(name: &str, committed: Option<&str>, working: Option<&str>) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".telos")).unwrap();
    std::fs::create_dir_all(root.join("deploy/net")).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("HOME", &root)
            .env("GIT_AUTHOR_NAME", "telos")
            .env("GIT_AUTHOR_EMAIL", "telos@example.invalid")
            .env("GIT_COMMITTER_NAME", "telos")
            .env("GIT_COMMITTER_EMAIL", "telos@example.invalid")
            .output()
            .unwrap_or_else(|e| panic!("git {args:?}: {e}"));
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    };
    git(&["init", "-q", "-b", "main"]);
    match committed {
        Some(c) => std::fs::write(root.join(".telos/placement-allow"), c).unwrap(),
        None => std::fs::write(root.join("deploy/README.md"), "the segment list\n").unwrap(),
    }
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "the allow-list"]);
    if let Some(w) = working {
        std::fs::write(root.join(".telos/placement-allow"), w).unwrap();
    }
    root
}

/// The three fixture repositories the table's `{ALLOW*}` placeholders name. Built once per test binary: several tests
/// read the table concurrently and a repository must not be re-created under them.
fn fixtures() -> &'static (PathBuf, PathBuf, PathBuf) {
    static F: std::sync::OnceLock<(PathBuf, PathBuf, PathBuf)> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let allow = allow_fixture("r-p-table-allow", Some(COMMITTED), None);
        let wide = allow_fixture("r-p-table-allow-wide", Some(COMMITTED), Some(&format!("{COMMITTED}deploy/net/guest.yml # smuggled in place\n")));
        let untracked = allow_fixture("r-p-table-allow-untracked", None, Some("deploy/README.md # why\n"));
        (allow, wide, untracked)
    })
}

pub fn rows() -> Vec<(i32, &'static str, String)> {
    let (allow, wide, untracked) = fixtures();
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let code = it.next().unwrap_or_else(|| panic!("row without an exit code: {l:?}"));
            let tool = it.next().unwrap_or_else(|| panic!("row without a tool: {l:?}"));
            let payload = it.next().unwrap_or_else(|| panic!("row without a payload: {l:?}"));
            let payload = payload
                .replace("{ALLOWWIDE}", &wide.display().to_string())
                .replace("{ALLOWUNTRACKED}", &untracked.display().to_string())
                .replace("{ALLOW}", &allow.display().to_string());
            (code.trim().parse().unwrap_or_else(|_| panic!("bad expected exit in {l:?}")), tool.trim(), if tool.trim() == "Bash" { unescape(&payload) } else { payload.to_string() })
        })
        .collect()
}

/// A row's tool input: a Bash payload is the command, a Write payload is the tool input itself.
pub fn input_of(tool: &str, payload: &str) -> Value {
    match tool {
        "Bash" => json!({ "command": payload }),
        _ => serde_json::from_str(payload).unwrap_or_else(|e| panic!("bad JSON payload {payload:?}: {e}")),
    }
}

fn exit_of(tool: &str, payload: &str) -> i32 {
    match check(tool, &input_of(tool, payload), &Host::default()) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

#[test]
fn every_row_has_the_expected_exit_in_process() {
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, tool, payload)| {
            let got = exit_of(tool, &payload);
            (got != want).then(|| format!("want {want} got {got} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(bad.is_empty(), "{} row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn a_host_policy_judges_the_table_row_for_row() {
    // Orca item 331 follow-up: the placement policy is read at run time from a host path. The documentation map read
    // from a FILE must judge exactly as the compiled one does - every row, same exit - or the two paths have drifted.
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("r-p-host-policy");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join(telos_harness::owner_floor::POLICY_FILE_NAME);
    std::fs::write(&path, telos_harness::owner_floor::documentation_policy_json()).unwrap();
    let policy = telos_harness::owner_floor::policy_on_host(&[path])
        .expect("the documentation policy at a host path parses");
    let host = Host {
        placement: policy,
        ..Host::default()
    };
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, tool, payload)| {
            let got = match check(tool, &input_of(tool, &payload), &host) {
                Ok(()) => 0,
                Err(_) => 2,
            };
            (got != want).then(|| format!("want {want} got {got} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{} row(s) differ between the compiled policy and the same map read from a host path:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn every_refused_row_carries_the_r_p_tag_and_the_remedy() {
    let bad: Vec<String> = rows()
        .into_iter()
        .filter(|(want, _, _)| *want == 2)
        .filter_map(|(want, tool, payload)| {
            let why = match check(tool, &input_of(tool, &payload), &Host::default()) {
                Err(r)
                    if r.rule == "R-P"
                        && r.message.contains("[owner-floor R-P]")
                        && r.message.contains("VLAN 362") =>
                {
                    return None
                }
                Err(r) => format!("wrong rule or message ({}): {}", r.rule, r.message),
                Ok(()) => "allowed".to_string(),
            };
            let _ = want;
            Some(format!("{why} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(bad.is_empty(), "{} refused row(s) without the tag and the remedy:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_floor_does_not_depend_on_a_workstation_or_a_harness() {
    // The same rows, with R-C forced on: the verdicts do not move, because R-P is not a workstation rule.
    let ws = Host { workstation: true, ..Host::default() };
    let bad: Vec<String> = rows()
        .into_iter()
        .filter_map(|(want, tool, payload)| {
            let got = match check(tool, &input_of(tool, &payload), &ws) {
                Ok(()) => 0,
                Err(r) if r.rule == "R-P" => 2,
                // another rule may also refuse on a workstation (R-E, R-C); that is not R-P changing its mind
                Err(_) => return None,
            };
            (got != want).then(|| format!("want {want} got {got} :: {tool} :: {}", payload.replace('\n', "\\n")))
        })
        .collect();
    assert!(bad.is_empty(), "{} row(s) changed with R-C on:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn the_table_is_not_trivial() {
    let rows = rows();
    let refused = rows.iter().filter(|(w, _, _)| *w == 2).count();
    let allowed = rows.iter().filter(|(w, _, _)| *w == 0).count();
    assert!(refused >= 120 && allowed >= 60, "{refused} refused / {allowed} allowed rows");
}

#[test]
fn the_table_and_the_policy_name_no_private_network() {
    // Orca item 331: the vectors are documentation-grade, and so is the policy the floor judges by. A private
    // address in either would put a real cluster into this repository.
    let policy =
        telos_harness::owner_floor::placement_summary(&telos_harness::owner_floor::documentation());
    for text in [TABLE, policy.as_str()] {
        for lit in telos_harness::owner_floor::ipv4_literals(text) {
            let o = telos_harness::owner_floor::ipv4(&lit)
                .expect("a literal the floor read is an address");
            assert!(
                matches!((o[0], o[1]), (192, 0) | (198, 51) | (198, 18) | (203, 0)),
                "{lit} is not an RFC 5737 documentation or RFC 2544 benchmarking address"
            );
        }
    }
}



// ---------------------------------------------------------------------------
// The exception mechanism, in process: .telos/placement-allow, committed baseline only
// ---------------------------------------------------------------------------

#[test]
fn the_allow_list_permits_the_one_forbidden_mention_and_nothing_else() {
    let root = allow_fixture("r-p-allow-inproc", Some("deploy/README.md # says the address is forbidden\n"), None);
    let readme = root.join("deploy/README.md").display().to_string();
    let guest = root.join("deploy/net/guest.yml").display().to_string();
    let covered = json!({"file_path": readme, "content": "192.0.2.0/24 is forbidden\n"});
    assert!(check("Write", &covered, &Host::default()).is_ok(), "the allow-list must cover the README");
    let uncovered = json!({"file_path": guest, "content": "bridge=vmbr9\n"});
    assert_eq!(check("Write", &uncovered, &Host::default()).err().map(|r| r.rule), Some("R-P"));
}

#[test]
fn a_line_matcher_covers_only_the_line_it_matches() {
    let root = allow_fixture(
        "r-p-allow-line-inproc",
        Some("192.0.2.0/24 is forbidden # the point of the README\n"),
        None,
    );
    let readme = root.join("deploy/README.md").display().to_string();
    let covered = json!({"file_path": readme.clone(), "content": "192.0.2.0/24 is forbidden\n"});
    assert!(check("Write", &covered, &Host::default()).is_ok());
    let uncovered = json!({"file_path": readme, "content": "guest at 192.0.2.23\n"});
    assert_eq!(check("Write", &uncovered, &Host::default()).err().map(|r| r.rule), Some("R-P"));
}

#[test]
fn the_allow_list_may_only_lose_lines_and_a_shell_write_to_it_is_refused() {
    let root = allow_fixture("r-p-allow-write-inproc", Some("deploy/README.md # why\n"), None);
    let allow = root.join(".telos/placement-allow").display().to_string();
    // adding a line is refused, and the refusal names the committed baseline
    let grow = json!({"file_path": allow.clone(), "content": "deploy/README.md # why\ndeploy/net/guest.yml # why\n"});
    let r = check("Write", &grow, &Host::default()).unwrap_err();
    assert_eq!(r.rule, "R-P");
    assert!(r.message.contains("may only LOSE lines") && r.message.contains("committed baseline") && r.message.contains("deploy/README.md # why"), "{}", r.message);
    // editing a line is refused too
    let edit = json!({"file_path": allow.clone(), "content": "deploy/README.md # a different reason\n"});
    assert_eq!(check("Write", &edit, &Host::default()).err().map(|r| r.rule), Some("R-P"));
    // deleting is allowed, and so is rewriting the committed content unchanged
    let shrink = json!({"file_path": allow.clone(), "content": ""});
    assert!(check("Write", &shrink, &Host::default()).is_ok());
    let same = json!({"file_path": allow.clone(), "content": "deploy/README.md # why\n"});
    assert!(check("Write", &same, &Host::default()).is_ok());
    // a shell write to it is refused outright: its new text cannot be read exactly
    let shell = json!({"command": format!("echo 'deploy/net/guest.yml # why' >> {allow}")});
    assert_eq!(check("Bash", &shell, &Host::default()).err().map(|r| r.rule), Some("R-P"));
    let insert = json!({"command": format!("sed -i '1i deploy/net/guest.yml # why' {allow}")});
    assert_eq!(check("Bash", &insert, &Host::default()).err().map(|r| r.rule), Some("R-P"));
}

#[test]
fn an_untracked_allow_list_and_a_missing_repository_fail_closed() {
    let untracked = allow_fixture("r-p-allow-untracked-inproc", None, Some("deploy/README.md # why\n"));
    let w = json!({"file_path": untracked.join(".telos/placement-allow").display().to_string(), "content": ""});
    let r = check("Write", &w, &Host::default()).unwrap_err();
    assert_eq!(r.rule, "R-P");
    assert!(r.message.contains("could not be read") && r.message.contains("fails closed"), "{}", r.message);
    // no repository at all
    let none = json!({"file_path": "/nonexistent-telos-floor-repo/.telos/placement-allow", "content": "deploy/net/guest.yml # why\n"});
    assert_eq!(check("Write", &none, &Host::default()).err().map(|r| r.rule), Some("R-P"));
}

#[test]
fn coverage_is_read_from_the_committed_version_not_the_working_tree() {
    // the reviewer's exploit, closed: an entry that exists only in the working tree grants nothing
    let root = allow_fixture("r-p-allow-wide-inproc", Some("deploy/README.md # why\n"), Some("deploy/README.md # why\ndeploy/net/guest.yml # smuggled\n"));
    let guest = root.join("deploy/net/guest.yml").display().to_string();
    let w = json!({"file_path": guest, "content": "bridge=vmbr9\n"});
    assert_eq!(check("Write", &w, &Host::default()).err().map(|r| r.rule), Some("R-P"));
    // while the committed entry still covers what it names
    let readme = root.join("deploy/README.md").display().to_string();
    let covered = json!({"file_path": readme, "content": "192.0.2.0/24 is forbidden\n"});
    assert!(check("Write", &covered, &Host::default()).is_ok());
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        cmd.replace("\\n", "\n").replace("\\t", "\t")
    } else {
        cmd.to_string()
    }
}
