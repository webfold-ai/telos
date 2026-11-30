//! `control_counts` — every printed figure is its own source's.
//!
//! Two populations are quoted in the prose and neither may be transcribed:
//!
//!   * `crates/intent-cli/src/tooling/control_catalog.json` is the source of the
//!     `(executable, unsupported, total)` split `telos-runtime controls` prints, and
//!     this gate binds every `N executable, U unsupported of T` line in the
//!     justfile and `AGENTS.md` to it, refusing at the `file:line` that drifts
//!     and refusing a file that states no split at all.
//!   * `check_registry.rs` is the source of the `N static checks` and
//!     `N seeded cases` figures, derived here from `CHECKS` itself. A check
//!     added to the registry therefore names the line that needs its number
//!     restated, instead of being a silent edit to a shared file.
//!
//! The counts are the runner's own, read through `catalogue::Catalog` rather
//! than recomputed, so the two copies of the refusal rules cannot drift.
//!
//! One divergence from `check_control_counts` in `scripts/gates.py`: a root
//! holding no catalogue is not this gate's business and stays silent, which is
//! what keeps the suite's throwaway fixture roots (no catalogue, no prose)
//! green. A root that DOES print a split without a readable catalogue is still
//! refused, so deleting the catalogue does not silence the claim.

use regex::Regex;
use std::path::Path;

// The runner's own loader and refusals, included by path rather than reached
// through a sibling `controls`: `tests/tooling_checks.rs` compiles `gates.rs`
// against a compile-only `mod controls` stand-in that carries no catalogue
// methods, so a sibling reference would not type-check in the suite that runs
// this gate, and a stub's own counts would make the seeded control measure
// nothing. One copy of the rules stays on disk either way — the two
// compilations are the same bytes, so the refusal rules cannot drift. The
// allowances are for that duplication and for the items this copy does not use.
#[path = "controls.rs"]
#[allow(dead_code, clippy::duplicate_mod)]
mod catalogue;

/// Catalogue path relative to the root, the same default `telos-runtime controls`
/// resolves when `--catalog` is absent.
const CATALOG_REL: &str = "crates/intent-cli/src/tooling/control_catalog.json";
/// The files that state the split in prose.
const COUNT_FILES: &[&str] = &["justfile", "AGENTS.md"];
/// `N executable, U unsupported of T`, whitespace-tolerant as in the twin, so
/// a literal broken across a line still binds.
const COUNT_LITERAL: &str = r"(\d+)\s+executable,\s*(\d+)\s+unsupported\s+of\s+(\d+)";

/// The catalogue's own `(executable, unsupported, total)`, or the refusal that
/// stops the binding.
fn counts(root: &Path) -> Result<(usize, usize, usize), String> {
    let catalog = catalogue::Catalog::load(&root.join(CATALOG_REL))
        .map_err(|error| format!("{CATALOG_REL}: cannot read it: {error:#}"))?;
    let unsupported = catalog.unsupported(root).len();
    Ok((catalog.len() - unsupported, unsupported, catalog.len()))
}

/// Every printed split in the prose files as `(file, line, claimed)`; `None`
/// text marks a file that is absent or unreadable.
fn claims(root: &Path) -> Vec<(&'static str, Option<String>)> {
    COUNT_FILES
        .iter()
        .map(|relative| {
            let path = root.join(relative);
            let text = if path.is_file() {
                Some(super::read_text(&path).unwrap_or_default())
            } else {
                None
            };
            (*relative, text)
        })
        .collect()
}

pub(super) fn check(root: &Path) -> Vec<String> {
    let printed = claims(root);
    let stated = printed.iter().any(|(_, text)| {
        text.as_deref()
            .is_some_and(|text| !literals(text).is_empty())
    });
    let counts = match counts(root) {
        Ok(counts) => counts,
        Err(problem) => {
            return if stated { vec![problem] } else { Vec::new() };
        }
    };
    let (executable, unsupported, total) = counts;
    let mut problems = Vec::new();
    for (relative, text) in printed {
        let Some(text) = text else {
            problems.push(format!(
                "{relative}: absent or unreadable, so no control split can be bound"
            ));
            continue;
        };
        let printed = literals(&text);
        if printed.is_empty() {
            problems.push(format!(
                "{relative}: states no `N executable, U unsupported of T` split; the \
                 catalogue holds {executable} executable, {unsupported} unsupported \
                 of {total}"
            ));
        }
        for (line, claimed) in printed {
            if claimed != counts {
                let (claimed_e, claimed_u, claimed_t) = claimed;
                problems.push(format!(
                    "{relative}:{line}: prints `{claimed_e} executable, \
                     {claimed_u} unsupported of {claimed_t}`, but {CATALOG_REL} \
                     holds {executable} executable, {unsupported} unsupported of \
                     {total}; the catalogue is the source of truth, so re-run \
                     `./target/debug/telos-runtime controls --root .` and copy its line"
                ));
            }
        }
    }
    // The registry's figures are bound only once the catalogue is readable: the
    // same divergence as above, and for the same reason — a throwaway fixture
    // root holds no catalogue and no prose, and is not this gate's business.
    problems.extend(registry_figures(root));
    problems
}

// --- the registry's own figures, the second source this gate binds ----------
//
// The catalogue is not the only population the prose quotes: the check registry
// in `check_registry.rs` is the source of `N static checks` and `N seeded
// cases`. Both are derived here from `CHECKS` itself, so the figure and its
// source cannot drift, and a check added to the registry names the line that
// needs its number restated. A document that states no figure at all is still
// refused — otherwise the claim could pass by deleting itself.

/// `N static checks`, or `N static gates`: the justfile's word for the same
/// population. Digits or a spoken number, so a figure written as prose binds
/// like a figure written as digits.
const REGISTRY_LITERAL: &str = r"(\d+|[a-z][a-z-]*)\s+static\s+(?:checks|gates)\b";
/// `N seeded cases`, or `N seeded controls`: the registry's control-case count.
const CASE_LITERAL: &str = r"(\d+|[a-z][a-z-]*)\s+seeded\s+(?:cases|controls)\b";
/// Spoken digits, zero to twenty; `twenty-one` is `twenty` + `one`.
const SPOKEN: &[&str] = &[
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
];
/// Re-run and copy: `telos-runtime check` prints the derived figures itself.
const REGISTRY_RE_MEASURE: &str =
    "re-run `cargo run -q -p intent-cli -- check --root .` and copy its `registry:` line";

/// A figure as digits or as prose. `None` for a word this gate cannot read,
/// which is itself a refusal: an unread figure is not a correct one.
fn spoken(token: &str) -> Option<usize> {
    if let Ok(digits) = token.parse::<usize>() {
        return Some(digits);
    }
    let mut total = 0;
    for part in token.split('-') {
        total += SPOKEN.iter().position(|word| *word == part)?;
    }
    Some(total)
}

/// Every printed registry figure in the prose files, bound to `CHECKS`.
///
/// A claim is a figure only when its leading token reads as a number. "the
/// static checks" in prose is not a claim and is not refused; a spelled-out
/// number is one (`fifteen`, `twenty-one`), because both prose files write
/// theirs that way.
fn registry_figures(root: &Path) -> Vec<String> {
    let (checks, seeded, _) = super::check_registry::figures();
    let mut problems = Vec::new();
    let mut stated_checks = 0;
    let mut stated_cases = 0;
    for (relative, text) in claims(root) {
        let Some(text) = text else {
            problems.push(format!(
                "{relative}: absent or unreadable, so no registry figure can be bound"
            ));
            continue;
        };
        for (pattern, derived, kind) in [
            (REGISTRY_LITERAL, checks, "check"),
            (CASE_LITERAL, seeded, "control-case"),
        ] {
            for (line, claimed) in figure_literals(&text, pattern) {
                if claimed != derived {
                    problems.push(format!(
                        "{relative}:{line}: states {claimed} static {kind}s, but the check \
                         registry holds {derived}; the registry is the source of truth, so \
                         {REGISTRY_RE_MEASURE}"
                    ));
                    continue;
                }
                if kind == "check" {
                    stated_checks += 1;
                } else {
                    stated_cases += 1;
                }
            }
        }
    }
    for (kind, stated, derived) in [
        ("check", stated_checks, checks),
        ("control-case", stated_cases, seeded),
    ] {
        if stated == 0 {
            problems.push(format!(
                "the enforcement map states no static {kind} figure; the check registry holds \
                 {derived}; {REGISTRY_RE_MEASURE}"
            ));
        }
    }
    problems
}

/// Every printed figure of one pattern as `(1-based line, value)`; a match whose
/// leading token is not a number is no claim and is dropped.
fn figure_literals(text: &str, pattern: &str) -> Vec<(usize, usize)> {
    Regex::new(pattern)
        .expect("a static pattern above")
        .captures_iter(text)
        .filter_map(|caps| {
            let token = caps.get(1).map(|value| value.as_str())?;
            let start = caps.get(0).map(|whole| whole.start()).unwrap_or(0);
            Some((text[..start].matches('\n').count() + 1, spoken(token)?))
        })
        .collect()
}

/// Every printed split as `(1-based line, claimed triple)`.
fn literals(text: &str) -> Vec<(usize, (usize, usize, usize))> {
    Regex::new(COUNT_LITERAL)
        .expect("a static pattern above")
        .captures_iter(text)
        .filter_map(|caps| {
            let [a, b, c] = [1, 2, 3].map(|group| {
                caps.get(group)
                    .and_then(|value| value.as_str().parse::<usize>().ok())
            });
            let [Some(a), Some(b), Some(c)] = [a, b, c] else {
                return None;
            };
            let start = caps.get(0).map(|whole| whole.start()).unwrap_or(0);
            Some((text[..start].matches('\n').count() + 1, (a, b, c)))
        })
        .collect()
}

/// The seeded red control, registered by `check_registry.rs` in the
/// `control_counts` row: four entries whose anchor file exists only for the
/// first, so the catalogue is 1 executable, 3 unsupported, 4 — and the justfile
/// claims 1/2/4. `AGENTS.md` carries the catalogue's own split, so the only
/// possible refusal is the justfile's drifted line.
pub(super) const SEEDED: super::check_registry::Control = super::check_registry::Control::Fixture {
    label: "control_counts",
    expect: "the catalogue is the source of truth",
    setup: seeded,
};

fn seeded(root: &Path) -> anyhow::Result<()> {
    let entry = |name: &str, path: &str| {
        serde_json::json!({
            "name": name,
            "why": "the fixture's control-split recipe",
            "group": "w00",
            "path": path,
            "old": "A",
            "new": "B",
            "accept": ["cargo", "test", "-p", "x", "kept"],
        })
    };
    let entries = serde_json::Value::Array(vec![
        entry("ctrl-fixture-kept", "src/keep.rs"),
        entry("ctrl-fixture-gone-0", "src/gone-0.rs"),
        entry("ctrl-fixture-gone-1", "src/gone-1.rs"),
        entry("ctrl-fixture-gone-2", "src/gone-2.rs"),
    ]);
    super::write(&root.join(CATALOG_REL), &entries.to_string())?;
    super::write(&root.join("src/keep.rs"), "A\n")?;
    super::write(
        &root.join("justfile"),
        "# prints the recipe split as `controls: 1 executable, 2 unsupported of 4`;\n",
    )?;
    super::write(
        &root.join("AGENTS.md"),
        "`telos-runtime controls --root .` prints `1 executable, 3 unsupported of 4`\n",
    )
}
