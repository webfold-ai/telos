//! The static-gate suite: the named checks, the CLI route and the red controls.
use anyhow::{bail, Context, Result};
use regex::Regex;
use serde_json::Value as JsonValue;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use syn::visit::Visit;

#[path = "control_counts.rs"]
mod control_counts;

const MAX_FILE_LINES: usize = 1200;
const DISPATCH_FILE: &str = "telos-agent/src/host.rs";
const NORMATIVE_DOCS: &[&str] = &[
    "docs/DIRECTION.md",
    "docs/ARCHITECTURE.md",
    "docs/ROADMAP.md",
    "docs/TRUST.md",
    "docs/RECEIPTS.md",
    "docs/AESTHETIC.md",
    "docs/DIAGNOSTICS.md",
    "docs/PROOF.md",
    "docs/EVOLVER.md",
    "docs/SWARM.md",
    "docs/LINEAGE.md",
    "docs/PLATFORM.md",
    "docs/HARNESS.md",
];
const RECEIPT_FIELDS: &[&str] = &[
    "m_candidates",
    "delta_family",
    "fired",
    "unexercised",
    "endpoints",
    "correctness_rate",
    "terminal_mix",
    "ceiling_hits",
    "p90_wall_us",
    "tool_calls_median",
    "censored",
    "served_model",
    "usage_semantics",
    "strata",
];

fn should_skip(path: &Path) -> bool {
    path.components()
        .any(|part| matches!(part.as_os_str().to_str(), Some("target" | ".git" | ".lake")))
}

fn walk_files(
    root: &Path,
    dir: &Path,
    extension: Option<&str>,
    files: &mut Vec<PathBuf>,
) -> Result<()> {
    if should_skip(dir) {
        return Ok(());
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(|| format!("reading {}", dir.display())),
    };
    for entry in entries {
        let entry =
            entry.with_context(|| format!("reading directory entry in {}", dir.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .with_context(|| format!("reading {}", path.display()))?;
        if kind.is_dir() {
            walk_files(root, &path, extension, files)?;
        } else if kind.is_file()
            && extension.is_none_or(|wanted| path.extension().is_some_and(|ext| ext == wanted))
            && path.strip_prefix(root).is_ok()
        {
            files.push(path);
        }
    }
    Ok(())
}

fn files_with_extension(root: &Path, extension: &str) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    walk_files(root, root, Some(extension), &mut files)?;
    files.sort();
    Ok(files)
}

fn read_text(path: &Path) -> std::result::Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("{}: cannot read: {error}", path.display()))
}

fn check_lockfile(root: &Path) -> Vec<String> {
    if root.join("Cargo.lock").is_file() {
        Vec::new()
    } else {
        vec!["Cargo.lock is not committed (failure #7)".into()]
    }
}

fn visit_toml(value: &toml::Value, path: &Path, problems: &mut Vec<String>) {
    match value {
        toml::Value::Table(table) => {
            if table.contains_key("branch") {
                problems.push(format!(
                    "{}: floating `branch =` dependency (failure #5)",
                    path.display()
                ));
            }
            if let Some(git) = table.get("git").and_then(toml::Value::as_str) {
                let rev = table
                    .get("rev")
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default();
                let full = rev.len() == 40
                    && rev
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase());
                if !full {
                    problems.push(format!(
                        "{}: git dep {git} is not pinned to a full rev (failure #5)",
                        path.display()
                    ));
                }
            }
            for child in table.values() {
                visit_toml(child, path, problems);
            }
        }
        toml::Value::Array(values) => {
            for child in values {
                visit_toml(child, path, problems);
            }
        }
        _ => {}
    }
}

fn manifest_paths(root: &Path) -> Result<Vec<PathBuf>> {
    let mut files = files_with_extension(root, "toml")?;
    files.retain(|path| path.file_name().is_some_and(|name| name == "Cargo.toml"));
    Ok(files)
}

fn check_pins(root: &Path) -> Vec<String> {
    let paths = match manifest_paths(root) {
        Ok(paths) => paths,
        Err(error) => return vec![format!("dependency pin scan failed: {error:#}")],
    };
    let mut problems = Vec::new();
    for path in paths {
        let text = match read_text(&path) {
            Ok(text) => text,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        match parse_toml(&text) {
            Ok(value) => visit_toml(&value, &path, &mut problems),
            Err(error) => problems.push(format!("{}: invalid TOML: {error}", path.display())),
        }
    }
    problems
}

/// Parse a whole TOML *document*.
///
/// In toml 0.9 `toml::Value`'s `FromStr` parses a single TOML *value*, not a
/// document: parsing a real `Cargo.toml` then fails with `[package] ...
/// unexpected content, expected nothing`. `toml::Table`'s `FromStr` is the
/// document entry point (`"foo = 'bar'".parse::<Table>()`), so parse the table
/// and wrap it for the existing value walker.
fn parse_toml(text: &str) -> std::result::Result<toml::Value, String> {
    text.parse::<toml::Table>()
        .map(toml::Value::Table)
        .map_err(|error| error.to_string())
}

fn check_manifest_truth(root: &Path) -> Vec<String> {
    let manifests = match manifest_paths(root) {
        Ok(paths) => paths,
        Err(error) => return vec![format!("package manifest scan failed: {error:#}")],
    };
    let mut packages = BTreeSet::new();
    let mut problems = Vec::new();
    for path in manifests {
        let text = match read_text(&path) {
            Ok(text) => text,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        match parse_toml(&text) {
            Ok(value) => {
                if let Some(name) = value
                    .get("package")
                    .and_then(|package| package.get("name"))
                    .and_then(toml::Value::as_str)
                {
                    packages.insert(name.to_owned());
                }
            }
            Err(error) => problems.push(format!("{}: invalid TOML: {error}", path.display())),
        }
    }
    let workflows = root.join(".github/workflows");
    if !workflows.is_dir() {
        return problems;
    }
    let package_flag = match Regex::new(r"(?:-p|--package)\s+([A-Za-z0-9_-]+)") {
        Ok(regex) => regex,
        Err(error) => return vec![format!("internal package-flag regex error: {error}")],
    };
    let workflow_paths = match files_with_extension(&workflows, "yml") {
        Ok(mut paths) => {
            paths.extend(files_with_extension(&workflows, "yaml").unwrap_or_default());
            paths.sort();
            paths.dedup();
            paths
        }
        Err(error) => return vec![format!("workflow scan failed: {error:#}")],
    };
    for workflow in workflow_paths {
        let text = match read_text(&workflow) {
            Ok(text) => text,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        for capture in package_flag.captures_iter(&text) {
            if let Some(package) = capture.get(1).map(|value| value.as_str()) {
                if !packages.contains(package) {
                    problems.push(format!(
                        "{}: `-p {package}` is not a workspace package (failure #6)",
                        workflow.display()
                    ));
                }
            }
        }
    }
    problems
}

fn check_budget(root: &Path) -> Vec<String> {
    let rust_files = match files_with_extension(root, "rs") {
        Ok(files) => files,
        Err(error) => return vec![format!("Rust source scan failed: {error:#}")],
    };
    rust_files
        .into_iter()
        .filter_map(|file| match read_text(&file) {
            Err(problem) => Some(problem),
            Ok(text) => {
                let lines = text.lines().count();
                (lines > MAX_FILE_LINES).then(|| {
                    format!(
                        "{}: {lines} lines > {MAX_FILE_LINES} (failure #12)",
                        file.display()
                    )
                })
            }
        })
        .collect()
}

#[derive(Default)]
struct DispatchVisitor {
    toolrunner_paths: usize,
    funnel_functions: usize,
    funnel_toolrunner_paths: usize,
    funnel_calls: usize,
}

fn path_contains_toolrunner(path: &syn::Path) -> bool {
    path.segments
        .iter()
        .any(|segment| segment.ident == "ToolRunner")
}

impl<'ast> Visit<'ast> for DispatchVisitor {
    fn visit_expr_path(&mut self, expression: &'ast syn::ExprPath) {
        if path_contains_toolrunner(&expression.path) {
            self.toolrunner_paths += 1;
        }
        syn::visit::visit_expr_path(self, expression);
    }

    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        if function.sig.ident == "run_tool_once" {
            self.funnel_functions += 1;
            let mut body = DispatchVisitor::default();
            body.visit_block(&function.block);
            self.funnel_toolrunner_paths += body.toolrunner_paths;
        }
        syn::visit::visit_item_fn(self, function);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = call.func.as_ref() {
            if path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "run_tool_once")
            {
                self.funnel_calls += 1;
            }
        }
        syn::visit::visit_expr_call(self, call);
    }
}

fn parse_rust(path: &Path, text: &str) -> std::result::Result<syn::File, String> {
    syn::parse_file(text)
        .map_err(|error| format!("{}: invalid Rust syntax: {error}", path.display()))
}

fn check_single_dispatch(root: &Path) -> Vec<String> {
    let rust_files = match files_with_extension(root, "rs") {
        Ok(files) => files,
        Err(error) => return vec![format!("Rust source scan failed: {error:#}")],
    };
    let mut problems = Vec::new();
    let host = root.join(DISPATCH_FILE);
    for file in rust_files {
        let relative = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .to_string_lossy()
            .replace('\\', "/");
        if relative.contains("vendor/agent_loop") || relative == DISPATCH_FILE {
            continue;
        }
        let text = match read_text(&file) {
            Ok(text) => text,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        match parse_rust(&file, &text) {
            Ok(parsed) => {
                let mut visitor = DispatchVisitor::default();
                visitor.visit_file(&parsed);
                if visitor.toolrunner_paths > 0 {
                    problems.push(format!(
                        "{relative}: ToolRunner referenced outside {DISPATCH_FILE} (failure #14)"
                    ));
                }
            }
            Err(error) if text.contains("ToolRunner") => problems.push(error),
            Err(_) => {}
        }
    }
    let host_text = match read_text(&host) {
        Ok(text) => text,
        Err(_) => {
            problems.push(format!(
                "{DISPATCH_FILE}: missing the dispatch host (failure #14)"
            ));
            return problems;
        }
    };
    let parsed = match parse_rust(&host, &host_text) {
        Ok(parsed) => parsed,
        Err(error) => {
            problems.push(error);
            return problems;
        }
    };
    let mut visitor = DispatchVisitor::default();
    visitor.visit_file(&parsed);
    if visitor.toolrunner_paths != 1 {
        problems.push(format!(
            "{DISPATCH_FILE}: {} ToolRunner call sites; exactly one funnel is allowed (failure #14)",
            visitor.toolrunner_paths
        ));
    }
    if visitor.funnel_functions == 0 {
        problems.push(format!(
            "{DISPATCH_FILE}: missing the single funnel `fn run_tool_once` (failure #14)"
        ));
    } else if visitor.funnel_functions > 1 {
        problems.push(format!(
            "{DISPATCH_FILE}: {} run_tool_once funnels are present (failure #14)",
            visitor.funnel_functions
        ));
    }
    if visitor.funnel_calls < 1 {
        problems.push(format!(
            "{DISPATCH_FILE}: run_tool_once is never called (failure #14)"
        ));
    }
    if visitor.funnel_toolrunner_paths != 1 {
        problems.push(format!(
            "{DISPATCH_FILE}: ToolRunner is not called exactly once inside `run_tool_once` (failure #14)"
        ));
    }
    problems
}

fn check_rfc_language(root: &Path) -> Vec<String> {
    let keyword = Regex::new(r"\b(MUST|MUST NOT|SHOULD|SHOULD NOT|MAY)\b").expect("static regex");
    let mut problems = Vec::new();
    for relative in NORMATIVE_DOCS {
        let path = root.join(relative);
        let text = match read_text(&path) {
            Ok(text) => text,
            Err(problem) => {
                if !path.exists() {
                    problems.push(format!("{relative}: normative document is missing"));
                } else {
                    problems.push(problem);
                }
                continue;
            }
        };
        if !text.contains("RFC-KEYWORDS.md") {
            problems.push(format!(
                "{relative}: missing RFC 2119/8174 reference (docs/RFC-KEYWORDS.md)"
            ));
        }
        if !keyword.is_match(&text) {
            problems.push(format!("{relative}: no RFC keyword found"));
        }
    }
    problems
}

fn check_doc_roles(root: &Path) -> Vec<String> {
    let docs = root.join("docs");
    if !docs.is_dir() {
        return Vec::new();
    }
    let paths = match files_with_extension(&docs, "md") {
        Ok(paths) => paths,
        Err(error) => return vec![format!("docs scan failed: {error:#}")],
    };
    let allowed = Regex::new(r"(?i)not normative|evidence — not|evidence base|non-normative")
        .expect("static regex");
    paths
        .into_iter()
        .filter_map(|path| {
            let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
            let relative = relative.replace('\\', "/");
            if NORMATIVE_DOCS.contains(&relative.as_str()) || relative.starts_with("docs/waves/") {
                return None;
            }
            match read_text(&path) {
                Err(problem) => Some(problem),
                Ok(text) if !allowed.is_match(&text) => Some(format!(
                    "{relative}: neither normative nor marked as evidence (doc-rot class)"
                )),
                Ok(_) => None,
            }
        })
        .collect()
}

/// The citation domain of `docs_paths`: a backticked token that begins with one
/// of these prefixes and ends in one of these extensions, or in the closing
/// brace of a one-level `{a,b}` list, optionally followed by a location anchor
/// (`:12`, `:12-40`, `:12:5`, `::mod::fn`). Every token in the domain is
/// classified and read from the repository root, so nothing in it is skipped
/// silently. A token under a checked prefix with any other tail — a command with
/// arguments, a trailing `/`, an extension outside this set — is outside the
/// domain and is not a citation this gate reads.
const CITATION_PREFIX: &str = r"(?:docs|crates|scripts|tests|domains)";
const CITATION_EXTENSION: &str = r"(?:md|rs|py|sh|toml|json)";
/// The characters a citation's path part may carry. `:` is deliberately absent,
/// and that absence is what makes `split_citation_anchor` exact: the first colon
/// in a captured token starts its anchor, so the path part can never swallow one.
const CITATION_PATH_CHARS: &str = r"[A-Za-z0-9_.*<>~{},/-]";
/// The optional tail of a citation: a line, a line range, a line and column, or
/// a `::symbol` chain. Nothing else may follow the extension, so a token the
/// anchor grammar does not match stays outside the domain instead of being
/// captured and refused.
///
/// Every colon here is written `\x3A` rather than `:` for a parsing reason, not
/// a stylistic one, and both ways of getting it wrong are silent. A symbol
/// branch written `(?::[A-Za-z_]…)` matches a *single* colon — `(?:` is the
/// group opening and the branch that follows it sees one colon, not two — so it
/// never fires on `::symbol` and every symbol citation goes unread with no
/// diagnostic. The obvious repair, a colon class `(?[:]…)`, does not parse at
/// all: `regex` reads a `[...]` after a group's `(?` as a flag list and reports
/// "unrecognized flag". `\x3A` is the one spelling that neither mistake applies
/// to. `tests/tooling_checks.rs` pins each anchor form, including the chain.
const CITATION_ANCHOR: &str = concat!(
    r"(?:",
    r"\x3A[0-9]+(?:-[0-9]+)?(?:\x3A[0-9]+)?",
    r"|\x3A\x3A[A-Za-z_][A-Za-z_0-9]*(?:\x3A\x3A[A-Za-z_][A-Za-z_0-9]*)*",
    r")?",
);

/// Read every backticked citation in the domain [`CITATION_PREFIX`] names, and
/// refuse one whose path is not under the repository root.
///
/// The scan has **no fence awareness**: the regex runs over the whole file, so a
/// citation inside a fenced block is read and refused exactly like one in prose.
/// A docs example may therefore name a path in a ``` block and go red for it,
/// which is the intended reading — the token is a citation wherever it is
/// written. `run_controls`' `docs_paths:fenced-code` is the case that pins this;
/// it is the only case that cites inside a fence.
fn check_docs_paths(root: &Path) -> Vec<String> {
    let mut docs = match files_with_extension(&root.join("docs"), "md") {
        Ok(docs) => docs,
        Err(error) => return vec![format!("documentation scan failed: {error:#}")],
    };
    let readme = root.join("README.md");
    if readme.is_file() {
        docs.push(readme);
    }
    let citations = Regex::new(&format!(
        r"`({CITATION_PREFIX}/{CITATION_PATH_CHARS}*(?:\.{CITATION_EXTENSION}|\}}){CITATION_ANCHOR})`"
    ))
    .expect("static regex");
    let plain = Regex::new(&format!(
        r"^{CITATION_PREFIX}/{CITATION_PATH_CHARS}*(?:\.{CITATION_EXTENSION}|\}}){CITATION_ANCHOR}$"
    ))
    .expect("static regex");
    let mut problems = Vec::new();
    for doc in docs {
        let text = match read_text(&doc) {
            Ok(text) => text,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        let rel = doc.strip_prefix(root).unwrap_or(&doc).display();
        for capture in citations.captures_iter(&text) {
            let Some(target) = capture.get(1).map(|value| value.as_str()) else {
                continue;
            };
            for problem in citation_problems(root, &plain, target) {
                problems.push(format!("{rel}: {problem}"));
            }
        }
    }
    problems
}

/// Every diagnostic for one citation token, one per unresolved member. Empty
/// when the token resolves or names a set of paths rather than a path.
fn citation_problems(root: &Path, plain: &Regex, token: &str) -> Vec<String> {
    let (path, anchor) = split_citation_anchor(token);
    // A wildcard or an angle-bracket placeholder names a set, so there is no
    // single path to look up.
    if path.chars().any(|ch| matches!(ch, '*' | '<' | '>' | '~')) {
        return Vec::new();
    }
    if !path.contains('{') && !path.contains('}') {
        if root.join(path).exists() {
            return Vec::new();
        }
        return vec![format!(
            "reference `{token}` does not exist under the repository root, \
             the only base a citation is read from{} (failure #8)",
            anchor_clause(anchor)
        )];
    }
    let Some(members) = brace_members(path) else {
        return vec![format!(
            "brace reference `{token}` is refused: not one level of comma-separated \
             members such as `crates/x/src/{{a,b}}.rs`{} (failure #8)",
            anchor_clause(anchor)
        )];
    };
    let mut problems = Vec::new();
    for member in members {
        let (member_path, _) = split_citation_anchor(&member);
        if !plain.is_match(&member) {
            problems.push(format!(
                "brace reference `{token}` is refused: member `{member}` is not a \
                 root-relative path ending in a known extension{} (failure #8)",
                anchor_clause(anchor)
            ));
        } else if !root.join(member_path).exists() {
            problems.push(format!(
                "brace reference `{token}` is refused: member `{member}` does not \
                 exist under the repository root{} (failure #8)",
                anchor_clause(anchor)
            ));
        }
    }
    problems
}

/// The path a citation names and the anchor it was written with, split at the
/// first colon. Exact by construction: `CITATION_PATH_CHARS` contains no colon
/// and neither does `CITATION_EXTENSION`, so the first colon of a captured
/// token can only be the start of its anchor.
///
/// The anchor is dropped from the lookup and kept in every diagnostic, so
/// `crates/x/src/a.rs:160` is read as `crates/x/src/a.rs` and a failure names
/// the line the author wrote. The line itself is not checked: see
/// [`anchor_clause`].
fn split_citation_anchor(token: &str) -> (&str, &str) {
    match token.find(':') {
        Some(at) => (&token[..at], &token[at..]),
        None => (token, ""),
    }
}

/// What an anchor in a citation is worth to **this** gate: the path resolves,
/// the anchor does not. Rule 5 of `scripts/check-control-anchors.py` reads the
/// two it drops, over `docs/**/*.md` only: a line bounded by the cited file's
/// line count, a symbol by its occurrence in it. Bounded is not verified.
fn anchor_clause(anchor: &str) -> String {
    if anchor.is_empty() {
        return String::new();
    }
    format!(
        "; the anchor `{anchor}` is kept in this message and not resolved — \
         this gate checks that the path exists, never that the line or symbol does"
    )
}

/// One level of `{a,b}` expansion. `None` for every brace token this gate will
/// not guess at: unbalanced, nested, empty members, or a tail that would attach
/// to a member as a path segment.
fn brace_members(target: &str) -> Option<Vec<String>> {
    let open = target.find('{')?;
    let close = target.find('}')?;
    let tail = &target[close + 1..];
    if open > close || tail.contains('{') || tail.contains('}') {
        return None;
    }
    let (head, list) = (&target[..open], &target[open + 1..close]);
    if list.is_empty() || list.contains('{') || list.contains('}') {
        return None;
    }
    if !tail.is_empty() && !tail.starts_with('.') && !tail.starts_with('/') {
        return None;
    }
    let mut members = Vec::new();
    for member in list.split(',') {
        if member.is_empty() || member.starts_with('.') || member.ends_with('.') {
            return None;
        }
        members.push(format!("{head}{member}{tail}"));
    }
    Some(members)
}

fn check_receipt_fields(root: &Path) -> Vec<String> {
    let path = root.join("docs/RECEIPTS.md");
    let text = match read_text(&path) {
        Ok(text) => text,
        Err(_) if !path.exists() => {
            return vec!["docs/RECEIPTS.md: normative receipts document is missing".into()]
        }
        Err(problem) => return vec![problem],
    };
    let blocks = match Regex::new(r"(?s)```json\s*\n(.*?)\n```") {
        Ok(regex) => regex,
        Err(error) => return vec![format!("internal receipt regex error: {error}")],
    };
    let blocks = blocks
        .captures_iter(&text)
        .filter_map(|capture| capture.get(1).map(|value| value.as_str()))
        .collect::<Vec<_>>();
    if blocks.is_empty() {
        return vec!["docs/RECEIPTS.md: missing fenced json schema block".into()];
    }
    let mut found = BTreeSet::new();
    for block in blocks {
        if let Ok(value) = serde_json::from_str::<JsonValue>(block) {
            collect_json_keys(&value, &mut found);
        }
        for field in RECEIPT_FIELDS {
            let boundary =
                Regex::new(&format!(r"\b{}\b", regex::escape(field))).expect("field regex");
            if boundary.is_match(block) {
                found.insert((*field).to_owned());
            }
        }
    }
    RECEIPT_FIELDS
        .iter()
        .filter(|field| !found.contains(**field))
        .map(|field| format!("docs/RECEIPTS.md: schema block missing required field `{field}`"))
        .collect()
}

fn collect_json_keys(value: &JsonValue, found: &mut BTreeSet<String>) {
    match value {
        JsonValue::Object(object) => {
            for (key, child) in object {
                found.insert(key.clone());
                collect_json_keys(child, found);
            }
        }
        JsonValue::Array(items) => {
            for child in items {
                collect_json_keys(child, found);
            }
        }
        _ => {}
    }
}

fn check_suite_freeze(root: &Path) -> Vec<String> {
    let domains = root.join("domains");
    if !domains.is_dir() {
        return Vec::new();
    }
    let entries = match fs::read_dir(&domains) {
        Ok(entries) => entries,
        Err(error) => return vec![format!("domains: cannot read: {error}")],
    };
    let mut suites = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) if entry.file_type().is_ok_and(|kind| kind.is_dir()) => {
                let suite = entry.path();
                if suite.join("suite.json").is_file() {
                    suites.push(suite);
                }
            }
            Ok(_) => {}
            Err(error) => return vec![format!("domains: cannot read entry: {error}")],
        }
    }
    suites.sort();
    suites
        .into_iter()
        .filter_map(|suite| {
            crate::evaluation::suite::load_suite(&suite)
                .err()
                .map(|error| format!("{}: {error:#}", suite.display()))
        })
        .collect()
}

// The clusters split out of this file. The declarations sit BELOW
// The check registry lives below the pinned self-citation ranges for the same
// reason the rest of this block is here: `scripts/check-control-anchors.py`
// registers four `gates.rs` line spans (`anchor-clause`, `citation-domain`,
// `split-anchor`, `set-skip`) and compares the cited text against this file's
// current lines, so a line added or removed above them reds that gate. Every
// line this row adds is therefore below line 621.
//
// A check is a REGISTRATION: a name, the diagnostic tokens it may refuse with,
// the code it runs and the controls that must redden it. Adding one is a row in
// `check_registry.rs`, not an edit here.
#[path = "check_registry.rs"]
mod check_registry;
#[path = "control_harness.rs"]
mod control_harness;
#[path = "test_count_figures.rs"]
mod test_count_figures;
#[path = "test_counts.rs"]
mod test_counts;

use check_registry::{Verdict, CHECKS};
// `control_counts` and `test_count_figures` reach the fixture writer through
// `super::write`, so the name is imported here and used by the children.
use control_harness::write;

type Gate = fn(&Path) -> Vec<String>;

/// Run every registered static check and return gate-labelled diagnostics.
///
/// A check's own `expect` set classifies its output, so a check that refuses
/// for a reason it is not registered to report is labelled as such instead of
/// being reported as an ordinary refusal. The registry's own defects (a check
/// with no control, a control whose token is not the check's) are attributed
/// to the check that carries them.
pub fn check(root: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, detail) in check_registry::registration_problems() {
        problems.push(format!("FAIL {name}: registry: {detail}"));
    }
    for registered in CHECKS {
        let name = registered.name;
        match Verdict::of(registered, (registered.run)(root)) {
            Verdict::Holds => {}
            Verdict::Refused(details) => {
                for detail in details {
                    problems.push(format!("FAIL {name}: {detail}"));
                }
            }
            Verdict::Unattributed(details) => {
                problems.push(format!(
                    "FAIL {name}: registry: no diagnostic carried a registered \
                     expected-diagnostic token ({}), so this refusal is not the one this \
                     check is registered to report: {details:?}",
                    registered.expect.join("` or `"),
                ));
                for detail in details {
                    problems.push(format!("FAIL {name}: {detail}"));
                }
            }
        }
    }
    problems
}

pub fn run(args: &[String]) -> Result<()> {
    let mut root = None::<PathBuf>;
    let mut controls = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(
                    args.get(index).context("--root requires a path")?,
                ));
            }
            "--controls" => controls = true,
            option => bail!("unknown gates option `{option}`"),
        }
        index += 1;
    }
    let root = root.context("gates requires explicit --root DIR")?;
    if controls {
        return run_controls();
    }
    let problems = check(&root);
    let mut failed = BTreeSet::new();
    for problem in &problems {
        if let Some(name) = problem
            .strip_prefix("FAIL ")
            .and_then(|s| s.split(':').next())
        {
            failed.insert(name.to_owned());
        }
    }
    for registered in CHECKS {
        let name = registered.name;
        if failed.contains(name) {
            println!("FAIL {name}");
            for problem in problems
                .iter()
                .filter(|problem| problem.starts_with(&format!("FAIL {name}:")))
                .take(8)
            {
                println!(
                    "     {}",
                    problem
                        .strip_prefix(&format!("FAIL {name}: "))
                        .unwrap_or(problem)
                );
            }
        } else {
            println!("ok   {name}");
        }
    }
    let (checks, seeded, routes) = check_registry::figures();
    println!(
        "\nregistry: {checks} checks, {seeded} seeded cases, {routes} route cases; every case \
         carries its check's registered expected-diagnostic token, and this line is the source of \
         the two figures the prose quotes"
    );
    if problems.is_empty() {
        println!("gates: green");
        Ok(())
    } else {
        println!("gates: {} check(s) failed", failed.len());
        bail!("static gate suite failed")
    }
}
/// Drive every registered control and require each to redden its own check
/// for its own reason.
///
/// Four ways a case fails, all of them refusals rather than passes:
///
///   * the fixture left the check green (the original `control_red` rule);
///   * the check refused, but with no registered `expect` token — a refusal
///     for a reason it is not registered to report, which the old
///     non-empty-vector test scored as a pass;
///   * the case carries no token, or a token its check does not register;
///   * the case is not labelled with its own check, so it can hide behind
///     another check's name.
///
/// A check that registers no control fails here too, and the same is refused by
/// `check`, so `telos-runtime check` and `telos-runtime check --controls` refuse the same
/// registrations.
fn run_controls() -> Result<()> {
    let mut failures = Vec::new();
    for (name, detail) in check_registry::registration_problems() {
        failures.push(format!("{name}: registry: {detail}"));
    }
    let mut driven = 0;
    for registered in CHECKS {
        for control in registered.controls {
            driven += 1;
            match run_case(registered, control) {
                // `control_red` printed the fixture arm's line already, so only
                // the route arm speaks here: one line per case either way.
                Ok(()) if matches!(control, check_registry::Control::Route { .. }) => println!(
                    "ok   control[{}]: red as required, diagnostic carries `{}`",
                    control.label(),
                    control.expect()
                ),
                Ok(()) => {}
                Err(error) => failures.push(format!("{}: {error:#}", control.label())),
            }
        }
    }
    let (checks, seeded, routes) = check_registry::figures();
    if driven != seeded + routes {
        failures.push(format!(
            "registry: drove {driven} control cases, the registry derives {seeded} seeded and \
             {routes} route"
        ));
    }
    if failures.is_empty() {
        println!(
            "\ncontrols: all red as required — {seeded} seeded and {routes} route cases over \
             {checks} registered checks, every diagnostic carrying its registered token"
        );
        Ok(())
    } else {
        for failure in &failures {
            eprintln!("FAIL control {failure}");
        }
        bail!("{} static-gate control(s) failed", failures.len())
    }
}

/// One case: arm the owning check as the gate `control_harness::control_red`
/// drives, then read back what it observed and demand the token.
fn run_case(registered: &check_registry::Check, control: &check_registry::Control) -> Result<()> {
    match control {
        check_registry::Control::Fixture { setup, .. } => {
            check_registry::arm(registered.run);
            let driven =
                control_harness::control_red(control.label(), *setup, check_registry::teed_gate);
            check_registry::disarm();
            driven?;
            match check_registry::teed(registered) {
                Verdict::Refused(_) => Ok(()),
                Verdict::Unattributed(observed) => bail!(
                    "refused: the seeded fixture did not produce a diagnostic carrying `{}`, \
                     so the check went red for another reason: {observed:?}",
                    control.expect()
                ),
                Verdict::Holds => bail!("passed: the check held on a violating fixture"),
            }
        }
        check_registry::Control::Route { run, .. } => match run(std::path::Path::new(".")) {
            Err(error) if format!("{error:#}").contains(control.expect()) => Ok(()),
            Err(error) => bail!(
                "refused: `{error:#}` does not carry the expected token `{}`",
                control.expect()
            ),
            Ok(()) => bail!("passed: the route control returned Ok on a mutated run"),
        },
    }
}
