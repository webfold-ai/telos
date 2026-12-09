//! One typed, layered, provenance-carrying configuration (W30).
//!
//! The CLI and the (later) Settings overlay call the same pure core:
//! [`merge_effective`] resolves layers, [`edit::apply_edit`] is a pure text edit,
//! and [`load_layers`] is the only I/O. Nothing here writes a secret.
//!
//! Layers (lowest → highest): built-in defaults → user
//! `~/.intent/config.toml` → project `.intent/config.toml` → local
//! `.intent/config.local.toml` → `--set`.

pub mod edit;
pub mod events;
pub mod import;
pub mod merge;
pub mod model;
pub mod roles;
pub mod secret;

use std::path::{Path, PathBuf};

pub use edit::{apply_edit, apply_unset, parse_set_arg, render_entry, ConfigEdit};
pub use events::{config_change, is_boundary, Actor, ConfigChange};
pub use import::{import, ImportDiff, ImportTool, Verdict};
pub use merge::{
    edit_distance, merge_effective, nearest_key, parse_path, render_leaf, Effective, Layer,
    LayerEntry, LayerId, LeafVal, Patch, Provenance, Shadow,
};
pub use model::{defaults, validate, Settings, DEFAULTS_VERSION, DEFAULT_TOML, SCHEMA_VERSION};
pub use roles::{resolve_role, RoleError, POLICY_ROLE, ROLE_NAMES};
pub use secret::{scan_literal_secrets, REDACTED};

/// A configuration error with the location needed to fix it. `Display` renders
/// `file:line:col: message; did you mean \`x\`?` so a typo is attributable.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigError {
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub col: Option<usize>,
    pub key: Option<String>,
    /// Boxed so `ConfigError` stays small enough for cheap `Result` returns.
    pub message: Box<str>,
    pub suggestion: Option<String>,
}

impl ConfigError {
    pub fn semantic(message: impl Into<Box<str>>) -> Self {
        Self {
            file: None,
            line: None,
            col: None,
            key: None,
            message: message.into(),
            suggestion: None,
        }
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn with_file(mut self, file: &Path) -> Self {
        self.file = Some(file.to_path_buf());
        self
    }

    /// The literal-secret error: names the key and points at the reference form.
    pub fn literal_secret(path: &str, file: &Path, line: Option<usize>) -> Self {
        Self {
            file: Some(file.to_path_buf()),
            line,
            col: None,
            key: Some(path.to_string()),
            message: format!(
                "literal secret at `{path}`; configuration takes a reference \
                 (e.g. {{ source = \"env\", name = \"VAR\" }}), never a value"
            )
            .into(),
            suggestion: None,
        }
    }
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{}", file.display())?;
            match (self.line, self.col) {
                (Some(line), Some(col)) => write!(f, ":{line}:{col}: ")?,
                (Some(line), None) => write!(f, ":{line}: ")?,
                _ => write!(f, ": ")?,
            }
        }
        write!(f, "{}", self.message.as_ref())?;
        if let Some(suggestion) = &self.suggestion {
            write!(f, "; did you mean `{suggestion}`?")?;
        }
        Ok(())
    }
}

impl std::error::Error for ConfigError {}

fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let line = text[..offset].bytes().filter(|b| *b == b'\n').count() + 1;
    let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    (line, offset - line_start + 1)
}

fn backticked(message: &str) -> Vec<String> {
    message
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// Map a `toml` deserialization error to a [`ConfigError`], adding the
/// edit-distance suggestion for an unknown field.
fn map_toml_error(error: &toml::de::Error, text: &str) -> ConfigError {
    let message = error.message().to_string();
    let (line, col) = error
        .span()
        .map(|s| line_col(text, s.start))
        .unwrap_or((0, 0));
    if message.starts_with("unknown field") {
        let names = backticked(&message);
        let unknown = names.first().cloned().unwrap_or_default();
        let known: Vec<String> = names.into_iter().skip(1).collect();
        return ConfigError {
            file: None,
            line: (line != 0).then_some(line),
            col: (col != 0).then_some(col),
            key: Some(unknown.clone()),
            message: format!("unknown key `{unknown}`").into(),
            suggestion: nearest_key(&unknown, &known),
        };
    }
    ConfigError {
        file: None,
        line: (line != 0).then_some(line),
        col: (col != 0).then_some(col),
        key: None,
        message: message.into(),
        suggestion: None,
    }
}

/// Parse a document strictly: literal secrets first, then typed TOML with
/// `deny_unknown_fields`, then semantic checks. Pure over `text`.
pub fn parse_strict(text: &str, file: &Path) -> Result<Settings, ConfigError> {
    let doc: toml_edit::Document<String> =
        text.parse()
            .map_err(|e: toml_edit::TomlError| ConfigError {
                file: Some(file.to_path_buf()),
                line: e.span().map(|s| line_col(text, s.start).0),
                col: e.span().map(|s| line_col(text, s.start).1),
                key: None,
                message: e.message().to_string().into(),
                suggestion: None,
            })?;
    if let Some(first) = secret::scan_literal_secrets(doc.as_table(), text, file)
        .into_iter()
        .next()
    {
        return Err(first);
    }
    let settings: Settings =
        toml::from_str(text).map_err(|e| map_toml_error(&e, text).with_file(file))?;
    model::validate(&settings).map_err(|e| e.with_file(file))?;
    Ok(settings)
}

/// Strict parse with no file (the compiled-in defaults).
pub fn parse_strict_no_file(text: &str) -> Result<Settings, ConfigError> {
    parse_strict(text, Path::new("<defaults>"))
}

fn leaf_from_edit(value: &toml_edit::Value) -> Result<LeafVal, ConfigError> {
    Ok(match value {
        toml_edit::Value::String(s) => LeafVal::Str(s.value().to_string()),
        toml_edit::Value::Integer(i) => LeafVal::Int(*i.value()),
        toml_edit::Value::Float(f) => LeafVal::Float(*f.value()),
        toml_edit::Value::Boolean(b) => LeafVal::Bool(*b.value()),
        toml_edit::Value::Datetime(d) => LeafVal::Datetime(d.value().to_string()),
        toml_edit::Value::Array(array) => {
            let mut items = Vec::with_capacity(array.len());
            for element in array.iter() {
                if let toml_edit::Value::InlineTable(_) = element {
                    return Err(ConfigError::semantic(
                        "arrays of tables are not supported as leaves",
                    ));
                }
                items.push(leaf_from_edit(element)?);
            }
            LeafVal::List(items)
        }
        toml_edit::Value::InlineTable(_) => {
            return Err(ConfigError::semantic("a bare table is not a leaf"))
        }
    })
}

fn flatten_value(
    path: &str,
    value: &toml_edit::Value,
    line: Option<usize>,
    out: &mut Vec<LayerEntry>,
) -> Result<(), ConfigError> {
    if let toml_edit::Value::InlineTable(table) = value {
        for (key, child) in table.iter() {
            flatten_value(&format!("{path}.{key}"), child, line, out)?;
        }
        return Ok(());
    }
    out.push(LayerEntry {
        path: path.to_string(),
        patch: Patch::Set(leaf_from_edit(value)?),
        line,
    });
    Ok(())
}

fn flatten_table(
    table: &toml_edit::Table,
    prefix: &str,
    text: &str,
    out: &mut Vec<LayerEntry>,
) -> Result<(), ConfigError> {
    for (key, item) in table.iter() {
        let path = if prefix.is_empty() {
            key.to_string()
        } else {
            format!("{prefix}.{key}")
        };
        if path == "schema_version" {
            continue;
        }
        let line = table
            .key(key)
            .and_then(|k| k.span())
            .map(|s| line_col(text, s.start).0);
        match item {
            toml_edit::Item::Table(child) => flatten_table(child, &path, text, out)?,
            toml_edit::Item::Value(value) => flatten_value(&path, value, line, out)?,
            toml_edit::Item::ArrayOfTables(_) => {
                return Err(ConfigError::semantic(format!(
                    "{path}: arrays of tables are not supported"
                )))
            }
            toml_edit::Item::None => {}
        }
    }
    Ok(())
}

/// Flatten a parsed root table to `(path, Set(value), line)` entries, skipping
/// the `schema_version` metadata key. Pure.
pub fn flatten_document(
    table: &toml_edit::Table,
    text: &str,
) -> Result<Vec<LayerEntry>, ConfigError> {
    let mut out = Vec::new();
    flatten_table(table, "", text, &mut out)?;
    Ok(out)
}

/// The built-in defaults as a layer, with `defaults_version` provenance.
pub fn defaults_layer() -> Result<Layer, ConfigError> {
    let doc: toml_edit::Document<String> =
        DEFAULT_TOML.parse().map_err(|e: toml_edit::TomlError| {
            ConfigError::semantic(format!("built-in defaults are not valid TOML: {e}"))
        })?;
    Ok(Layer {
        id: LayerId::Defaults,
        file: None,
        entries: flatten_document(doc.as_table(), DEFAULT_TOML)?,
    })
}

/// Parse one layer file (or `--set` text) into a mergeable [`Layer`].
pub fn parse_layer(id: LayerId, file: Option<&Path>, text: &str) -> Result<Layer, ConfigError> {
    parse_strict(text, file.unwrap_or_else(|| Path::new("<inline>")))?;
    let doc: toml_edit::Document<String> = text
        .parse()
        .map_err(|e: toml_edit::TomlError| ConfigError::semantic(format!("parse: {e}")))?;
    let entries = flatten_document(doc.as_table(), text)?;
    Ok(Layer {
        id,
        file: file.map(Path::to_path_buf),
        entries,
    })
}

/// The user config path (`~/.intent/config.toml`). One obvious home beside the
/// project's own `.intent/`, so an operator knows where intent keeps its things
/// without reading a manual: `~/.intent` for this user, `<work>/.intent` for this
/// project.
pub fn user_path(home: &Path) -> PathBuf {
    home.join(".intent/config.toml")
}

/// The shared project config path (`.intent/config.toml`).
pub fn project_path(workdir: &Path) -> PathBuf {
    workdir.join(".intent/config.toml")
}

/// The git-ignored local override path (`.intent/config.local.toml`).
pub fn local_path(workdir: &Path) -> PathBuf {
    workdir.join(".intent/config.local.toml")
}

/// Inputs for the only I/O in the loader.
#[derive(Clone, Debug, Default)]
pub struct LoadOptions {
    pub workdir: PathBuf,
    pub home: PathBuf,
    /// Raw `--set key=value` / `key+=value` / `key=null` arguments.
    pub sets: Vec<String>,
}

/// Load the layer stack from disk and merge it. Missing files are skipped; a
/// present-but-invalid file is a hard error.
pub fn load_layers(options: &LoadOptions) -> Result<Effective, ConfigError> {
    load_layers_with(options, None)
}

/// As [`load_layers`], but one file layer's text is supplied in memory instead of
/// read from disk. Used by `telos-runtime config set` to validate the *resulting*
/// effective config before writing anything.
pub fn load_layers_with(
    options: &LoadOptions,
    override_layer: Option<(LayerId, String)>,
) -> Result<Effective, ConfigError> {
    let mut layers = vec![defaults_layer()?];
    let files = [
        (LayerId::User, user_path(&options.home)),
        (LayerId::Project, project_path(&options.workdir)),
        (LayerId::Local, local_path(&options.workdir)),
    ];
    for (id, path) in files {
        if let Some((override_id, text)) = &override_layer {
            if *override_id == id {
                layers.push(parse_layer(id, Some(&path), text)?);
                continue;
            }
        }
        if !path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|e| ConfigError {
            file: Some(path.clone()),
            line: None,
            col: None,
            key: None,
            message: format!("read: {e}").into(),
            suggestion: None,
        })?;
        layers.push(parse_layer(id, Some(&path), &text)?);
    }
    if !options.sets.is_empty() {
        let mut parsed = Vec::with_capacity(options.sets.len());
        for raw in &options.sets {
            parsed.push(edit::parse_set_arg(raw, LayerId::Session, Actor::Cli)?);
        }
        validate_session_edits(&parsed)?;
        let entries = parsed
            .into_iter()
            .map(|edit| LayerEntry {
                path: edit.key,
                patch: edit.patch,
                line: None,
            })
            .collect();
        layers.push(Layer {
            id: LayerId::Session,
            file: None,
            entries,
        });
    }
    let effective = merge_effective(&layers)?;
    validate_effective(&effective)?;
    Ok(effective)
}

/// Validate the `--set` (session) layer through the same strict path a file
/// layer takes: unknown key is a hard error with a suggestion, a type error is
/// refused, and a literal secret is refused. Pure over the edits.
fn validate_session_edits(edits: &[ConfigEdit]) -> Result<(), ConfigError> {
    for parsed in edits {
        match edit::render_entry(&parsed.key, &parsed.patch)? {
            Some(text) => {
                parse_strict(&text, Path::new("<set>"))?;
            }
            None => {
                // `key=null` has no value to type-check, but an unknown key is
                // still unknown. A string probe trips `unknown key` without
                // imposing the key's real type.
                let probe = edit::render_entry(
                    &parsed.key,
                    &Patch::Set(LeafVal::Str("probe".to_string())),
                )?
                .unwrap_or_default();
                if let Err(err) = parse_strict(&probe, Path::new("<set>")) {
                    if err.message.starts_with("unknown key") {
                        return Err(err);
                    }
                }
            }
        }
    }
    Ok(())
}

/// Role-format checks over the resolved tree (every `model.roles.*` key has a
/// value here, unlike in a single layer file).
pub fn validate_effective(effective: &Effective) -> Result<(), ConfigError> {
    for role in [
        "policy",
        "proposer",
        "critic",
        "analyst",
        "summarize",
        "classify",
    ] {
        let path = format!("model.roles.{role}");
        let text = match effective.get(&path) {
            Some(LeafVal::Str(s)) => s.clone(),
            Some(other) => {
                return Err(ConfigError::semantic(format!(
                    "model.roles.{role}: expected a string, found {other}"
                ))
                .with_key(path))
            }
            None => continue,
        };
        if let Some(message) = model::role_error(role, &text) {
            return Err(ConfigError::semantic(message).with_key(path));
        }
    }
    Ok(())
}

/// The merged key the logging level lives at. Named once so the resolver, its
/// errors and any reader cannot spell it two ways.
pub const LOG_LEVEL_KEY: &str = "log.level";

/// One name → [`model::LogLevel`] definition, shared by every source that names
/// a level: `--log-level`, `INTENT_LOG_LEVEL` and `[log] level`. The name is
/// deserialized through the schema enum rather than matched against a local list,
/// so the accepted set cannot differ per source; the name is not canonicalised,
/// so `Info` is refused exactly as `--format` refuses `JSON`.
pub fn parse_log_level(name: &str) -> Result<model::LogLevel, ConfigError> {
    serde_json::from_value(serde_json::Value::String(name.to_string())).map_err(|_| {
        ConfigError::semantic(format!(
            "unknown log level {name:?} (error|warn|info|debug|trace)"
        ))
    })
}

/// The logging level the resolved config asks for, or a refusal naming the value.
///
/// This is the merged-tree guard, downstream of the per-file strict parse: every
/// layer file is deserialized into [`Settings`], so a name outside the vocabulary
/// is already refused there with `file:line:col`. What this adds is the check on
/// the tree itself, which is typed separately from any file — a value that
/// reached the merge as a leaf, or an absent key, is refused here rather than
/// defaulted. The defaults layer always sets the key, so an absent one is a
/// hand-built tree, and [`resolve_role`] sets the same precedent for a key the
/// config never resolved.
pub fn resolve_log_level(effective: &Effective) -> Result<model::LogLevel, ConfigError> {
    match effective.get(LOG_LEVEL_KEY) {
        Some(LeafVal::Str(name)) => parse_log_level(name).map_err(|e| e.with_key(LOG_LEVEL_KEY)),
        Some(other) => Err(ConfigError::semantic(format!(
            "{LOG_LEVEL_KEY}: expected a string, found {other}"
        ))
        .with_key(LOG_LEVEL_KEY)),
        None => Err(ConfigError::semantic(format!(
            "{LOG_LEVEL_KEY} is not set in the effective config"
        ))
        .with_key(LOG_LEVEL_KEY)),
    }
}

/// Convenience: load from `HOME` and a work directory.
pub fn load_from(workdir: &Path, sets: &[String]) -> Result<Effective, ConfigError> {
    let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    load_layers(&LoadOptions {
        workdir: workdir.to_path_buf(),
        home,
        sets: sets.to_vec(),
    })
}

/// The machine-readable schema: every effective key, its type, default and merge
/// rule, generated from the versioned defaults so it cannot drift.
pub fn schema_json() -> Result<serde_json::Value, ConfigError> {
    let layer = defaults_layer()?;
    let mut keys = Vec::new();
    for entry in &layer.entries {
        if let Patch::Set(value) = &entry.patch {
            let (kind, merge) = match value {
                LeafVal::Str(_) => ("string", "replace"),
                LeafVal::Int(_) => ("integer", "replace"),
                LeafVal::Float(_) => ("float", "replace"),
                LeafVal::Bool(_) => ("boolean", "replace"),
                LeafVal::Datetime(_) => ("datetime", "replace"),
                LeafVal::List(_) => ("array", "replace (append with +=)"),
            };
            keys.push(serde_json::json!({
                "path": entry.path,
                "type": kind,
                "default": value.to_string(),
                "merge": merge,
                "boundary": is_boundary(&entry.path),
            }));
        }
    }
    Ok(serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "defaults_version": DEFAULTS_VERSION,
        "layers": ["default", "user", "project", "local", "set"],
        "settings": keys,
    }))
}

#[cfg(test)]
mod log_level_tests {
    use super::merge::{Layer, LayerEntry, LayerId, Patch};
    use super::*;

    /// A merged tree whose `log.level` is `value`, placed over the built-in
    /// defaults. Built as a [`Layer`] rather than parsed from text on purpose:
    /// `parse_strict` already refuses an unknown name, so this is the only way to
    /// reach the resolver with a value the per-file parse could not have let
    /// through — which is exactly the population this guard exists for.
    fn merged_with(value: LeafVal) -> Effective {
        let mut layers = vec![defaults_layer().expect("built-in defaults parse")];
        layers.push(Layer {
            id: LayerId::Project,
            file: None,
            entries: vec![LayerEntry {
                path: LOG_LEVEL_KEY.to_string(),
                patch: Patch::Set(value),
                line: None,
            }],
        });
        merge_effective(&layers).expect("merge")
    }

    fn merged_with_name(name: &str) -> Effective {
        merged_with(LeafVal::Str(name.to_string()))
    }

    /// The canonical vocabulary and nothing else, and the defaults resolve to the
    /// schema default rather than to a level this function chose.
    #[test]
    fn resolve_log_level_reads_the_canonical_vocabulary_and_the_schema_default() {
        for (name, level) in [
            ("error", model::LogLevel::Error),
            ("warn", model::LogLevel::Warn),
            ("info", model::LogLevel::Info),
            ("debug", model::LogLevel::Debug),
            ("trace", model::LogLevel::Trace),
        ] {
            assert_eq!(
                resolve_log_level(&merged_with_name(name)).expect(name),
                level,
                "the merged level {name:?} did not resolve to itself"
            );
        }
        let defaults = merge_effective(&[defaults_layer().expect("built-in defaults parse")])
            .expect("defaults merge");
        assert_eq!(
            resolve_log_level(&defaults).expect("defaults resolve"),
            model::LogLevel::default()
        );
    }

    /// INTENT-P1-T7 CONTROL (C-P1-T7-B): a name outside the vocabulary that
    /// reached the merged tree is a typed error naming the value — NOT a silent
    /// `LogLevel::default()`. A caller that reads a level it was never asked for
    /// would run at a filter nobody chose.
    #[test]
    fn resolve_log_level_refuses_an_unknown_merged_value_instead_of_defaulting() {
        for name in ["tracee", "Info", "INFO", "verbose", "off", "5", ""] {
            let err = resolve_log_level(&merged_with_name(name))
                .expect_err(&format!("{name:?} MUST be refused"));
            let message = err.to_string();
            assert!(
                message.contains("unknown log level"),
                "{name:?}: not a level diagnostic: {message}"
            );
            assert_eq!(
                err.key.as_deref(),
                Some(LOG_LEVEL_KEY),
                "{name:?}: {message}"
            );
            if !name.is_empty() {
                assert!(
                    message.contains(name),
                    "{name:?}: the diagnostic does not name the value: {message}"
                );
            }
        }
    }

    /// A key the merge left untyped, and a key it never set, are refusals rather
    /// than defaults: the resolver has no second guess to fall back on.
    #[test]
    fn resolve_log_level_refuses_an_untyped_or_unset_value() {
        let err =
            resolve_log_level(&merged_with(LeafVal::Int(5))).expect_err("an int is not a level");
        assert!(err.to_string().contains("expected a string"), "{err}");
        assert_eq!(err.key.as_deref(), Some(LOG_LEVEL_KEY), "{err}");

        let err =
            resolve_log_level(&Effective::default()).expect_err("an absent key is not a level");
        assert!(err.to_string().contains("is not set"), "{err}");
        assert_eq!(err.key.as_deref(), Some(LOG_LEVEL_KEY), "{err}");
    }

    /// A layer file naming an unknown level is refused by the strict parse that
    /// every file already goes through, with the location that fixes it. This is
    /// the upstream half of the guard: the CLI reaches it through
    /// `load_layers`, and this test is what shows the file path is not a
    /// loophole around [`resolve_log_level`].
    #[test]
    fn a_layer_file_naming_an_unknown_level_is_refused_with_its_location() {
        let file = Path::new("config.toml");
        let err = parse_strict("[log]\nlevel = \"tracee\"\n", file).expect_err("refused");
        let message = err.to_string();
        assert!(
            message.contains("tracee"),
            "the value is not named: {message}"
        );
        assert_eq!(err.file.as_deref(), Some(file), "{message}");
        assert_eq!(err.line, Some(2), "{message}");
    }
}
