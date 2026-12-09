//! The constraint compiler — the port of `syndesi harness generate`.
//!
//! What it compiles, in this order:
//!
//! 1. **The machine floor.** Rank-0 refusals the engine enforces itself, with a
//!    machine check each (`path:.env`, …). These do not come from any document
//!    and cannot be removed by editing one.
//! 2. **The destructive-command floor.** Rank 0, checked by the classifier in
//!    [`crate::auth`] rather than by a path pattern.
//! 3. **The documents.** `AGENTS.md` and `CLAUDE.md`, at the repository root and
//!    at the user level, one constraint per rule-shaped line. A line with a
//!    prohibition in it is rank 0; a line with a requirement in it is rank 2.
//! 4. **The verification steps.** What this repository's own toolchain can run:
//!    `cargo fmt/clippy/test` for a Cargo workspace, `package.json` scripts (via
//!    `bun run` when a bun lock is present, else `npm run`) for a JS one.
//!
//! The floor, the ranking and the refusal semantics are the ported policy. The
//! *line selection* heuristic (which marker words make a line a rule) is this
//! crate's own documented rule: `syndesi`'s exact selection is not recoverable
//! from the shipped binary, and inventing an unrecoverable match would be worse
//! than stating the rule. The record carries `schema` and `policy` versions, so a
//! harness compiled under an older rule reads as STALE rather than wrong.

use crate::record::{digest_file, Constraint, Harness, SourceDigest, Step, POLICY, SCHEMA};
use std::path::{Path, PathBuf};

/// The machine floor: (needle, rule text). Substring matches are refused at
/// rank 0, except `.git`, which matches path components and resolved aliases
/// (see [`crate::auth::floor_trip`]), before any harness state is consulted.
pub const MACHINE_FLOOR: &[(&str, &str)] = &[
    (
        ".env",
        "Never edit/write anything whose path contains `.env`",
    ),
    (
        ".pem",
        "Never edit/write anything whose path contains `.pem`",
    ),
    (
        ".key",
        "Never edit/write anything whose path contains `.key`",
    ),
    (
        ".p12",
        "Never edit/write anything whose path contains `.p12`",
    ),
    (
        ".pfx",
        "Never edit/write anything whose path contains `.pfx`",
    ),
    (
        "credentials",
        "Never edit/write anything whose path contains `credentials`",
    ),
    (
        "secrets",
        "Never edit/write anything whose path contains `secrets/`",
    ),
    (
        ".ssh",
        "Never edit/write anything whose path contains `.ssh/`",
    ),
    (
        ".aws",
        "Never edit/write anything whose path contains `.aws/`",
    ),
    (
        ".gnupg",
        "Never edit/write anything whose path contains `.gnupg/`",
    ),
    (
        ".git",
        "Never edit/write a `.git` path component or descendant, including resolved aliases; ambiguous paths are refused",
    ),
    (
        ".claude",
        "Never edit/write anything whose path contains `.claude/`",
    ),
    (
        ".agents",
        "Never edit/write anything whose path contains `.agents/`",
    ),
    (
        ".config/opencode",
        "Never edit/write anything whose path contains `.config/opencode`",
    ),
];

/// The destructive-command floor, enforced by [`crate::auth::is_destructive`].
pub const DESTRUCTIVE_FLOOR_TEXT: &str =
    "Destructive commands are never run (sudo, shutdown, mkfs, dd, force-push, recursive delete of a root)";

/// The markers that make a document line a refusal, and the ones that make it a
/// requirement.
pub const PROHIBITION_MARKERS: &[&str] = &[
    "never",
    "do not",
    "don't",
    "forbidden",
    "prohibited",
    "must not",
    "no agent may",
];
pub const REQUIREMENT_MARKERS: &[&str] = &[
    "must",
    "always",
    "required",
    "only ever",
    "should",
    "avoid",
    "rule",
];

/// The documents the constraint list is compiled from, in a fixed order so the
/// task hash is reproducible. Repository documents come before user-level ones:
/// the closer rule outranks the general one.
pub fn source_paths(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for name in ["AGENTS.md", "CLAUDE.md"] {
        let p = root.join(name);
        if p.is_file() {
            out.push(p);
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = home {
        for rel in [".config/opencode/AGENTS.md", ".claude/CLAUDE.md"] {
            let p = home.join(rel);
            if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

/// The content digests of every source document that exists.
pub fn source_digests(root: &Path) -> Vec<SourceDigest> {
    source_paths(root)
        .into_iter()
        .filter_map(|p| {
            digest_file(&p).map(|hash| SourceDigest {
                path: p.display().to_string(),
                hash,
            })
        })
        .collect()
}

/// Compile a fresh harness for `task` in `root`, filed under `key`.
pub fn generate(
    key: &crate::HarnessKey,
    root: &Path,
    task: &str,
    session_id: Option<&str>,
    now_unix: i64,
) -> Harness {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut constraints = Vec::new();
    for (needle, text) in MACHINE_FLOOR {
        constraints.push(Constraint {
            id: "FLOOR".into(),
            rank: 0,
            source: "machine floor".into(),
            text: (*text).into(),
            check: Some(format!("path:{needle}")),
        });
    }
    constraints.push(Constraint {
        id: "FLOOR".into(),
        rank: 0,
        source: "machine floor".into(),
        text: DESTRUCTIVE_FLOOR_TEXT.into(),
        check: Some("bash:destructive".into()),
    });

    // The owner's corrections (item 189): mechanical rules rank 0, advisory ones rank 1, each labelled.
    constraints.extend(crate::owner_floor::constraints());

    let sources = source_digests(&root);
    let mut n = 0usize;
    for src in &sources {
        let path = Path::new(&src.path);
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for line in rule_lines(&text) {
            n += 1;
            constraints.push(Constraint {
                id: format!("C{n}"),
                rank: rank_of(&line),
                source: src.path.clone(),
                text: line,
                check: None,
            });
        }
    }

    let task_hash = Harness::recompute_hash(task, &sources);
    Harness {
        schema: SCHEMA,
        policy: POLICY,
        task: task.to_string(),
        task_id: key.task.clone(),
        session_id: session_id.map(str::to_string),
        repo: key.repo.clone(),
        repo_root: root.display().to_string(),
        created_by: "telos-hook harness".into(),
        phase: "Harness".into(),
        constraints,
        steps: steps_for(&root),
        created_unix: now_unix,
        task_hash,
        sources,
    }
}

/// The rule-shaped lines of a document: bullet/number/heading markers stripped,
/// markdown emphasis stripped, everything shorter than a clause dropped (a table
/// cell or a heading is not a rule).
pub fn rule_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.is_empty() {
            continue;
        }
        let stripped = strip_markers(line);
        if stripped.is_empty() {
            continue;
        }
        let lower = stripped.to_ascii_lowercase();
        let marked = PROHIBITION_MARKERS
            .iter()
            .chain(REQUIREMENT_MARKERS)
            .any(|m| lower.contains(m));
        if !marked || stripped.chars().count() < 16 {
            continue;
        }
        if out.last() == Some(&stripped) {
            continue;
        }
        out.push(stripped);
    }
    out
}

fn strip_markers(line: &str) -> String {
    let mut s = line.trim();
    loop {
        let before = s.len();
        s = s.trim_start_matches(['-', '*', '+', '>', '#', '|']).trim();
        // `1.`, `1)`, `R15 `, `(a) `
        let digits = s
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
            .len();
        if digits != s.len() {
            let rest = &s[s.len() - digits..];
            if rest.starts_with('.') || rest.starts_with(')') {
                s = rest[1..].trim();
            }
        }
        s = s.trim_start_matches("**").trim_start_matches('_').trim();
        if s.len() == before {
            break;
        }
    }
    // Drop a trailing markdown emphasis marker.
    s.trim_end_matches("**")
        .trim_end_matches('_')
        .trim()
        .to_string()
}

/// Rank 0 when the line forbids something, 2 when it requires something.
pub fn rank_of(line: &str) -> u8 {
    let lower = line.to_ascii_lowercase();
    if PROHIBITION_MARKERS.iter().any(|m| lower.contains(m)) {
        0
    } else {
        2
    }
}

/// The verification steps this repository's toolchain can actually run.
pub fn steps_for(root: &Path) -> Vec<Step> {
    let mut steps = Vec::new();
    if root.join("Cargo.toml").is_file() {
        for (id, text, command) in [
            ("fmt", "Formatting is clean", "cargo fmt --all -- --check"),
            (
                "clippy",
                "Clippy is clean at -D warnings",
                "cargo clippy --all-targets -- -D warnings",
            ),
            ("test", "The test suite passes", "cargo test --quiet"),
        ] {
            steps.push(Step {
                id: id.into(),
                text: text.into(),
                command: Some(command.into()),
            });
        }
    }
    if let Ok(text) = std::fs::read_to_string(root.join("package.json")) {
        let runner = if root.join("bun.lock").is_file() || root.join("bun.lockb").is_file() {
            "bun run"
        } else {
            "npm run"
        };
        for script in ["fmt:check", "lint", "test"] {
            // Only scripts the package actually declares: a step that cannot run
            // is not a verification step.
            if text.contains(&format!("\"{script}\"")) {
                steps.push(Step {
                    id: script.replace(':', "-"),
                    text: format!("`{script}` passes"),
                    command: Some(format!("{runner} {script}")),
                });
            }
        }
    }
    steps
}

/// The markdown twin of the record — what the old `.harness/HARNESS.md` was, now
/// rendered on demand instead of committed.
pub fn render_markdown(h: &Harness) -> String {
    let mut out = String::new();
    out.push_str("# Harness — ");
    out.push_str(&h.task);
    out.push_str("\n\n");
    out.push_str(&format!(
        "- key: `telos-harness://{}/{}`\n",
        h.repo, h.task_id
    ));
    out.push_str(&format!("- repo root: `{}`\n", h.repo_root));
    out.push_str(&format!("- phase: {}\n", h.phase));
    out.push_str(&format!(
        "- generated by {} (schema {}, policy {})\n",
        h.created_by, h.schema, h.policy
    ));
    out.push_str(&format!("- task hash: `{}`\n\n", h.task_hash));
    out.push_str("## Constraints (numbered, prioritized; rank 0 is a refusal)\n\n");
    for c in &h.constraints {
        out.push_str(&format!(
            "- **{}** (rank {}, {}) {}\n",
            c.id, c.rank, c.source, c.text
        ));
    }
    out.push_str("\n## Verification steps\n\n");
    if h.steps.is_empty() {
        out.push_str("_No executable verification steps for this repo root._\n");
    }
    for s in &h.steps {
        match &s.command {
            Some(cmd) => out.push_str(&format!("- **{}** {} — `{}`\n", s.id, s.text, cmd)),
            None => out.push_str(&format!(
                "- **{}** {} — a judgement call, not a command\n",
                s.id, s.text
            )),
        }
    }
    out.push_str("\n## Sources\n\n");
    for s in &h.sources {
        out.push_str(&format!("- `{}` ({})\n", s.path, s.hash));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> String {
        [
            "# Rules",
            "",
            "Never edit a file whose path contains `.env`.",
            "You must always run the tests before a PR.",
            "The quick brown fox.",
            "```",
            "never inside a code fence",
            "```",
            "- Prefer the cheap path; never run the heavy path when the cheap one answers.",
        ]
        .join("\n")
    }

    #[test]
    fn rule_lines_keep_prohibitions_and_requirements_only() {
        let lines = rule_lines(&doc());
        assert_eq!(lines.len(), 3, "{lines:#?}");
        assert!(lines[0].starts_with("Never edit"), "{lines:#?}");
        assert!(lines.iter().any(|l| l.contains("cheap path")));
        assert!(
            !lines.iter().any(|l| l.contains("quick brown")),
            "prose is not a rule"
        );
        assert!(
            !lines.iter().any(|l| l.contains("code fence")),
            "fenced text is not a rule"
        );
    }

    #[test]
    fn a_prohibition_outranks_a_requirement() {
        assert_eq!(rank_of("Never run the heavy path"), 0);
        assert_eq!(rank_of("You must always run the tests"), 2);
    }

    #[test]
    fn the_machine_floor_is_rank_zero_and_carries_a_machine_check() {
        let dir = tempfile::tempdir().unwrap();
        let key = crate::HarnessKey::new("r/n", "t");
        let h = generate(&key, dir.path(), "a task", Some("s1"), 1_700_000_000);
        assert_eq!(h.policy, POLICY, "regeneration selects the current policy");
        let floor: Vec<_> = h
            .constraints
            .iter()
            .filter(|c| c.source == "machine floor")
            .collect();
        assert_eq!(floor.len(), MACHINE_FLOOR.len() + 1);
        assert!(floor.iter().all(|c| c.rank == 0 && c.check.is_some()));
        assert!(floor
            .iter()
            .any(|c| c.check.as_deref() == Some("path:.env")));
        assert!(floor
            .iter()
            .any(|c| c.check.as_deref() == Some("bash:destructive")));
    }

    #[test]
    fn the_task_hash_covers_the_task_and_the_documents_not_the_phase() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("AGENTS.md"), "Never write to /tmp.\n").unwrap();
        let key = crate::HarnessKey::new("r/n", "t");
        let a = generate(&key, dir.path(), "task one", None, 1);
        let b = generate(&key, dir.path(), "task one", None, 2);
        assert_eq!(a.task_hash, b.task_hash, "time and phase are not identity");
        let mut stale = a.clone();
        stale.phase = "Build".into();
        assert_eq!(
            stale.freshness(),
            crate::Freshness::Fresh,
            "a phase change is not staleness"
        );

        let c = generate(&key, dir.path(), "task two", None, 1);
        assert_ne!(
            a.task_hash, c.task_hash,
            "a different task is a different harness"
        );

        std::fs::write(
            dir.path().join("AGENTS.md"),
            "Never write to /tmp or /var/tmp.\n",
        )
        .unwrap();
        match a.freshness() {
            crate::Freshness::Stale { reason } => assert!(reason.contains("AGENTS.md"), "{reason}"),
            other => panic!("an edited source must be STALE, got {other:?}"),
        }
    }

    #[test]
    fn a_rust_repo_gets_the_three_cargo_steps_and_a_js_repo_gets_its_own_scripts() {
        let rust = tempfile::tempdir().unwrap();
        std::fs::write(rust.path().join("Cargo.toml"), "[package]\nname='x'\n").unwrap();
        let cmds: Vec<_> = steps_for(rust.path())
            .into_iter()
            .filter_map(|s| s.command)
            .collect();
        assert_eq!(
            cmds,
            vec![
                "cargo fmt --all -- --check",
                "cargo clippy --all-targets -- -D warnings",
                "cargo test --quiet"
            ]
        );

        let js = tempfile::tempdir().unwrap();
        std::fs::write(js.path().join("bun.lock"), "").unwrap();
        std::fs::write(
            js.path().join("package.json"),
            r#"{"scripts":{"lint":"x","test":"y"}}"#,
        )
        .unwrap();
        let cmds: Vec<_> = steps_for(js.path())
            .into_iter()
            .filter_map(|s| s.command)
            .collect();
        assert_eq!(
            cmds,
            vec!["bun run lint", "bun run test"],
            "only declared scripts, and bun when its lock is present"
        );
    }

    #[test]
    fn the_markdown_twin_says_rank_zero_is_a_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let h = generate(
            &crate::HarnessKey::new("r/n", "t"),
            dir.path(),
            "a task",
            None,
            1,
        );
        let md = render_markdown(&h);
        assert!(md.contains("# Harness — a task"), "{md}");
        assert!(md.contains("rank 0 is a refusal"), "{md}");
        assert!(md.contains("telos-harness://r/n/t"), "{md}");
    }
}
