//! bounded initial directory view of a workspace root.
//!
//! The system prompt needs to name the layout so a model can orient without
//! guessing paths. This module builds that view and nothing else: it is pure
//! over the filesystem, it never walks unbounded, and it never hides a
//! failure.
//!
//! Three guarantees, each with a test in this file:
//!
//! 1. **Bounded.** [`build_workspace_view`] takes a `budget` on the number of
//!    entries and reads at most [`MAX_DEPTH`] levels. Every entry dropped
//!    because the budget was reached is named in [`WorkspaceView::omitted`].
//!    A silent truncation is a bug, not a shorter prompt.
//! 2. **Honest.** A directory the scan was refused is named in
//!    [`WorkspaceView::failures`] with the OS reason. Build products and VCS
//!    internals are excluded by name at any depth scanned and are never a
//!    failure. A missing root is an empty view, not a panic.
//! 3. **Deterministic.** The same tree yields the byte-identical view: entries
//!    are sorted by kind then path, failures by path then reason, and the
//!    filesystem's `read_dir` order never reaches the result.
//!
//! Entries are ordered by kind, most orienting first — manifests, then source
//! directories, then tests, then instruction files, then everything else. The
//! budget therefore spends itself on what a model needs to place a path and
//! drops the least informative names last.

use std::path::{Path, PathBuf};

/// What an entry names, in the order the view presents them.
///
/// The declaration order is the presentation order: the budget keeps the
/// earliest kinds, so the layout a model needs to orient survives a
/// truncation that a long tail of files would otherwise cause.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    /// A build manifest: one of [`MANIFESTS`].
    Manifest,
    /// A source directory: one of [`SOURCE_DIRS`].
    SourceDir,
    /// The integration-test directory `tests`.
    Tests,
    /// An instruction or readme file: one of [`DOC_FILES`].
    Doc,
    /// Anything else the scan reached.
    Other,
}

/// One relative path in the view, tagged with what it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Path relative to [`WorkspaceView::root`], `/`-separated, never absolute.
    pub path: String,
    /// What the entry names.
    pub kind: EntryKind,
}

impl Ord for Entry {
    /// The view's own order: by kind, then path. Written out rather than
    /// derived because the derived order would compare `path` first and give
    /// the budget the wrong end to spend itself on.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.kind
            .cmp(&other.kind)
            .then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// A scan the filesystem refused, named rather than skipped.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScanFailure {
    /// The path the scan was refused on: relative to the root, or `.` for the
    /// root itself.
    pub path: String,
    /// The OS reason, verbatim from [`std::io::Error`].
    pub reason: String,
}

/// The bounded view of one workspace root.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkspaceView {
    /// The canonicalised absolute root. A root that does not exist keeps the
    /// absolutised input path, so a caller can still name what it asked for.
    pub root: PathBuf,
    /// The layout, ordered by [`EntryKind`] then path.
    pub entries: Vec<Entry>,
    /// Every entry dropped because `budget` was reached, in the same order the
    /// entries would have taken. A view with a full budget and an empty
    /// `omitted` dropped nothing.
    pub omitted: Vec<String>,
    /// Every path whose scan was refused. Never silently skipped.
    pub failures: Vec<ScanFailure>,
}

impl WorkspaceView {
    /// The view as prompt text, or the empty string when there is nothing to
    /// say. One `/`-separated path per line in the view's own order — manifests,
    /// then source directories, then tests, then instruction files — so a model
    /// can place a path without spending a call to discover it.
    ///
    /// Bounded twice. The entry budget already caps the list; the NAMED omitted
    /// tail is capped here as well, because a prompt that names 200 dropped
    /// entries to say "and more" spends the bytes it was trying to save. What a
    /// truncation and a refusal both do is STATE themselves, so a short list is
    /// never read as a small tree.
    pub fn render(&self) -> String {
        if self.entries.is_empty() && self.failures.is_empty() {
            return String::new();
        }
        const NAMED_OMITTED: usize = 8;
        let mut out = String::from("Workspace layout (paths relative to the working directory):\n");
        for entry in &self.entries {
            out.push_str("- ");
            out.push_str(&entry.path);
            out.push('\n');
        }
        if !self.omitted.is_empty() {
            let named: Vec<&str> = self
                .omitted
                .iter()
                .take(NAMED_OMITTED)
                .map(String::as_str)
                .collect();
            out.push_str(&format!(
                "- ({} further entr{} not listed: {}{})\n",
                self.omitted.len(),
                if self.omitted.len() == 1 { "y" } else { "ies" },
                named.join(", "),
                if self.omitted.len() > NAMED_OMITTED {
                    ", …"
                } else {
                    ""
                }
            ));
        }
        for failure in &self.failures {
            out.push_str(&format!(
                "- (scan refused on {}: {})\n",
                failure.path, failure.reason
            ));
        }
        out
    }
}

/// Names excluded at any depth scanned: build products and VCS internals.
pub const EXCLUDED: [&str; 7] = [
    ".git",
    "target",
    "node_modules",
    ".venv",
    "__pycache__",
    "dist",
    "build",
];

/// Build manifests, listed first when present.
pub const MANIFESTS: [&str; 5] = [
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "go.mod",
    "justfile",
];

/// Source directories, listed after the manifests when present.
pub const SOURCE_DIRS: [&str; 4] = ["src", "crates", "domains", "lib"];

/// Instruction and readme files, listed after the source directories.
pub const DOC_FILES: [&str; 3] = ["AGENTS.md", "CLAUDE.md", "README.md"];

/// Levels read below the root. The root's children are depth 1, so a recorded
/// entry is at most two path components deep.
pub const MAX_DEPTH: usize = 2;

/// The entry budget [`build_workspace_view`] is meant to be called with.
pub const DEFAULT_BUDGET: usize = 200;

/// Build the bounded initial directory view of `root`.
///
/// The result is a pure function of the tree: same tree, byte-identical view.
/// `budget` caps [`WorkspaceView::entries`]; the rest is named in
/// [`WorkspaceView::omitted`]. A root that does not exist yields an empty view.
pub fn build_workspace_view(root: &Path, budget: usize) -> WorkspaceView {
    // A root that is not there is an empty view, not a refusal: the caller
    // asked about a path that does not exist and the honest answer names no
    // layout. Any other canonicalisation error (an unreadable parent, say) is a
    // refusal of the root itself, and is named as one.
    let root_abs = match std::fs::canonicalize(root) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return WorkspaceView {
                root: absolutise(root),
                ..Default::default()
            };
        }
        Err(e) => {
            return WorkspaceView {
                root: absolutise(root),
                failures: vec![ScanFailure {
                    path: ".".to_string(),
                    reason: e.to_string(),
                }],
                ..Default::default()
            };
        }
    };

    let mut found = Vec::new();
    let mut failures = Vec::new();
    scan(&root_abs, "", &mut found, &mut failures);

    // `read_dir` order never reaches the view: sort by kind, then path, so the
    // budget spends itself on manifests and source directories first.
    found.sort();
    failures.sort();
    failures.dedup();

    let mut entries = Vec::new();
    let mut omitted = Vec::new();
    for entry in found {
        if entries.len() < budget {
            entries.push(entry);
        } else {
            omitted.push(entry.path);
        }
    }

    WorkspaceView {
        root: root_abs,
        entries,
        omitted,
        failures,
    }
}

/// Read one directory level, recording every child and recursing while
/// [`MAX_DEPTH`] allows. A directory whose listing is refused is named in
/// `failures` and never descended into.
fn scan(dir: &Path, rel: &str, found: &mut Vec<Entry>, failures: &mut Vec<ScanFailure>) {
    if depth_of(rel) >= MAX_DEPTH {
        return;
    }
    let listing = match std::fs::read_dir(dir) {
        Ok(l) => l,
        Err(e) => {
            failures.push(ScanFailure {
                path: label(rel),
                reason: e.to_string(),
            });
            return;
        }
    };

    // Collect first, sort second: the filesystem's order is not deterministic
    // and must not leak into the view.
    let mut children: Vec<(String, std::io::Result<std::fs::Metadata>)> = Vec::new();
    for item in listing.flatten() {
        children.push((
            item.file_name().to_string_lossy().into_owned(),
            item.path().symlink_metadata(),
        ));
    }
    children.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, meta) in children {
        // Exclusion by name, at any depth scanned: build products and VCS
        // internals are neither listed, descended, nor a failure.
        if EXCLUDED.contains(&name.as_str()) {
            continue;
        }
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        match meta {
            Ok(md) if md.file_type().is_symlink() => {
                // Listed, never followed: a symlink can point outside the root
                // or back into it, and a view that walks one never terminates.
                found.push(Entry {
                    path: child_rel,
                    kind: EntryKind::Other,
                });
            }
            Ok(md) if md.is_dir() => {
                found.push(Entry {
                    path: child_rel.clone(),
                    kind: classify(&name, true),
                });
                scan(&dir.join(&name), &child_rel, found, failures);
            }
            Ok(_) => found.push(Entry {
                path: child_rel,
                kind: classify(&name, false),
            }),
            Err(e) => failures.push(ScanFailure {
                path: child_rel,
                reason: e.to_string(),
            }),
        }
    }
}

/// Classify one name. The source and test directories are recognised by
/// directory-ness, the manifests and documents by name.
fn classify(name: &str, is_dir: bool) -> EntryKind {
    if is_dir {
        if SOURCE_DIRS.contains(&name) {
            return EntryKind::SourceDir;
        }
        if name == "tests" {
            return EntryKind::Tests;
        }
        return EntryKind::Other;
    }
    if MANIFESTS.contains(&name) {
        EntryKind::Manifest
    } else if DOC_FILES.contains(&name) {
        EntryKind::Doc
    } else {
        EntryKind::Other
    }
}

/// The depth of a `/`-separated relative path in components; the root's own
/// rel (`""`) is depth 0.
fn depth_of(rel: &str) -> usize {
    if rel.is_empty() {
        0
    } else {
        rel.split('/').count()
    }
}

/// The label a relative path carries in the view: `""` is the root, named `.`.
fn label(rel: &str) -> String {
    if rel.is_empty() {
        ".".to_string()
    } else {
        rel.to_string()
    }
}

/// Absolutise without canonicalising: used where the path does not exist, so
/// the caller still learns what it asked for. Never panics.
fn absolutise(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match std::env::current_dir() {
        Ok(cwd) => cwd.join(path),
        Err(_) => path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_dir(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("intent-wview-{label}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&p).expect("create tempdir");
        TempDir(p)
    }

    fn dir(root: &Path, name: &str) -> PathBuf {
        let p = root.join(name);
        std::fs::create_dir_all(&p).expect("create dir");
        p
    }

    fn file(root: &Path, name: &str) {
        let p = root.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(&p, b"x").expect("write file");
    }

    fn paths(view: &WorkspaceView) -> Vec<&str> {
        view.entries.iter().map(|e| e.path.as_str()).collect()
    }

    #[test]
    fn build_products_are_excluded() {
        let temp = test_dir("exclude");
        let root = &temp.0;
        file(root, "Cargo.toml");
        dir(root, "src");
        file(root, "src/main.rs");
        for product in [
            "target",
            ".git",
            "node_modules",
            ".venv",
            "__pycache__",
            "dist",
            "build",
        ] {
            dir(root, product);
            file(root, &format!("{product}/junk.bin"));
        }

        let view = build_workspace_view(root, DEFAULT_BUDGET);

        let listed = paths(&view);
        assert!(
            listed.contains(&"src"),
            "a kept sibling must be listed: {listed:?}"
        );
        assert!(
            listed.contains(&"src/main.rs"),
            "a kept child must be listed: {listed:?}"
        );
        for product in EXCLUDED {
            for path in &listed {
                assert!(
                    !path.split('/').any(|seg| seg == product),
                    "build product {product} leaked into {path}"
                );
            }
        }
        assert!(
            view.failures.is_empty(),
            "an excluded product is not a failure: {:?}",
            view.failures
        );
    }

    #[test]
    fn budget_truncation_is_marked() {
        let temp = test_dir("budget");
        let root = &temp.0;
        let total = 10;
        for i in 0..total {
            file(root, &format!("notes-{i:02}.txt"));
        }

        let budget = 3;
        let view = build_workspace_view(root, budget);

        assert!(
            view.entries.len() <= budget,
            "budget exceeded: {:?}",
            paths(&view)
        );
        assert!(!view.omitted.is_empty(), "a truncation must be marked");
        assert_eq!(
            view.entries.len() + view.omitted.len(),
            total,
            "every entry is kept or named, never dropped silently"
        );
        assert!(view.omitted.iter().all(|p| !p.is_empty()));
    }

    #[test]
    fn unreadable_dir_is_a_scan_failure() {
        let temp = test_dir("unreadable");
        let root = &temp.0;
        file(root, "Cargo.toml");
        let sealed = dir(root, "sealed");
        file(&sealed, "hidden.txt");

        // Restrict before the probe, so the probe sees what the scan sees.
        std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o000))
            .expect("chmod 000");
        if std::fs::read_dir(&sealed).is_ok() {
            // The filesystem is not enforcing the mode (root, or a mount that
            // ignores it): the assertion would be vacuous, so pass cleanly.
            std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o755))
                .expect("chmod 755");
            return;
        }

        let view = build_workspace_view(root, DEFAULT_BUDGET);

        std::fs::set_permissions(&sealed, std::fs::Permissions::from_mode(0o755))
            .expect("chmod 755");

        assert!(
            paths(&view).contains(&"Cargo.toml"),
            "a readable sibling is still listed: {:?}",
            paths(&view)
        );
        assert!(
            view.failures.iter().any(|f| f.path == "sealed"),
            "the refused path must be named: {:?}",
            view.failures
        );
        assert!(
            view.failures.iter().any(|f| !f.reason.is_empty()),
            "a failure carries its reason: {:?}",
            view.failures
        );
    }

    #[test]
    fn view_is_deterministic() {
        let temp = test_dir("deterministic");
        let root = &temp.0;
        file(root, "Cargo.toml");
        file(root, "README.md");
        file(root, "justfile");
        dir(root, "src");
        dir(root, "crates");
        dir(root, "domains");
        dir(root, "tests");
        dir(root, "lib");
        file(root, "crates/inner/Cargo.toml");
        file(root, "go.mod");
        file(root, "package.json");
        file(root, "pyproject.toml");
        file(root, "AGENTS.md");
        file(root, "CLAUDE.md");
        for i in 0..6 {
            file(root, &format!("crates/inner/mod-{i}.rs"));
        }

        let first = build_workspace_view(root, DEFAULT_BUDGET);
        let second = build_workspace_view(root, DEFAULT_BUDGET);

        assert!(
            !first.entries.is_empty(),
            "the view must not be vacuously empty"
        );
        assert_eq!(
            first, second,
            "the same tree must give the byte-identical view"
        );
        // The ordering the view promises, on the paths it kept.
        let kinds: Vec<EntryKind> = first.entries.iter().map(|e| e.kind).collect();
        let mut sorted = kinds.clone();
        sorted.sort();
        assert_eq!(kinds, sorted, "entries are ordered by kind");
        let within = |k: EntryKind| {
            let ps: Vec<&String> = first
                .entries
                .iter()
                .filter(|e| e.kind == k)
                .map(|e| &e.path)
                .collect();
            let mut s = ps.clone();
            s.sort();
            ps == s
        };
        for k in [EntryKind::Manifest, EntryKind::Doc, EntryKind::Other] {
            assert!(within(k), "paths within {k:?} are sorted");
        }
        assert_eq!(
            first
                .entries
                .iter()
                .find(|e| e.path == "Cargo.toml")
                .map(|e| e.kind),
            Some(EntryKind::Manifest)
        );
    }

    #[test]
    fn missing_root_is_empty_not_panic() {
        let temp = test_dir("missing");
        let root = temp.0.join("does-not-exist");

        let view = build_workspace_view(&root, DEFAULT_BUDGET);

        assert!(view.entries.is_empty(), "a missing root has no layout");
        assert!(view.omitted.is_empty());
        assert!(
            view.failures.is_empty(),
            "a missing root is not a scan refusal"
        );
        assert!(view.root.is_absolute(), "the asked-for root is still named");
        assert!(view.root.ends_with("does-not-exist"));
    }
}
