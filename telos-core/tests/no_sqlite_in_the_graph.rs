//! The gate: no SQLite binding is reachable from the shipped dependency graph.
//!
//! Owner rule (2026-11-27): SQLite is test-only and must not be bundled —
//! RUSTSEC-2026-0459 (`libsqlite3-sys`, SQLite < 3.54.0 leaks uninitialised
//! page-cache memory through a crafted db + `-wal` pair) is removed by *removing*
//! the bundled library from production dependencies, not by bumping `rusqlite`.
//! Durable derived state lives in `iotadb-log` (`telos-core::derived_log`); a
//! foreign SQLite file is read, when it must be, by the system `sqlite3` binary as
//! a child process, never linked (see `telos-session`'s opencode-db source).
//!
//! This asks cargo itself. `cargo metadata` resolves the real graph, and the walk
//! below follows only `normal` and `build` edges from every workspace member, so a
//! SQLite crate that is reachable only through a `dev` edge (a test fixture) is
//! allowed and one reachable any other way is not. It does not grep manifests:
//! a binding arriving through a transitive dependency, a renamed dependency or a
//! default feature is caught the same as a direct one.
//!
//! It runs for the root workspace and for `headroom/`, which keeps its own
//! workspace and lock. `--all-features` is on, so an optional dependency a
//! feature switches on is part of the graph that is checked, not just the
//! default build.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// Crates that link, vendor or wrap a SQLite library.
const SQLITE_BINDINGS: &[&str] = &[
    "libsqlite3-sys",
    "rusqlite",
    "sqlx-sqlite",
    "sqlite3-src",
    "sqlite3-sys",
    "sqlite-wasm-rs",
    "sqlite-wasm",
    "libsql",
    "libsql-sys",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("telos-core sits one level under the repository root")
        .to_path_buf()
}

fn metadata(manifest: &Path) -> Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--all-features"])
        .arg("--manifest-path")
        .arg(manifest)
        .output()
        .expect("cargo metadata starts");
    assert!(
        out.status.success(),
        "cargo metadata failed for {}: {}",
        manifest.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON")
}

/// Package ids reachable from the workspace members over non-dev edges, each with
/// the path that reached it, keyed by package name.
fn non_dev_reach(meta: &Value) -> BTreeMap<String, Vec<String>> {
    let names: BTreeMap<&str, &str> = meta["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["name"].as_str().unwrap()))
        .collect();
    let nodes: BTreeMap<&str, &Value> = meta["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes")
        .iter()
        .map(|n| (n["id"].as_str().unwrap(), n))
        .collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut via: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut queue: VecDeque<&str> = VecDeque::new();
    for m in meta["workspace_members"].as_array().expect("members") {
        let id = m.as_str().unwrap();
        if seen.insert(id) {
            via.insert(id, vec![names[id]]);
            queue.push_back(id);
        }
    }
    while let Some(id) = queue.pop_front() {
        let Some(node) = nodes.get(id) else { continue };
        for dep in node["deps"].as_array().expect("deps") {
            let kinds = dep["dep_kinds"].as_array().expect("dep_kinds");
            // `kind` is null for a normal edge, "build" or "dev" otherwise. An edge
            // counts when ANY of its kinds is not dev.
            let shipped = kinds.iter().any(|k| k["kind"].as_str() != Some("dev"));
            if !shipped {
                continue;
            }
            let child = dep["pkg"].as_str().unwrap();
            if seen.insert(child) {
                let mut path = via[id].clone();
                path.push(names[child]);
                via.insert(child, path);
                queue.push_back(child);
            }
        }
    }
    seen.iter()
        .map(|id| {
            (
                names[id].to_string(),
                via[id].iter().map(|s| s.to_string()).collect(),
            )
        })
        .collect()
}

fn offenders(manifest: &Path) -> Vec<String> {
    let reach = non_dev_reach(&metadata(manifest));
    SQLITE_BINDINGS
        .iter()
        .filter_map(|b| reach.get(*b).map(|path| path.join(" -> ")))
        .collect()
}

#[test]
fn no_sqlite_binding_is_reachable_from_the_workspace_over_normal_or_build_edges() {
    let manifest = repo_root().join("Cargo.toml");
    let hits = offenders(&manifest);
    assert!(
        hits.is_empty(),
        "a SQLite binding is in the shipped graph (RUSTSEC-2026-0459). Remove it; do not bump it. \
         Durable state goes in iotadb-log; a foreign .db is read by the system `sqlite3` binary. \
         Reached via:\n  {}",
        hits.join("\n  ")
    );
}

#[test]
fn no_sqlite_binding_is_reachable_from_headroom_over_normal_or_build_edges() {
    let manifest = repo_root().join("headroom").join("Cargo.toml");
    let hits = offenders(&manifest);
    assert!(
        hits.is_empty(),
        "a SQLite binding is in headroom's shipped graph (RUSTSEC-2026-0459), even behind an \
         optional feature. Reached via:\n  {}",
        hits.join("\n  ")
    );
}

/// The walk is only worth trusting if it can see the thing it forbids. This feeds
/// it a metadata document with a SQLite crate behind a normal edge, one behind a
/// build edge and one behind a dev edge, and requires exactly the first two.
#[test]
fn the_walk_sees_normal_and_build_edges_and_skips_dev_edges() {
    let pkg = |name: &str| serde_json::json!({"id": name, "name": name});
    let dep = |to: &str, kind: Value| {
        serde_json::json!({"pkg": to, "dep_kinds": [{"kind": kind}]})
    };
    let meta = serde_json::json!({
        "packages": [pkg("app"), pkg("normal-mid"), pkg("rusqlite"),
                     pkg("build-mid"), pkg("libsqlite3-sys"), pkg("dev-mid"),
                     pkg("sqlx-sqlite")],
        "workspace_members": ["app"],
        "resolve": {"nodes": [
            {"id": "app", "deps": [
                dep("normal-mid", Value::Null),
                dep("build-mid", Value::String("build".into())),
                dep("dev-mid", Value::String("dev".into())),
            ]},
            {"id": "normal-mid", "deps": [dep("rusqlite", Value::Null)]},
            {"id": "build-mid", "deps": [dep("libsqlite3-sys", Value::Null)]},
            {"id": "dev-mid", "deps": [dep("sqlx-sqlite", Value::Null)]},
            {"id": "rusqlite", "deps": []},
            {"id": "libsqlite3-sys", "deps": []},
            {"id": "sqlx-sqlite", "deps": []},
        ]}
    });
    let reach = non_dev_reach(&meta);
    assert!(reach.contains_key("rusqlite"), "normal edge is followed");
    assert!(reach.contains_key("libsqlite3-sys"), "build edge is followed");
    assert!(!reach.contains_key("sqlx-sqlite"), "a dev-only edge is skipped");
    assert_eq!(reach["rusqlite"], vec!["app", "normal-mid", "rusqlite"]);
}
