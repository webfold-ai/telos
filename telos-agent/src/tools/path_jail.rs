//! Path jail: containment before any file tool executes.
//!
//! Normative boundary `docs/TRUST.md` #2 (`tools::path_jail`). W02's contract is
//! the *evidence*, not a proof: escape cases (absolute path, symlink, `..` above
//! the root) are asserted in `telos-agent/tests/tools_core.rs`, and the
//! predicate's integer fragment is extracted and differentially tested (`proof/`;
//! `docs/PROOF.md` §2 — extracted, universal theorem owed).
//!
//! The check resolves the path the way the OS will, component by component:
//! each symlink is followed where it is met, so a symlink inside the work dir
//! cannot point outside it, and a `..` applies to the directory a symlink points
//! at, not to the symlink's own parent (`link/../x` is `<link target>/../x`).
//! A component that does not exist yet cannot be a symlink and is handled
//! lexically, so `../../etc/passwd` is rejected even when it does not exist.
//!
//! **Ownership and order (W15-T8b).** `resolve_within` is the single containment
//! owner (TRUST #2): it canonicalizes symlinks and is the only gate that may
//! admit a path. The vendored `agent_loop::action::Permissions::allows_path` is a
//! *secondary* lexical backstop applied inside `ToolRunner` to the already-jailed
//! absolute action paths produced by `host::jail_to`. It never runs before this
//! resolver and it does not canonicalize symlinks, so relaxing it cannot admit an
//! escape this resolver rejected. Order: `plan` → `check_plan` (here) → sandbox →
//! `jail_to` → `ToolRunner`/`allows_path`.
//!
//! **The spellings this resolver admits .** A path the model holds is
//! work-dir-relative: `sub/a b.txt` joins onto the canonical root and `.` *is*
//! the root, while an absolute path inside it is admitted unchanged.
//! `host::relativize_paths` rewrites tool output into exactly these spellings, so
//! the path one tool prints is the path the next tool takes; the round-trip
//! fixtures at the end of this file are the control on that agreement.

use std::path::{Component, Path, PathBuf};

use telos_core::cores::path as core_path;

use super::Plan;

/// The root-policy seam : resolve `requested` inside `roots`.
///
/// DELEGATES to [`resolve_within`] with `roots.cwd()`. That delegation is the
/// whole behaviour of this land: the second concept (attached roots) is named
/// and carried but not yet consulted, so every path resolves exactly where it
/// resolved before [`crate::host::RootPolicy`] existed. The day it consults
/// every attached root, this function is where the change lands and
/// [`crate::host::RootPolicy::resolve`] is unchanged.
///
/// [`resolve_within`] stays the single containment owner (TRUST #2) and is NOT
/// removed: this is an addition above it, not a replacement of it.
pub(crate) fn resolve_within_roots(
    roots: &crate::host::RootPolicy,
    requested: &str,
) -> Result<PathBuf, String> {
    resolve_within(roots.cwd(), requested)
}

/// Resolve `requested` under the canonicalized `root` and reject escapes.
pub(crate) fn resolve_within(root: &Path, requested: &str) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(root)
        .map_err(|e| format!("path jail: cannot resolve work dir {}: {e}", root.display()))?;
    let raw = Path::new(requested);
    // The frozen fragment predicate rejects lexical escapes early (no `..` above
    // the start, no absolute reset). Symlink/OS resolution stays below.
    if !raw.is_absolute() && !core_path::stays_inside(&segment_kinds(raw)) {
        return Err(format!(
            "path jail: {requested:?} escapes the session work dir"
        ));
    }
    let joined = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root.join(raw)
    };
    let real = resolve_like_the_os(&joined, 0)
        .map_err(|e| format!("path jail: cannot resolve {requested:?}: {e}"))?;
    if !real.starts_with(&root) {
        return Err(format!(
            "path jail: {requested:?} escapes the session work dir"
        ));
    }
    Ok(real)
}

/// Check every path a [`Plan`] touches. Shell commands are spawn (TRUST #5) and
/// carry no paths.
pub(crate) fn check_plan(plan: &Plan, root: &Path) -> Result<(), String> {
    for path in plan.paths() {
        resolve_within(root, &path)?;
    }
    Ok(())
}

/// Symlink hops allowed while resolving one path, as the kernel's `MAXSYMLINKS`.
const MAX_SYMLINK_HOPS: u32 = 40;

/// Resolve `path` with filesystem semantics, without requiring it to exist.
///
/// Walks the components left to right and follows each symlink where it is met,
/// so `..` pops the real (symlink-free) directory reached so far. Normalizing
/// `..` lexically first would be wrong: `link/..` is the parent of the link's
/// *target*, which can be outside the work dir while the lexical parent is not.
fn resolve_like_the_os(path: &Path, hops: u32) -> Result<PathBuf, String> {
    if hops > MAX_SYMLINK_HOPS {
        return Err("too many levels of symbolic links".into());
    }
    let mut cur = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => cur = PathBuf::from(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                cur.pop();
            }
            Component::Normal(name) => {
                cur.push(name);
                let is_link = std::fs::symlink_metadata(&cur)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false);
                if is_link {
                    let target = std::fs::read_link(&cur)
                        .map_err(|e| format!("cannot read link {}: {e}", cur.display()))?;
                    let next = if target.is_absolute() {
                        target
                    } else {
                        cur.parent().unwrap_or(Path::new("/")).join(target)
                    };
                    cur = resolve_like_the_os(&next, hops + 1)?;
                }
            }
        }
    }
    Ok(cur)
}

/// Encoding boundary: classify `Path::components()` into the fragment's segment
/// kinds (`cores::path`). OS path syntax does not enter the core.
fn segment_kinds(path: &Path) -> Vec<i64> {
    path.components()
        .map(|c| match c {
            Component::Normal(_) => core_path::NORMAL,
            Component::ParentDir => core_path::PARENT,
            Component::RootDir => core_path::ABSOLUTE,
            Component::CurDir => core_path::CURDIR,
            Component::Prefix(_) => core_path::ABSOLUTE,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Host;

    fn workdir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("intent-jail-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("mkdir");
        p
    }

    #[test]
    fn relative_paths_resolve_inside_the_work_dir() {
        let dir = workdir("ok");
        std::fs::write(dir.join("a.txt"), "x").expect("write");
        let got = resolve_within(&dir, "a.txt").expect("inside");
        assert!(got.starts_with(std::fs::canonicalize(&dir).expect("canon")));
    }

    #[test]
    fn dotdot_and_absolute_escapes_are_rejected() {
        let dir = workdir("escape");
        assert!(resolve_within(&dir, "../../etc/passwd").is_err());
        assert!(resolve_within(&dir, "/etc/passwd").is_err());
    }

    #[test]
    fn symlink_escape_is_rejected() {
        let dir = workdir("symlink");
        let outside = dir
            .parent()
            .expect("parent")
            .join(format!("intent-jail-outside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).expect("mkdir outside");
        std::fs::write(outside.join("secret.txt"), "secret").expect("write");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, dir.join("link")).expect("symlink");
        #[cfg(unix)]
        {
            assert!(
                resolve_within(&dir, "link/secret.txt").is_err(),
                "a symlink out of the work dir MUST be rejected"
            );
        }
    }

    /// `link/../secret.txt` where `link` points at `<outside>/sub`: the OS resolves it to
    /// `<outside>/secret.txt`. Normalizing `link/..` lexically (to the work dir) would admit it,
    /// and the tool, which receives the original spelling, would then write outside the jail.
    #[test]
    #[cfg(unix)]
    fn dotdot_after_a_symlink_follows_the_link_target_not_its_parent() {
        let dir = workdir("dotdot-link");
        let outside = dir
            .parent()
            .expect("parent")
            .join(format!("intent-jail-dotdot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(outside.join("sub")).expect("mkdir outside/sub");
        std::fs::write(outside.join("secret.txt"), "secret").expect("write");
        std::os::unix::fs::symlink(outside.join("sub"), dir.join("link")).expect("symlink");
        assert!(
            resolve_within(&dir, "link/../secret.txt").is_err(),
            "link/.. is the parent of the link TARGET (outside the work dir)"
        );
        assert!(resolve_within(&dir, "link/../new.txt").is_err());

        // The same shape pointing inside stays admitted, and resolves to the real parent.
        std::fs::create_dir_all(dir.join("sub")).expect("mkdir sub");
        std::fs::write(dir.join("a.txt"), "x").expect("write");
        std::os::unix::fs::symlink(dir.join("sub"), dir.join("inlink")).expect("symlink");
        assert_eq!(
            resolve_within(&dir, "inlink/../a.txt").expect("inside"),
            std::fs::canonicalize(dir.join("a.txt")).expect("canon"),
        );
    }

    #[test]
    #[cfg(unix)]
    fn a_symlink_loop_is_refused_not_followed_forever() {
        let dir = workdir("loop");
        std::os::unix::fs::symlink(dir.join("b"), dir.join("a")).expect("symlink a");
        std::os::unix::fs::symlink(dir.join("a"), dir.join("b")).expect("symlink b");
        assert!(resolve_within(&dir, "a/file").is_err());
    }

    #[test]
    fn the_fragment_predicate_agrees_with_the_jail_on_relative_spellings() {
        // T4 differential fixture: the in-fragment predicate and the boundary
        // resolver MUST admit the same relative spellings.
        let dir = workdir("predicate");
        std::fs::write(dir.join("a.txt"), "x").expect("write");
        std::fs::create_dir_all(dir.join("sub")).expect("mkdir");
        std::fs::write(dir.join("sub/b.txt"), "x").expect("write");
        let cases = [
            "a.txt",
            "sub/b.txt",
            "sub/../a.txt",
            ".",
            "sub/./b.txt",
            "../escape",
            "../../etc/passwd",
            "sub/../../escape",
            "..",
        ];
        for req in cases {
            let core = core_path::stays_inside(&segment_kinds(Path::new(req)));
            let jail = resolve_within(&dir, req).is_ok();
            assert_eq!(
                core, jail,
                "fragment predicate disagrees with the jail on {req:?}"
            );
        }
    }

    /// A `Sovereign` session over `dir`, so the round trip below is refused for
    /// a path reason and not for an approval reason.
    fn host_in(dir: &Path) -> crate::host::SessionHost {
        crate::host::SessionHost::open(
            &dir.join("events.jsonl"),
            dir,
            "mock/recorded",
            crate::approvals::NamedMode::new(Some(crate::types::ApprovalMode::Sovereign)),
            crate::types::Toolset::Coding,
            "test",
            None,
        )
        .expect("open")
    }

    fn call(name: &str, args: serde_json::Value) -> crate::types::ToolCall {
        crate::types::ToolCall {
            call_id: format!("call_{name}"),
            name: name.into(),
            args,
        }
    }

    /// **differential fixture: the path `grep` PRINTS is the path
    /// `read`/`edit`/`write` TAKE, unchanged.** It reaches the scrub through the
    /// one dispatch seam, so the rule is checked where the model meets it, and
    /// the printed spelling is checked against THIS resolver rather than against
    /// another tool's echo of it.
    ///
    /// The work dir, the subdirectory and the file all carry a space, so a
    /// whitespace-splitting scrub passes every sibling here and fails.
    #[test]
    fn a_printed_path_round_trips_through_the_resolver_unchanged() {
        let dir =
            std::env::temp_dir().join(format!("intent host round trip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub dir")).expect("mkdir");
        let mut host = host_in(&dir);
        let wrote = host.execute(&call(
            "write",
            serde_json::json!({"path": "sub dir/a b.txt", "content": "needle\n"}),
        ));
        assert!(wrote.ok, "{:?}", wrote.error);

        let hit = host.execute(&call("grep", serde_json::json!({"pattern": "needle"})));
        assert!(hit.ok, "{:?}", hit.error);
        assert!(
            hit.output.contains("sub dir/a b.txt:1: needle")
                && !hit.output.contains(&dir.to_string_lossy().to_string()),
            "grep must print the work-dir-relative path, got {:?}",
            hit.output
        );
        let line = hit
            .output
            .lines()
            .find(|l| l.contains("a b.txt:1:"))
            .unwrap();
        let printed = line.split(':').next().unwrap().to_string();
        assert_eq!(
            printed, "sub dir/a b.txt",
            "the convention's spelling, verbatim"
        );
        assert_eq!(
            resolve_within(&dir, &printed).unwrap(),
            std::fs::canonicalize(dir.join("sub dir/a b.txt")).unwrap(),
            "the printed spelling must resolve to the file that was printed"
        );

        let read = host.execute(&call("read", serde_json::json!({"path": printed.clone()})));
        assert!(read.ok, "read: {:?}", read.error);
        assert!(read.output.contains("needle"), "{}", read.output);
        let anchor = crate::tools::hash::content_hash(b"needle\n");
        let edited = host.execute(&call(
            "edit",
            serde_json::json!({
            "path": printed, "anchor": anchor,
            "old_string": "needle", "new_string": "edited"}),
        ));
        assert!(edited.ok, "edit: {:?}", edited.error);
        assert_eq!(
            std::fs::read_to_string(dir.join("sub dir/a b.txt")).unwrap(),
            "edited\n"
        );
    }

    /// The work dir as the session was given is not always its canonical
    /// spelling — a symlinked checkout, `/tmp` on macOS — and every tool prints
    /// CANONICAL paths, because this resolver canonicalizes the root before it
    /// walks it. A scrub that matched the given spelling would rewrite nothing
    /// and hand the model an absolute path.
    #[test]
    #[cfg(unix)]
    fn a_symlinked_work_dir_still_prints_relative_paths() {
        let real = workdir("canon host");
        std::fs::write(real.join("deep file.txt"), "needle\n").expect("write");
        let canon = std::fs::canonicalize(&real).expect("canon");
        let link = std::env::temp_dir().join(format!("intent host link-{}", std::process::id()));
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        let mut host = host_in(&link);
        let hit = host.execute(&call("grep", serde_json::json!({"pattern": "needle"})));
        assert!(hit.ok, "{:?}", hit.error);
        assert!(
            hit.output.contains("deep file.txt:1: needle")
                && !hit.output.contains(&canon.to_string_lossy().to_string()),
            "the printed path must be relative to the CANONICAL work dir, got {:?}",
            hit.output
        );
    }
}
