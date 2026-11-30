//! `test_counts` — a target's frozen `#[test]` and `mod` counts still hold.
//!
//! Split out of `gates.rs` for line headroom (the 1200-line per-file cap). The
//! `GATES` row and the `test_counts:dropped-mod` seeded control stay in
//! `gates.rs`, which still owns `run_controls`; the check below is the code that
//! was there, byte for byte.

use anyhow::{Context, Result};
use regex::Regex;
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use super::{read_text, walk_files};

// `scripts/test-counts.py` generates `scripts/test-counts.json` and is the
// Python port's source of truth; the functions below are its Rust twin: the
// same two counts, the same refusals, the same `mod`-declaration unit.
pub(super) const TEST_COUNT_MANIFEST: &str = "scripts/test-counts.json";
pub(super) const TEST_COUNT_SCHEMA: &str = "intent.test-counts/1";
const REGENERATE: &str = "run `python3 scripts/test-counts.py --write`";
/// A line counts when its first non-whitespace characters are `#[test]`.
const TEST_ATTRIBUTE: &str = r"^\s*#\s*\[\s*test\s*\]";
/// A `mod x;` item, with or without a visibility qualifier.
const MOD_DECLARATION: &str = r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+[A-Za-z_]\w*\s*;";
/// `(root file, `#[test]` count, `mod` declaration count)`, one per target.
type TestTargets = BTreeMap<String, (String, usize, usize)>;

fn count_lines(text: &str, pattern: &str) -> usize {
    let regex = Regex::new(pattern).expect("a static pattern above");
    text.lines().filter(|line| regex.is_match(line)).count()
}

/// Every integration-test target in the tree. Cargo's two shapes are
/// `tests/<name>.rs` and `tests/<name>/main.rs`; the first owns
/// `tests/<name>/**` and the second sits inside it, so in both cases the
/// directory is the file set the two counts are taken over.
fn test_targets(root: &Path) -> Result<TestTargets> {
    let mut manifests = Vec::new();
    walk_files(root, root, Some("toml"), &mut manifests)?;
    let mut targets: TestTargets = BTreeMap::new();
    for manifest in manifests {
        if manifest.file_name().and_then(|name| name.to_str()) != Some("Cargo.toml") {
            continue;
        }
        let Some(crate_root) = manifest.parent() else {
            continue;
        };
        let tests_dir = crate_root.join("tests");
        if !tests_dir.is_dir() {
            continue;
        }
        let entries = fs::read_dir(&tests_dir)
            .with_context(|| format!("reading {}", tests_dir.display()))?
            .collect::<std::result::Result<Vec<_>, _>>()
            .with_context(|| format!("reading {}", tests_dir.display()))?;
        for entry in entries {
            let path = entry.path();
            let split = path.is_dir() && path.join("main.rs").is_file();
            let target_root = if split {
                path.join("main.rs")
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                path.clone()
            } else {
                continue;
            };
            let directory = if split {
                path.clone()
            } else {
                target_root.with_extension("")
            };
            let mut owned = Vec::new();
            if directory.is_dir() {
                walk_files(&directory, &directory, Some("rs"), &mut owned)?;
            }
            if !split {
                owned.push(target_root.clone());
            }
            owned.sort();
            owned.dedup();
            let mut tests = 0;
            let mut wiring = 0;
            for file in &owned {
                let text = read_text(file).map_err(anyhow::Error::msg)?;
                tests += count_lines(&text, TEST_ATTRIBUTE);
                wiring += count_lines(&text, MOD_DECLARATION);
            }
            let relative = target_root
                .strip_prefix(root)
                .unwrap_or(&target_root)
                .to_string_lossy()
                .into_owned();
            let stem = if split {
                path.file_stem()
            } else {
                target_root.file_stem()
            };
            let (Some(stem), Some(crate_name)) = (
                stem.and_then(|stem| stem.to_str()),
                crate_root.file_name().and_then(|name| name.to_str()),
            ) else {
                continue;
            };
            targets.insert(format!("{crate_name}/{stem}"), (relative, tests, wiring));
        }
    }
    Ok(targets)
}

/// A frozen row's two counts, or the refusal its absence is. `pub(super)` so
/// `test_count_figures` totals the same rows through the same field rules
/// rather than keeping a second copy of them.
pub(super) fn frozen_counts(
    name: &str,
    value: &JsonValue,
) -> std::result::Result<(usize, usize), String> {
    let field = |key: &str| {
        value
            .get(key)
            .and_then(JsonValue::as_u64)
            .map(|number| number as usize)
            .ok_or_else(|| format!("{name}: `{key}` is missing or not a number"))
    };
    Ok((field("tests")?, field("wiring")?))
}

/// Every target's frozen counts must still hold. A split target's `mod`
/// declarations are part of the frozen data: dropping one leaves every file on
/// disk and the suite green, which is the loss the `wiring` count refuses.
pub(super) fn check(root: &Path) -> Vec<String> {
    let targets = match test_targets(root) {
        Ok(targets) => targets,
        Err(error) => return vec![format!("{TEST_COUNT_MANIFEST}: {error:#}")],
    };
    let path = root.join(TEST_COUNT_MANIFEST);
    if !path.exists() {
        return if targets.is_empty() {
            Vec::new()
        } else {
            vec![format!(
                "{TEST_COUNT_MANIFEST}: no frozen counts and {} integration-test targets exist; {REGENERATE}",
                targets.len()
            )]
        };
    }
    let document: JsonValue = match read_text(&path)
        .and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))
    {
        Ok(document) => document,
        Err(problem) => return vec![format!("{TEST_COUNT_MANIFEST}: cannot read it: {problem}")],
    };
    if document.get("schema").and_then(JsonValue::as_str) != Some(TEST_COUNT_SCHEMA) {
        return vec![format!(
            "{TEST_COUNT_MANIFEST}: `schema` must be `{TEST_COUNT_SCHEMA}`"
        )];
    }
    let Some(frozen) = document.get("targets").and_then(JsonValue::as_object) else {
        return vec![format!(
            "{TEST_COUNT_MANIFEST}: `targets` must be an object"
        )];
    };
    let mut problems = Vec::new();
    for (name, value) in frozen {
        let (frozen_tests, frozen_wiring) = match frozen_counts(name, value) {
            Ok(counts) => counts,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        let Some((actual_root, tests, wiring)) = targets.get(name) else {
            problems.push(format!(
                "{name}: frozen in {TEST_COUNT_MANIFEST}, but no such integration-test target exists"
            ));
            continue;
        };
        if (*tests, *wiring) != (frozen_tests, frozen_wiring) {
            problems.push(format!(
                "{name}: frozen {frozen_tests} `#[test]` declarations and {frozen_wiring} `mod` declarations, found {tests} and {wiring} at {actual_root}; a dropped `mod` lowers the second, an added or removed test the first; {REGENERATE}"
            ));
        }
    }
    for (name, (actual_root, _, _)) in &targets {
        if !frozen.contains_key(name) {
            problems.push(format!(
                "{name}: no frozen `#[test]` count for {actual_root}; {REGENERATE}"
            ));
        }
    }
    problems
}
