//! `telos-hook drift-check` end to end, against a real git repository: the F7-17 shape (a lane
//! behind its base that re-introduces a purged dependency, duplicates an upstream-owned module,
//! leaves evidence unregistered and unpushed) is refused; the rebased, registered, pushed branch
//! passes.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> PathBuf {
    std::env::var_os("TELOS_HOOK_UNDER_TEST").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_telos-hook")))
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(repo).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit_all(repo: &Path, msg: &str) -> String {
    git(repo, &["add", "-A"]);
    git(repo, &["-c", "user.name=f7", "-c", "user.email=f7@example.invalid", "commit", "-m", msg]);
    git(repo, &["rev-parse", "HEAD"])
}

fn repo() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("f7-drift-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"lane\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\n").unwrap();
    std::fs::create_dir_all(dir.join("apeiron/src")).unwrap();
    std::fs::write(dir.join("apeiron/src/expert_cache.rs"), "pub struct Cache;\n").unwrap();
    std::fs::write(dir.join("claims.yaml"), "rows:\n  - id: C-base\n    receipt: apeiron/src/expert_cache.rs\n").unwrap();
    commit_all(&dir, "base");
    dir
}

fn run(repo: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .arg("drift-check")
        .args(args)
        .current_dir(repo)
        .output()
        .expect("spawn telos-hook")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn base_sha(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn the_f7_17_shape_is_refused_and_the_rebased_branch_passes() {
    if Command::new("git").arg("--version").output().is_err() {
        panic!("git unavailable for the drift-check test");
    }
    let dir = repo();
    let base = base_sha(&dir);

    // the drift shape: behind, purged dep back, duplicate module, unregistered + unpushed evidence
    std::fs::create_dir_all(dir.join("lane/src")).unwrap();
    std::fs::write(dir.join("lane/src/expert_cache.rs"), "pub struct LaneCache;\n").unwrap();
    std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"lane\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde = \"1\"\niotadb = { git = \"https://example.invalid/webfold-ai/iotadb\" }\n").unwrap();
    std::fs::create_dir_all(dir.join("bench/moe-tier")).unwrap();
    std::fs::write(dir.join("bench/moe-tier/moe_tier_bench.md"), "# synthetic bench\n").unwrap();
    let head = commit_all(&dir, "lane work");
    assert_ne!(base, head);

    let o = run(&dir, &["--base", &base, "--deny-dep", "iotadb", "--claims", "claims.yaml", "--pushed", &base]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(2), "the drift shape must refuse: {t}");
    for needle in ["merge-base", "iotadb", "duplicate", "claim row", "pushed"] {
        assert!(t.contains(needle), "refusal must name {needle}: {t}");
    }
    // with a register supplied the claims clause is judged, so no skip notice appears
    assert!(!t.contains("claims clause skipped"), "{t}");

    // without --claims the claim-row clause is skipped, visibly, and the rest still refuse
    let o = run(&dir, &["--base", &base, "--deny-dep", "iotadb", "--pushed", &base]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(2), "{t}");
    assert!(t.contains("claims clause skipped"), "{t}");
    assert!(t.contains("iotadb"), "{t}");

    // the clean shape: rebased onto the base (the lane work committed on top, the drift reverted),
    // evidence registered, pushed
    git(&dir, &["reset", "-q", "--hard", &base]);
    std::fs::create_dir_all(dir.join("bench/moe-tier")).unwrap();
    std::fs::write(dir.join("bench/moe-tier/moe_tier_bench.md"), "# real bench, replicated on the checkpoint\n").unwrap();
    std::fs::write(dir.join("claims.yaml"), "rows:\n  - id: C-base\n    receipt: apeiron/src/expert_cache.rs\n  - id: C-new\n    receipt: bench/moe-tier/moe_tier_bench.md\n").unwrap();
    commit_all(&dir, "registered evidence");
    let o = run(&dir, &["--base", &base, "--deny-dep", "iotadb", "--claims", "claims.yaml", "--pushed", "HEAD"]);
    let t = text(&o);
    assert_eq!(o.status.code(), Some(0), "the clean shape must pass: {t}");
    assert!(t.contains("drift-check: ok"), "{t}");

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn an_unjudgeable_branch_fails_closed() {
    let dir = std::env::temp_dir().join(format!("f7-drift-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    // no commits, no base ref: the gate cannot judge and must refuse
    let o = run(&dir, &["--base", "origin/main"]);
    assert_eq!(o.status.code(), Some(2), "{:?}", text(&o));
    assert!(text(&o).contains("cannot judge"), "{:?}", text(&o));
    std::fs::remove_dir_all(&dir).ok();
}
