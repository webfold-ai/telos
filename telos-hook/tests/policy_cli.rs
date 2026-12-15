//! The ONE policy command, through the real binary: `check` validates the whole set and refuses
//! an invalid row; `--dry-run` reports without writing. The atomic install itself is unit-tested in
//! `telos-harness::policy_apply` (a test cannot write the owner's live policy paths).

use std::process::Command;

fn hook() -> Command {
    Command::new(env!("CARGO_BIN_EXE_telos-hook"))
}

fn table(dir: &std::path::Path, name: &str, text: &str) -> std::path::PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

const PLACEMENT: &str = r#"{
  "policy": "placement",
  "forbidden": [{ "label": "n1", "net": "192.0.2.0/24" }],
  "forbidden_bridges": ["vmbr9"],
  "forbidden_vlan": 58,
  "segments": [{ "name": "staging", "vlan": 362, "net": "198.51.100.0/24" }],
  "known_non_webfold_vmids": ["204"],
  "guest_prefixes": ["doc-"],
  "guest_names": ["alphaone"]
}"#;

const REMOTE: &str = r#"{"policy":"remote-build","owner":"Owner","mode":"strict","remote_builders":["192.0.2.10"]}"#;

#[test]
fn check_accepts_a_valid_set() {
    let dir = tempfile::tempdir().unwrap();
    let p = table(dir.path(), "p.json", PLACEMENT);
    let r = table(dir.path(), "r.json", REMOTE);
    let out = hook()
        .args(["policy", "check", "--placement"])
        .arg(&p)
        .arg("--remote-build")
        .arg(&r)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn check_refuses_the_whole_set_on_one_bad_row() {
    let dir = tempfile::tempdir().unwrap();
    let p = table(
        dir.path(),
        "p.json",
        r#"{ "policy": "placement", "forbidden": [], "forbidden_bridges": [], "forbidden_vlan": 1, "segments": [{ "name": "x", "vlan": 2, "net": "nope" }], "known_non_webfold_vmids": [], "guest_prefixes": [], "guest_names": [] }"#,
    );
    let r = table(dir.path(), "r.json", REMOTE);
    let out = hook()
        .args(["policy", "check", "--placement"])
        .arg(&p)
        .arg("--remote-build")
        .arg(&r)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("refused as a whole"), "{err}");
    // The valid table is named only as part of the whole-set refusal; nothing was applied.
    assert!(err.contains("not-a-network") || err.contains("dotted quad") || err.contains("network"), "{err}");
}

#[test]
fn usage_without_a_table_is_a_refusal() {
    let out = hook().args(["policy", "check"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--placement"));
}
