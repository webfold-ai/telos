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
use telos_harness::owner_floor::{check, Host};

pub const TABLE: &str = include_str!("r_p_table.tsv");

pub fn rows() -> Vec<(i32, &'static str, String)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.splitn(3, '\t');
            let code = it.next().unwrap_or_else(|| panic!("row without an exit code: {l:?}"));
            let tool = it.next().unwrap_or_else(|| panic!("row without a tool: {l:?}"));
            let payload = it.next().unwrap_or_else(|| panic!("row without a payload: {l:?}"));
            (code.trim().parse().unwrap_or_else(|_| panic!("bad expected exit in {l:?}")), tool.trim(), if tool.trim() == "Bash" { unescape(payload) } else { payload.to_string() })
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
fn every_refused_row_carries_the_r_p_tag_and_the_remedy() {
    let bad: Vec<String> = rows()
        .into_iter()
        .filter(|(want, _, _)| *want == 2)
        .filter_map(|(want, tool, payload)| {
            let why = match check(tool, &input_of(tool, &payload), &Host::default()) {
                Err(r) if r.rule == "R-P" && r.message.contains("[owner-floor R-P]") && r.message.contains("VLAN 746") => return None,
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



// ---------------------------------------------------------------------------
// The exception mechanism, in process: .telos/placement-allow, shrink-only
// ---------------------------------------------------------------------------

fn allow_repo(name: &str, entries: &str) -> std::path::PathBuf {
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".telos")).unwrap();
    std::fs::create_dir_all(root.join("deploy/net")).unwrap();
    std::fs::write(root.join(".git"), "gitdir: /nonexistent\n").unwrap();
    std::fs::write(root.join(".telos/placement-allow"), entries).unwrap();
    root
}

#[test]
fn the_allow_list_permits_the_one_forbidden_mention_and_nothing_else() {
    let root = allow_repo("r-p-allow-inproc", "deploy/README.md # says the address is forbidden\n");
    let readme = root.join("deploy/README.md").display().to_string();
    let guest = root.join("deploy/net/guest.yml").display().to_string();
    let covered = json!({"file_path": readme, "content": "10.0.63.0/24 is forbidden\n"});
    assert!(check("Write", &covered, &Host::default()).is_ok(), "the allow-list must cover the README");
    let uncovered = json!({"file_path": guest, "content": "bridge=vmbr0\n"});
    assert_eq!(check("Write", &uncovered, &Host::default()).err().map(|r| r.rule), Some("R-P"));
}

#[test]
fn a_line_matcher_covers_only_the_line_it_matches() {
    let root = allow_repo("r-p-allow-line-inproc", "10.0.63.0/24 is forbidden # the point of the README\n");
    let readme = root.join("deploy/README.md").display().to_string();
    let covered = json!({"file_path": readme.clone(), "content": "10.0.63.0/24 is forbidden\n"});
    assert!(check("Write", &covered, &Host::default()).is_ok());
    let uncovered = json!({"file_path": readme, "content": "guest at 10.0.63.23\n"});
    assert_eq!(check("Write", &uncovered, &Host::default()).err().map(|r| r.rule), Some("R-P"));
}

#[test]
fn the_allow_list_is_shrink_only() {
    let root = allow_repo("r-p-allow-shrink-inproc", "deploy/README.md # why\n");
    let allow = root.join(".telos/placement-allow").display().to_string();
    let grow = json!({"file_path": allow.clone(), "content": "deploy/README.md # why\ndeploy/net/guest.yml # why\n"});
    let r = check("Write", &grow, &Host::default()).unwrap_err();
    assert_eq!(r.rule, "R-P");
    assert!(r.message.contains("shrink-only"), "{}", r.message);
    let shrink = json!({"file_path": allow.clone(), "content": ""});
    assert!(check("Write", &shrink, &Host::default()).is_ok());
    let shell = json!({"command": format!("echo 'deploy/net/guest.yml # why' >> {allow}")});
    assert_eq!(check("Bash", &shell, &Host::default()).err().map(|r| r.rule), Some("R-P"));
}

/// A row is one line; `\n` stands for a newline and `\t` for a tab.
fn unescape(cmd: &str) -> String {
    if cmd.contains("\\n") || cmd.contains("\\t") {
        cmd.replace("\\n", "\n").replace("\\t", "\t")
    } else {
        cmd.to_string()
    }
}
