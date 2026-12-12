//! R-C payload shapes, in-process half (Orca item 220 disposition 3). Rows in `r_c_shapes.tsv`, shared with
//! `telos-hook/tests/r_c_shapes.rs` (the real binary). No row here is a real codex or opencode capture (item 223).

use serde_json::Value;
use telos_harness::owner_floor::{check_payload, Host, RemoteBuild, RemoteBuildSource};

const TABLE: &str = include_str!("r_c_shapes.tsv");

fn rows() -> Vec<(i32, &'static str, Value, &'static str)> {
    TABLE
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            assert_eq!(c.len(), 4, "four columns: {l:?}");
            (c[0].parse().unwrap(), c[1], serde_json::from_str(&c[2].replace("\\n", "\\n")).unwrap_or_else(|e| panic!("{}: {e}", c[1])), c[3])
        })
        .collect()
}

fn host() -> Host {
    // The ssh rows reach a builder named by the owner policy; the names are neutral examples, never a fleet host.
    let strict = RemoteBuild::parse(
        r#"{"policy":"remote-build","owner":"test","mode":"strict","remote_builders":["build-host-a","build-host-b"]}"#,
        RemoteBuildSource::Default,
    )
    .unwrap();
    Host { workstation: true, remote_build: strict, ..Host::default() }
}

#[test]
fn every_shape_row_has_the_expected_verdict_in_process() {
    let host = host();
    let mut bad = Vec::new();
    for (want, name, payload, why) in rows() {
        let r = check_payload(&payload, &host);
        let got = if r.is_ok() { 0 } else { 2 };
        let msg = r.err().map(|e| e.message).unwrap_or_default();
        let note = msg.contains("unrecognised payload shape");
        let note_wrong = want == 2 && !why.starts_with("floor:") && (why == "-" && note || why != "-" && !msg.contains(why));
        if got != want || note_wrong {
            bad.push(format!("want {want} got {got} :: {name}   [{}]", msg.chars().take(100).collect::<String>()));
        }
    }
    assert!(bad.is_empty(), "{} shape row(s) wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn off_the_workstation_every_shape_is_allowed() {
    let off = Host::default();
    let bad: Vec<&str> = rows().into_iter().filter(|(_, _, p, w)| !w.starts_with("floor:") && check_payload(p, &off).is_err()).map(|(_, n, _, _)| n).collect();
    assert!(bad.is_empty(), "{bad:?}");
}
