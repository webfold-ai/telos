//! Edit-path boundary tests: private, owned fixtures only, never the repository's
//! real git directory or user configuration. No hook binary is executed.

use std::path::{Path, PathBuf};
use telos_harness::{auth, compile::MACHINE_FLOOR, Action, Freshness, Rule, Verdict};

fn fixture() -> tempfile::TempDir {
    // Keep fixtures inside the test checkout, not the system temporary directory.
    tempfile::Builder::new()
        .prefix("git-path-fixture-")
        .tempdir_in(std::env::current_dir().unwrap())
        .unwrap()
}

fn verdict(path: &Path, freshness: &Freshness) -> Verdict {
    auth::authorize(
        freshness,
        &Action::Edit {
            path: path.to_str().unwrap().into(),
        },
    )
}

fn allow(path: &Path) {
    assert!(
        auth::floor_trip(path.to_str().unwrap()).is_none(),
        "{path:?}"
    );
    let v = verdict(path, &Freshness::Fresh);
    assert!(v.allowed(), "{path:?}: {v:?}");
    assert_eq!(v.exit_code(), 0);
}

fn deny(path: &Path) {
    assert_eq!(auth::floor_trip(path.to_str().unwrap()).unwrap().0, ".git");
    let v = verdict(path, &Freshness::Fresh);
    assert!(
        matches!(
            v,
            Verdict::Refuse {
                rule: Rule::MachineFloor,
                ..
            }
        ),
        "{path:?}: {v:?}"
    );
    assert_eq!(v.exit_code(), 2);
}

#[test]
fn github_and_other_git_substrings_are_not_git_components() {
    let f = fixture();
    for name in [
        ".github/workflows/ci.yml",
        ".gitignore",
        ".gitmodules",
        ".gitattributes",
        ".gitkeep",
        "project.git/src/lib.rs",
        "prefix.git-suffix/file",
        ".github/.github/file",
    ] {
        allow(&f.path().join(name));
    }
}

#[test]
fn actual_git_components_and_descendants_remain_rank_zero() {
    // Pure arguments: these tests do not open any genuine protected path.
    for path in [
        ".git",
        ".git/",
        ".git/config",
        "nested/.git/hooks/pre-commit",
        "nested//.git///hooks/",
        "./.git/config",
        "nested/./.git/config",
        "nested/../.git/config",
        ".git/../.github/workflows/ci.yml",
        "/synthetic-repository/.git/config",
    ] {
        deny(Path::new(path));
    }
}

#[test]
fn relative_paths_use_the_process_working_directory_without_changing_it() {
    let cwd = std::env::current_dir().unwrap();
    let f = fixture();
    let relative = f.path().strip_prefix(&cwd).unwrap();
    allow(&relative.join(".github/workflows/ci.yml"));
    allow(&relative.join(".gitignore"));
    deny(&relative.join(".git/config"));
}

#[test]
fn existing_directories_support_dot_dotdot_and_trailing_separators() {
    let f = fixture();
    std::fs::create_dir_all(f.path().join("ordinary/subdir")).unwrap();
    std::fs::create_dir_all(f.path().join(".github/workflows")).unwrap();
    for name in [
        "./.github/workflows/ci.yml",
        "ordinary/../.github/workflows/ci.yml",
        "ordinary/subdir/../../.gitignore",
        ".github/",
        ".github/workflows/.",
        "ordinary/subdir/..",
    ] {
        allow(&f.path().join(name));
    }
}

#[test]
fn filesystem_root_and_root_parent_handling_is_preserved() {
    // Root metadata only: no directory contents or protected files are read.
    allow(Path::new("/"));
    allow(Path::new("/.."));
    deny(Path::new("/../.git/config"));
}

#[test]
fn new_targets_and_missing_normal_suffixes_are_allowed_under_a_stable_tree() {
    let f = fixture();
    allow(&f.path().join(".gitignore"));
    allow(&f.path().join(".github/workflows/ci.yml"));
    deny(&f.path().join("missing/.git/hooks/new-hook"));
}

#[test]
fn malformed_paths_and_ambiguous_missing_parent_traversal_fail_closed() {
    let f = fixture();
    deny(Path::new(""));
    deny(&f.path().join("invalid\0name"));
    deny(&f.path().join("missing/../.github/workflows/ci.yml"));
    deny(&f.path().join("missing/../../ordinary"));
    deny(&f.path().join("x".repeat(4096)));
}

#[test]
fn traversing_an_existing_file_as_a_directory_fails_closed() {
    let f = fixture();
    std::fs::write(f.path().join("ordinary"), "public fixture").unwrap();
    for name in [
        "ordinary/child",
        "ordinary/../.gitignore",
        "ordinary/",
        "ordinary/.",
    ] {
        deny(&f.path().join(name));
    }
}

#[test]
fn allowing_github_does_not_authorize_an_absent_or_stale_harness() {
    let f = fixture();
    let path = f.path().join(".github/workflows/ci.yml");
    for (freshness, expected) in [
        (Freshness::Absent, Rule::Absent),
        (
            Freshness::Stale {
                reason: "synthetic stale source".into(),
            },
            Rule::Stale,
        ),
    ] {
        assert!(
            matches!(verdict(&path, &freshness), Verdict::Refuse { rule, .. } if rule == expected)
        );
    }
}

#[test]
fn all_other_machine_floor_needles_and_their_substring_behavior_are_unchanged() {
    for &(needle, text) in MACHINE_FLOOR {
        if needle == ".git" {
            continue;
        }
        // Include prefix/suffix matches, not just exact components. Do not create
        // or read these paths: earlier substring rules short-circuit resolution.
        for path in [
            needle.to_string(),
            format!("/synthetic/prefix{needle}suffix/file"),
        ] {
            assert_eq!(auth::floor_trip(&path), Some((needle, text)), "{path}");
            assert!(matches!(
                verdict(Path::new(&path), &Freshness::Fresh),
                Verdict::Refuse {
                    rule: Rule::MachineFloor,
                    ..
                }
            ));
        }
    }
}

#[test]
fn mixed_conditions_preserve_existing_substring_refusal_precedence() {
    let f = fixture();
    for (name, expected) in [
        (".git/.env.local", ".env"),
        (".git/config.pem", ".pem"),
        ("credentials/.git/config", "credentials"),
        (".git/.claude/config", ".git"),
        ("missing/../.claude/config", ".claude"),
        ("missing/../.agents/config", ".agents"),
        ("missing/../.config/opencode/config", ".config/opencode"),
        ("invalid\0/.claude/config", ".claude"),
        ("missing/../ordinary", ".git"),
    ] {
        let path = f.path().join(name);
        let (needle, text) = auth::floor_trip(path.to_str().unwrap()).unwrap();
        assert_eq!(needle, expected, "{name}");
        let v = verdict(&path, &Freshness::Fresh);
        assert!(matches!(
            v,
            Verdict::Refuse {
                rule: Rule::MachineFloor,
                ..
            }
        ));
        assert!(v.message().contains(text), "{name}: {v:?}");
        assert_eq!(v.exit_code(), 2);
    }
}

#[cfg(unix)]
#[test]
fn resolved_git_matches_keep_the_git_slot_ahead_of_later_floor_reasons() {
    let f = fixture();
    let git = f.path().join("private-repo/.git");
    std::fs::create_dir_all(&git).unwrap();
    link(&git, f.path().join("ordinary"));
    let path = f.path().join("ordinary/.claude/config");
    assert_eq!(auth::floor_trip(path.to_str().unwrap()).unwrap().0, ".git");
    let path = f.path().join("ordinary/.env.local");
    assert_eq!(auth::floor_trip(path.to_str().unwrap()).unwrap().0, ".env");
}

#[cfg(unix)]
fn link(target: &Path, alias: PathBuf) {
    std::os::unix::fs::symlink(target, alias).unwrap();
}

#[cfg(unix)]
#[test]
fn innocent_aliases_into_git_and_new_descendants_are_denied() {
    let f = fixture();
    let git = f.path().join("private-repo/.git");
    std::fs::create_dir_all(git.join("hooks")).unwrap();
    std::fs::write(git.join("config"), "synthetic fixture, not real git config").unwrap();
    link(&git, f.path().join("ordinary"));
    link(Path::new("ordinary"), f.path().join(".github"));
    link(&git.join("config"), f.path().join(".gitignore"));
    for name in [
        "ordinary",
        "ordinary/",
        "ordinary/config",
        "ordinary/hooks/new-hook",
        "ordinary/new-dir/new-file",
        ".github/hooks/new-hook",
        ".gitignore",
        "ordinary/../ordinary-file",
    ] {
        deny(&f.path().join(name));
    }
}

#[cfg(unix)]
#[test]
fn parent_traversal_follows_symlinks_before_normalizing() {
    let f = fixture();
    let git = f.path().join("private-repo/.git");
    std::fs::create_dir_all(git.join("hooks")).unwrap();
    link(&git.join("hooks"), f.path().join("ordinary"));
    // Lexically removing ordinary/.. would hide that the OS reaches .git/config.
    deny(&f.path().join("ordinary/../config"));
}

#[cfg(unix)]
#[test]
fn benign_symlink_aliases_and_new_files_under_them_are_allowed() {
    let f = fixture();
    let workflows = f.path().join(".github/workflows");
    std::fs::create_dir_all(&workflows).unwrap();
    std::fs::write(workflows.join("ci.yml"), "synthetic public workflow").unwrap();
    link(&workflows, f.path().join("ordinary"));
    link(Path::new("ordinary"), f.path().join("second-alias"));
    for name in [
        "ordinary/ci.yml",
        "ordinary/new.yml",
        "second-alias/new.yml",
        "ordinary/../new.yml",
    ] {
        allow(&f.path().join(name));
    }
}

#[cfg(unix)]
#[test]
fn dangling_and_looping_aliases_fail_closed() {
    let f = fixture();
    link(Path::new("absent-target"), f.path().join("dangling"));
    link(Path::new("loop-b"), f.path().join("loop-a"));
    link(Path::new("loop-a"), f.path().join("loop-b"));
    for name in [
        "dangling",
        "dangling/new",
        "dangling/../new",
        "loop-a",
        "loop-a/new",
        "loop-b",
    ] {
        deny(&f.path().join(name));
    }
}

#[cfg(unix)]
#[test]
fn permission_denied_prefixes_fail_closed() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let closed = f.path().join("closed");
    std::fs::create_dir(&closed).unwrap();
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0)).unwrap();
    let v = verdict(&closed.join(".github/new.yml"), &Freshness::Fresh);
    // Restore our fixture before asserting so a failed test remains removable.
    std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        matches!(
            v,
            Verdict::Refuse {
                rule: Rule::MachineFloor,
                ..
            }
        ),
        "run as an unprivileged user: {v:?}"
    );
}
