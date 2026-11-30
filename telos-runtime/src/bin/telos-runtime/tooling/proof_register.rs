use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use syn::visit::Visit;

const REGISTER: &str = "proof/register.toml";
const SEAM_MAP: &str = "docs/SEAM-MAP.md";

#[derive(Debug, Deserialize)]
struct Register {
    proof_repo: Option<ProofRepo>,
    #[serde(default)]
    core: Vec<CoreRow>,
}

#[derive(Debug, Deserialize)]
struct ProofRepo {
    artifact_sha256: Option<String>,
    commit: Option<String>,
}

#[derive(Debug, Deserialize)]
struct CoreRow {
    function: Option<String>,
    file: Option<String>,
    status: Option<String>,
    controls: Option<Vec<String>>,
    proofs: Option<Vec<String>>,
    artifact_sha256: Option<String>,
    artifact_file: Option<String>,
    proof_repo_commit: Option<String>,
    /// Optional source identity. When supplied it is attributed to this row's
    /// actual Rust file, never to the shared historical proof artifact.
    source_sha256: Option<String>,
    /// The seam this row's decision belongs to, as one of the ids
    /// [`SEAM_MAP`] defines. Absent is a refusal, not a default.
    seam: Option<String>,
}

#[derive(Default)]
struct MarkedFunctions {
    by_name: BTreeMap<String, BTreeSet<String>>,
    parse_problems: Vec<String>,
    /// Markers that decorate no registerable declaration, with the source that
    /// carries them. A marker no gate can key is a marker no row can cover, so
    /// it is refused by name instead of dropped.
    unbound: Vec<String>,
}

/// The register key of a `#[pure_core]` declaration, as this gate and
/// `scripts/proof-register.py` both compute it:
///
/// * a `fn` item — at file level, in a module, or in a function body — keys on
///   its bare `ident`;
/// * a method of an inherent `impl SelfType { .. }` keys on `SelfType::method`,
///   so two same-named methods in different types are two rows rather than one
///   collision;
/// * every other position — a `trait` method, a trait-`impl` method, an
///   `extern` block function, an `impl` with a `for` clause or generics or a
///   qualified or non-path self type, or a marker decorating no `fn` — is
///   **unbound**.
///
/// Both gates agree on that boundary or neither keys the declaration, which is
/// what makes the two implementations interchangeable.
struct PureCoreVisitor<'a> {
    marked: &'a mut MarkedFunctions,
    file: &'a str,
    /// The key each open `impl` block gives its methods, innermost last.
    impl_keys: Vec<ImplKey>,
}

/// The key an enclosing `impl` block gives its methods, or why it gives none.
enum ImplKey {
    /// `impl SelfType { .. }`: its methods key as `SelfType::method`.
    Inherent(String),
    /// No key is derivable; the payload names the reason.
    Unkeyable(&'static str),
}

/// The key `item`'s methods take, or the reason the block admits none. Only the
/// shape a register row can name is accepted: an inherent `impl` over a
/// single-segment path self type with no generics. Everything else is refused
/// rather than guessed at, and `scripts/proof-register.py` refuses it too.
fn impl_key(item: &syn::ItemImpl) -> ImplKey {
    if item.trait_.is_some() {
        return ImplKey::Unkeyable(
            "a trait `impl` method implements a declared interface and has no register key",
        );
    }
    if !item.generics.params.is_empty() {
        return ImplKey::Unkeyable("a generic `impl` has no single-segment self type to key on");
    }
    if item.generics.where_clause.is_some() {
        return ImplKey::Unkeyable("an `impl` with a `where` clause has no register key");
    }
    let syn::Type::Path(self_ty) = item.self_ty.as_ref() else {
        return ImplKey::Unkeyable("an `impl` self type that is not a path has no register key");
    };
    if self_ty.qself.is_some() || self_ty.path.segments.len() != 1 {
        return ImplKey::Unkeyable(
            "an `impl` self type that is not a bare path has no register key",
        );
    }
    let segment = &self_ty.path.segments[0];
    if !matches!(segment.arguments, syn::PathArguments::None) {
        return ImplKey::Unkeyable(
            "an `impl` self type with generic arguments has no register key",
        );
    }
    ImplKey::Inherent(segment.ident.to_string())
}

fn is_marked(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("pure_core"))
}

impl PureCoreVisitor<'_> {
    /// Bind `key` to this source file.
    fn record(&mut self, key: String) {
        self.marked
            .by_name
            .entry(key)
            .or_default()
            .insert(self.file.to_owned());
    }

    /// Refuse a marker this gate cannot key, naming the source and the reason.
    fn refuse(&mut self, reason: &str) {
        self.marked.unbound.push(format!("{}: {reason}", self.file));
    }
}

impl<'ast> Visit<'ast> for PureCoreVisitor<'_> {
    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        if is_marked(&function.attrs) {
            self.record(function.sig.ident.to_string());
        }
        syn::visit::visit_item_fn(self, function);
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        self.impl_keys.push(impl_key(item));
        syn::visit::visit_item_impl(self, item);
        self.impl_keys.pop();
    }

    /// The method of an `impl` block: the declaration `visit_item_fn` cannot
    /// reach, so this is what makes an inherent-impl `#[pure_core]` visible.
    fn visit_impl_item_fn(&mut self, method: &'ast syn::ImplItemFn) {
        if is_marked(&method.attrs) {
            match self.impl_keys.last() {
                Some(ImplKey::Inherent(self_ty)) => {
                    self.record(format!("{self_ty}::{}", method.sig.ident));
                }
                Some(ImplKey::Unkeyable(reason)) => self.refuse(reason),
                None => self.refuse("an `impl` method has no enclosing self type"),
            }
        }
        syn::visit::visit_impl_item_fn(self, method);
    }

    fn visit_trait_item_fn(&mut self, method: &'ast syn::TraitItemFn) {
        if is_marked(&method.attrs) {
            self.refuse("a `trait` method has no register key");
        }
        syn::visit::visit_trait_item_fn(self, method);
    }

    fn visit_foreign_item_fn(&mut self, function: &'ast syn::ForeignItemFn) {
        if is_marked(&function.attrs) {
            self.refuse("an `extern` block function has no register key");
        }
        syn::visit::visit_foreign_item_fn(self, function);
    }
}

fn should_skip(path: &Path) -> bool {
    path.components()
        .any(|part| matches!(part.as_os_str().to_str(), Some("target" | ".git" | ".lake")))
}

fn walk_rust(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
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
            walk_rust(root, &path, files)?;
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == "rs")
            && !should_skip(&path)
            && path.strip_prefix(root).is_ok()
        {
            files.push(path);
        }
    }
    Ok(())
}

fn marked_functions(root: &Path) -> Result<MarkedFunctions> {
    let mut files = Vec::new();
    walk_rust(root, root, &mut files)?;
    files.sort();
    let mut marked = MarkedFunctions::default();
    for file in files {
        let relative = file
            .strip_prefix(root)
            .expect("walk_rust only emits files below root")
            .to_string_lossy()
            .replace('\\', "/");
        let source =
            fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
        let parsed = match syn::parse_file(&source) {
            Ok(parsed) => parsed,
            Err(error) => {
                // An unparsable source file cannot safely establish which
                // functions carry a marker. Fail closed when it contains the
                // marker spelling; otherwise it is unrelated to this check.
                if source.contains("pure_core") {
                    marked.parse_problems.push(format!(
                        "{relative}: cannot parse Rust source while locating #[pure_core]: {error}"
                    ));
                }
                continue;
            }
        };
        PureCoreVisitor {
            marked: &mut marked,
            file: &relative,
            impl_keys: Vec::new(),
        }
        .visit_file(&parsed);
    }
    Ok(marked)
}

fn is_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn is_owed(status: &str) -> bool {
    status.to_ascii_lowercase().contains("owed")
}

fn is_not_extracted(status: &str) -> bool {
    status.to_ascii_lowercase().contains("not extracted")
}

fn clean_relative_file(value: &str) -> bool {
    let path = Path::new(value);
    !path.is_absolute()
        && !path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir | std::path::Component::Prefix(_)
            )
        })
}

/// The seam ids [`SEAM_MAP`] defines: one per `## `<id>`: NAME` heading, in
/// document order. That heading is the only place an id is defined, so a reader
/// and this gate read the same names from the same line.
///
/// An unreadable map, a map with no such heading, and a heading whose id is not
/// lowercase ASCII letters, digits and hyphens are each a refusal. An empty set
/// would be worse than an error here: it would read every row's seam as absent
/// from the map and turn the row check into a pass.
fn seam_ids(root: &Path) -> Result<BTreeSet<String>, String> {
    let path = root.join(SEAM_MAP);
    let text = fs::read_to_string(&path).map_err(|error| {
        format!("{SEAM_MAP}: cannot read the seam map every row's seam is checked against: {error}")
    })?;
    let mut ids = BTreeSet::new();
    let mut malformed = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("## `") else {
            continue;
        };
        let Some((id, tail)) = rest.split_once('`') else {
            continue;
        };
        if !tail.starts_with(": ") {
            continue;
        }
        if id.is_empty()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        {
            malformed.push(id.to_owned());
            continue;
        }
        ids.insert(id.to_owned());
    }
    if !malformed.is_empty() {
        return Err(format!(
            "{SEAM_MAP}: seam id(s) {} are not lowercase letters, digits and hyphens, so no row may cite them",
            malformed.join(", ")
        ));
    }
    if ids.is_empty() {
        return Err(format!(
            "{SEAM_MAP}: defines no seam; a seam is defined by one heading of the shape `## `<id>`: NAME`"
        ));
    }
    Ok(ids)
}

/// Check the source-connected pure-core proof register without invoking Lean.
///
/// Marked declarations are parsed from Rust syntax and keyed the way
/// [`PureCoreVisitor`] documents: a bare `fn` item by its name, an inherent-impl
/// method by `SelfType::method`. Every key is recorded against its source path,
/// and a marker in a position no key names — or with no `fn` at all — is refused
/// rather than skipped. Duplicate names at distinct paths and duplicate rows are
/// rejected instead of silently overwriting a source identity.
///
/// Every row must also name the seam its decision belongs to, as one of the ids
/// [`SEAM_MAP`] defines: a row with no `seam`, or one citing an id the map does
/// not define, is refused by name. The map is read first and its absence is a
/// refusal, so the row check cannot be turned off by deleting the map.
pub fn check(root: &Path) -> Vec<String> {
    let register_path = root.join(REGISTER);
    let text = match fs::read_to_string(&register_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return vec![format!(
                "{REGISTER}: missing the proof register (docs/PROOF.md §2)"
            )];
        }
        Err(error) => return vec![format!("{REGISTER}: cannot read register: {error}")],
    };
    let register: Register = match toml::from_str(&text) {
        Ok(register) => register,
        Err(error) => return vec![format!("{REGISTER}: invalid TOML: {error}")],
    };
    let mut problems = Vec::new();
    match register.proof_repo {
        Some(repo) => {
            if !repo
                .artifact_sha256
                .as_deref()
                .is_some_and(|v| is_hex(v, 64))
            {
                problems.push(format!(
                    "{REGISTER}: [proof_repo].artifact_sha256 is not a sha256"
                ));
            }
            if !repo.commit.as_deref().is_some_and(|v| is_hex(v, 40)) {
                problems.push(format!(
                    "{REGISTER}: [proof_repo].commit is not a full git rev"
                ));
            }
        }
        None => problems.push(format!("{REGISTER}: missing [proof_repo]")),
    }
    if register.core.is_empty() {
        problems.push(format!("{REGISTER}: no [[core]] rows"));
    }
    // Fail closed before the source walk: with no seam map no row's seam can be
    // checked, so the rows are left unchecked and the gate stays red rather than
    // reading the absent map as "nothing to violate".
    let seams = match seam_ids(root) {
        Ok(ids) => ids,
        Err(problem) => {
            problems.push(problem);
            return problems;
        }
    };

    let marked = match marked_functions(root) {
        Ok(marked) => marked,
        Err(error) => {
            problems.push(format!(
                "cannot enumerate Rust source for proof register: {error:#}"
            ));
            return problems;
        }
    };
    problems.extend(marked.parse_problems.iter().cloned());
    problems.extend(marked.unbound.iter().cloned());
    for (name, paths) in &marked.by_name {
        if paths.len() > 1 {
            problems.push(format!(
                "#[pure_core] function `{name}` has conflicting source files: {}",
                paths.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }

    let mut rows_by_name: BTreeMap<String, Vec<&CoreRow>> = BTreeMap::new();
    for (index, row) in register.core.iter().enumerate() {
        let Some(name) = row
            .function
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        else {
            problems.push(format!("{REGISTER}: [[core]] #{index} has no `function`"));
            continue;
        };
        rows_by_name.entry(name.to_owned()).or_default().push(row);
        let status = row.status.as_deref().unwrap_or("").trim();
        let owed = is_owed(status);
        let not_extracted = is_not_extracted(status);
        let artifact_hash = row.artifact_sha256.as_deref().unwrap_or("").trim();
        if not_extracted {
            if artifact_hash != "owed" {
                problems.push(format!(
                    "{REGISTER}: row `{name}` is not extracted and MUST carry artifact_sha256 = \"owed\" (never a borrowed hash)"
                ));
            }
        } else {
            if !is_hex(artifact_hash, 64) {
                problems.push(format!(
                    "{REGISTER}: row `{name}` has no proof artifact hash (artifact_sha256)"
                ));
            }
            if !row
                .proof_repo_commit
                .as_deref()
                .is_some_and(|value| is_hex(value.trim(), 40))
            {
                problems.push(format!("{REGISTER}: row `{name}` has no proof-repo commit"));
            }
            if !owed && row.proofs.as_ref().is_none_or(Vec::is_empty) {
                problems.push(format!("{REGISTER}: row `{name}` proves nothing"));
            }
        }
        if status.is_empty() {
            problems.push(format!("{REGISTER}: row `{name}` has no status"));
        }
        match row.seam.as_deref().map(str::trim) {
            None | Some("") => problems.push(format!(
                "{REGISTER}: row `{name}` names no seam; every row carries `seam = \"<id>\"` with an id {SEAM_MAP} defines"
            )),
            Some(seam) if !seams.contains(seam) => problems.push(format!(
                "{REGISTER}: row `{name}` names seam `{seam}`, which {SEAM_MAP} does not define (it defines: {})",
                seams.iter().cloned().collect::<Vec<_>>().join(", ")
            )),
            Some(_) => {}
        }
        if row.controls.as_ref().is_none_or(Vec::is_empty) {
            problems.push(format!("{REGISTER}: row `{name}` has no control"));
        }
        match row.file.as_deref() {
            Some(file) if !clean_relative_file(file) => {
                problems.push(format!(
                    "{REGISTER}: row `{name}` has unsafe source path `{file}`"
                ));
            }
            Some(file) if !root.join(file).is_file() => {
                problems.push(format!(
                    "{REGISTER}: row `{name}` names a missing file `{file}`"
                ));
            }
            Some(file) => {
                if let Some(paths) = marked.by_name.get(name) {
                    if paths.len() == 1 && !paths.contains(&file.replace('\\', "/")) {
                        problems.push(format!(
                            "{REGISTER}: row `{name}` source `{file}` conflicts with marked source `{}`",
                            paths.iter().next().expect("one source path")
                        ));
                    }
                }
                if let Some(expected) = row.source_sha256.as_deref() {
                    let source_path = root.join(file);
                    match fs::read(&source_path) {
                        Ok(bytes) => {
                            let actual = telos_core::store::sha256_hex(&bytes);
                            if !is_hex(expected, 64) || expected != actual {
                                problems.push(format!(
                                    "{REGISTER}: row `{name}` source_sha256 does not match `{file}`"
                                ));
                            }
                        }
                        Err(error) => problems.push(format!(
                            "{REGISTER}: row `{name}` source `{file}` cannot be read for source_sha256: {error}"
                        )),
                    }
                }
            }
            None => {
                problems.push(format!(
                    "{REGISTER}: row `{name}` has no `file` source path"
                ));
            }
        }
        if let Some(artifact_file) = row.artifact_file.as_deref() {
            if !clean_relative_file(artifact_file) {
                problems.push(format!(
                    "{REGISTER}: row `{name}` has unsafe artifact path `{artifact_file}`"
                ));
            } else {
                let artifact_path = root.join(artifact_file);
                match fs::read(&artifact_path) {
                    Ok(bytes) => {
                        let actual = telos_core::store::sha256_hex(&bytes);
                        if !is_hex(artifact_hash, 64) || artifact_hash != actual {
                            problems.push(format!(
                                "{REGISTER}: row `{name}` artifact_sha256 does not match `{artifact_file}`"
                            ));
                        }
                    }
                    Err(error) => problems.push(format!(
                        "{REGISTER}: row `{name}` artifact `{artifact_file}` cannot be read: {error}"
                    )),
                }
            }
        }
    }
    for (name, rows) in &rows_by_name {
        if rows.len() > 1 {
            let files = rows
                .iter()
                .filter_map(|row| row.file.as_deref())
                .collect::<BTreeSet<_>>();
            problems.push(format!(
                "{REGISTER}: duplicate row for `{name}`{}",
                if files.len() > 1 {
                    format!(
                        " with conflicting files: {}",
                        files.into_iter().collect::<Vec<_>>().join(", ")
                    )
                } else {
                    String::new()
                }
            ));
        }
    }
    for (name, paths) in &marked.by_name {
        if !rows_by_name.contains_key(name) {
            for path in paths {
                problems.push(format!(
                    "{path}: `{name}` is #[pure_core] but has no row in {REGISTER}"
                ));
            }
        }
    }
    for name in rows_by_name.keys() {
        if !marked.by_name.contains_key(name) {
            problems.push(format!(
                "{REGISTER}: row `{name}` has no #[pure_core] marker in the tree"
            ));
        }
    }
    problems
}
