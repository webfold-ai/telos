//! `test_count_figures` — the test-count manifest's figures are its own.
//!
//! `scripts/test-counts.json` is the source of truth for how many
//! integration-test targets the tree carries and how many `#[test]` and `mod`
//! declarations they hold; `AGENTS.md` and the wave closure records state that
//! triple as prose. This gate binds every `(N targets, M tests` literal in
//! those two domains to the manifest, refusing at the `file:line` that drifts
//! and refusing an `AGENTS.md` that states no figure at all — otherwise the
//! claim could pass by deleting itself. It is `control_counts` over the other
//! source of truth: the control catalogue's printed split, on the test-count
//! manifest's row count instead of the catalogue's entry count.
//!
//! Two deliberate limits, both named rather than left implicit:
//!
//!   * A claim line that also names a 7-or-more-hex-digit rev is a measurement
//!     pinned to that rev — `AGENTS.md` §6 measures its population at
//!     `87a9693` and says so in every cell — so it is not compared against the
//!     live manifest. The gate resolves no rev (it has no git), so the pin is a
//!     declared measurement and not a verified one; that limit is stated in the
//!     enforcement-map row this gate is named in.
//!   * The `gates.rs` line count the enforcement map quotes is deliberately NOT
//!     bound here. It moves on every edit of the file it describes, `budget`
//!     already caps every file's length (`MAX_FILE_LINES`), and a second
//!     binding would red a figures gate on an unrelated edit.
//!
//! One divergence from `check_test_count_figures` in `scripts/gates.py`: a root
//! that states no figure and holds no manifest stays silent, which is what
//! keeps `crates/intent-cli/tests/tooling_checks.rs`'s throwaway fixture roots
//! (no manifest, no prose) green. A root that DOES state a figure without a
//! readable manifest is still refused, so deleting the manifest does not
//! silence the claim.

use regex::Regex;
use serde_json::Value as JsonValue;
use std::path::Path;

use super::test_counts::{frozen_counts, TEST_COUNT_MANIFEST, TEST_COUNT_SCHEMA};

/// The live claim: a document that states the manifest's figures must state the
/// manifest's figures, and `AGENTS.md` must state them at least once.
const COUNT_FILE: &str = "AGENTS.md";
/// Wave closure records quote the same triple when they describe what
/// `test_counts` measured; a wave that never mentions it is not a violation, so
/// absence is silent here and only `COUNT_FILE` is required to state a figure.
const CLOSURES_DIR: &str = "docs/waves";
const CLOSURE_MARKER: &str = "closure";
/// `N targets, M tests` with the optional `, W wiring` the same manifest
/// carries, whitespace-tolerant as in the twin, so a literal broken across a
/// line still binds. One optional lowercase word sits between the count and
/// `tests` because a closure record writes "859 frozen tests"; across
/// `AGENTS.md` and the 25 closure records that adds exactly one claim site and
/// no other match.
const FIGURE_LITERAL: &str =
    r"(\d+)\s+targets,\s*(\d+)\s+(?:[a-z]+\s+)?tests(?:,\s*(\d+)\s+wiring)?";
/// The rev that pins a claim to a measurement rather than to the live manifest.
const REV_TOKEN: &str = r"[0-9a-f]{7,40}";
/// Re-run and copy: the generator prints the figures it measured.
const RE_MEASURE: &str = "re-run `python3 scripts/test-counts.py --check` and copy its figures";

/// The manifest's own totals.
#[derive(Clone, Copy)]
struct Figures {
    targets: usize,
    tests: usize,
    wiring: usize,
}

impl Figures {
    fn as_phrase(&self) -> String {
        format!(
            "{} targets, {} tests and {} wiring",
            self.targets, self.tests, self.wiring
        )
    }
}

/// One printed figure; `wiring` is absent from a two-column claim and is then
/// unbound rather than refused.
#[derive(Clone, Copy)]
struct Claim {
    targets: usize,
    tests: usize,
    wiring: Option<usize>,
}

impl Claim {
    fn as_phrase(&self) -> String {
        match self.wiring {
            Some(wiring) => format!(
                "{} targets, {} tests, {wiring} wiring",
                self.targets, self.tests
            ),
            None => format!("{} targets, {} tests", self.targets, self.tests),
        }
    }

    /// The columns this claim and the manifest disagree on, named in manifest
    /// order so the diagnostic says which figure moved.
    fn disagreements(&self, figures: &Figures) -> Vec<&'static str> {
        let mut columns = Vec::new();
        if self.targets != figures.targets {
            columns.push("targets");
        }
        if self.tests != figures.tests {
            columns.push("tests");
        }
        if self.wiring.is_some_and(|wiring| wiring != figures.wiring) {
            columns.push("wiring");
        }
        columns
    }
}

/// `a`, `a and b`, `a, b and c`.
fn join_columns(columns: &[&str]) -> String {
    match columns {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [first, second] => format!("{first} and {second}"),
        _ => {
            let (last, rest) = columns.split_last().expect("more than two columns");
            format!("{} and {last}", rest.join(", "))
        }
    }
}

/// `(1-based line, claimed figure, pinned to a rev on that line)`.
type Literals = Vec<(usize, Claim, bool)>;

/// The manifest's totals, or the refusal that stops the binding.
fn manifest_figures(root: &Path) -> Result<Figures, String> {
    let path = root.join(TEST_COUNT_MANIFEST);
    let document: JsonValue = super::read_text(&path)
        .and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))
        .map_err(|problem| format!("{TEST_COUNT_MANIFEST}: cannot read it: {problem}"))?;
    if document.get("schema").and_then(JsonValue::as_str) != Some(TEST_COUNT_SCHEMA) {
        return Err(format!(
            "{TEST_COUNT_MANIFEST}: `schema` must be `{TEST_COUNT_SCHEMA}`"
        ));
    }
    let targets = document
        .get("targets")
        .and_then(JsonValue::as_object)
        .ok_or_else(|| format!("{TEST_COUNT_MANIFEST}: `targets` must be an object"))?;
    let mut figures = Figures {
        targets: targets.len(),
        tests: 0,
        wiring: 0,
    };
    for (name, row) in targets {
        let (tests, wiring) = frozen_counts(name, row)?;
        figures.tests += tests;
        figures.wiring += wiring;
    }
    Ok(figures)
}

/// The claim files, `AGENTS.md` first and then every `*closure*.md` under
/// `docs/waves/` in path order. `docs/waves/` absent is an empty list, not an
/// error: the closure records are history, and a root without them is not this
/// gate's business.
fn claim_files(root: &Path) -> Vec<String> {
    let mut files = vec![COUNT_FILE.to_owned()];
    let mut found = Vec::new();
    if super::walk_files(root, &root.join(CLOSURES_DIR), Some("md"), &mut found).is_ok() {
        found.sort();
        files.extend(found.iter().filter_map(|path| {
            let name = path.file_name()?.to_str()?;
            name.contains(CLOSURE_MARKER).then(|| {
                path.strip_prefix(root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/")
            })
        }));
    }
    files
}

/// Every printed figure as `(1-based line, claimed triple, pinned)`; `None`
/// text marks a file that is absent or unreadable.
fn printed(root: &Path) -> Vec<(String, Option<String>, Literals)> {
    claim_files(root)
        .into_iter()
        .map(|relative| {
            let path = root.join(&relative);
            let text = if path.is_file() {
                Some(super::read_text(&path).unwrap_or_default())
            } else {
                None
            };
            let literals = text.as_deref().map(literals).unwrap_or_default();
            (relative, text, literals)
        })
        .collect()
}

pub(super) fn check(root: &Path) -> Vec<String> {
    let printed = printed(root);
    let stated = printed
        .iter()
        .any(|(_, text, literals)| text.is_some() && !literals.is_empty());
    let figures = match manifest_figures(root) {
        Ok(figures) => figures,
        Err(problem) => {
            return if stated { vec![problem] } else { Vec::new() };
        }
    };
    let mut problems = Vec::new();
    for (relative, text, literals) in printed {
        let Some(_text) = text else {
            problems.push(format!(
                "{relative}: absent or unreadable, so no manifest figure can be bound"
            ));
            continue;
        };
        if relative == COUNT_FILE && literals.is_empty() {
            problems.push(format!(
                "{COUNT_FILE}: states no `N targets, M tests` figure; {TEST_COUNT_MANIFEST} \
                 holds {}",
                figures.as_phrase()
            ));
            continue;
        }
        for (line, claim, pinned) in literals {
            if pinned {
                continue;
            }
            let columns = claim.disagreements(&figures);
            if columns.is_empty() {
                continue;
            }
            problems.push(format!(
                "{relative}:{line}: states `{}`, but {TEST_COUNT_MANIFEST} holds {} ({} \
                 disagree); the manifest is the source of truth, so {RE_MEASURE}",
                claim.as_phrase(),
                figures.as_phrase(),
                join_columns(&columns)
            ));
        }
    }
    problems
}

/// Every printed figure on its own line.
fn literals(text: &str) -> Literals {
    let rev = Regex::new(REV_TOKEN).expect("a static pattern above");
    Regex::new(FIGURE_LITERAL)
        .expect("a static pattern above")
        .captures_iter(text)
        .filter_map(|caps| {
            let number = |group: usize| {
                caps.get(group)
                    .and_then(|value| value.as_str().parse::<usize>().ok())
            };
            let (Some(targets), Some(tests)) = (number(1), number(2)) else {
                return None;
            };
            let start = caps.get(0).map(|whole| whole.start()).unwrap_or(0);
            let line = text[..start].matches('\n').count() + 1;
            let end = line_end(text, start);
            Some((
                line,
                Claim {
                    targets,
                    tests,
                    wiring: number(3),
                },
                rev.is_match(&text[start..end]),
            ))
        })
        .collect()
}

/// The claim's own line, so a rev elsewhere in the file pins nothing.
fn line_end(text: &str, start: usize) -> usize {
    let rest = &text[start..];
    match rest.find('\n') {
        Some(offset) => start + offset,
        None => text.len(),
    }
}

/// The seeded red control, registered by `check_registry.rs` in the
/// `test_count_figures` row: two rows totalling 2 targets, 5 tests, 1 wiring,
/// so `AGENTS.md`'s 9-test claim is the only thing that can be refused — the
/// closure record carries the manifest's own figures.
pub(super) const SEEDED: super::check_registry::Control = super::check_registry::Control::Fixture {
    label: "test_count_figures",
    expect: "the manifest is the source of truth",
    setup: seeded,
};

fn seeded(root: &Path) -> anyhow::Result<()> {
    let manifest = serde_json::json!({
        "schema": TEST_COUNT_SCHEMA,
        "targets": {
            "p/t": {"root": "crates/p/tests/t.rs", "tests": 3, "wiring": 1},
            "p/u": {"root": "crates/p/tests/u.rs", "tests": 2, "wiring": 0},
        },
    });
    super::write(&root.join(TEST_COUNT_MANIFEST), &manifest.to_string())?;
    super::write(
        &root.join(COUNT_FILE),
        "the manifest `scripts/test-counts.json` (2 targets, 9 tests)\n",
    )?;
    super::write(
        &root.join("docs/waves/w07-closure.md"),
        "`test_counts` measured the manifest at (2 targets, 5 tests, 1 wiring)\n",
    )
}
