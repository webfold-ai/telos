//! `telos-runtime config` — the CLI mirror of the settings core (W30 T2).
//!
//! The CLI and the (later) Settings overlay call the same pure core, so the two
//! cannot drift. Every command that can change behaviour emits one
//! `config_change` per changed key to `.intent/config-events.jsonl`; boundary
//! keys also print their receipt id.

use std::path::{Path, PathBuf};

use telos_core::settings::events::{config_change, Actor, ConfigChange};
use telos_core::settings::secret::{is_secret_value_path, looks_like_secret, REDACTED};
use telos_core::settings::{
    apply_edit, apply_unset, import, is_boundary, load_layers, load_layers_with, parse_layer,
    parse_set_arg, render_leaf, schema_json, ConfigEdit, ConfigError, ImportTool, LayerId, LeafVal,
    LoadOptions, Patch,
};

const OK: i32 = 0;
const ERR: i32 = 1;
const USAGE: i32 = 2;

/// Entry point for `telos-runtime config …`.
pub fn run(args: &[String]) -> i32 {
    let Some(sub) = args.first().map(String::as_str) else {
        usage();
        return USAGE;
    };
    let rest = &args[1..];
    let result = match sub {
        "show" => show(rest),
        "get" => get(rest),
        "set" => set(rest),
        "unset" => unset(rest),
        "edit" => edit(rest),
        "validate" => validate(rest),
        "schema" => schema(),
        "sources" => sources(rest),
        "import" => import_cmd(rest),
        "help" | "--help" | "-h" => {
            usage();
            return OK;
        }
        other => {
            eprintln!("telos-runtime: unknown config subcommand {other:?}");
            usage();
            return USAGE;
        }
    };
    match result {
        Ok(()) => OK,
        Err(e) => {
            eprintln!("telos-runtime: {e}");
            ERR
        }
    }
}

fn usage() {
    eprintln!(
        "telos-runtime config <subcommand>\n\
         \n\
         show [--provenance] [--json] [--set k=v]…   effective config\n\
         get <key> [--set k=v]…                     one value + provenance\n\
         set <key> <value> [--layer user|project|local]\n\
         unset <key> [--layer user|project|local]\n\
         edit                                       open $EDITOR on the user file\n\
         validate [--file PATH] [--set k=v]…\n\
         schema                                     machine-readable schema\n\
         sources                                    layer stack and file status\n\
         import opencode|claude-code|codex [--dry-run|--apply]"
    );
}

#[derive(Default)]
struct Opts {
    provenance: bool,
    json: bool,
    dry_run: bool,
    apply: bool,
    layer: Option<String>,
    file: Option<String>,
    work: Option<String>,
    sets: Vec<String>,
    positionals: Vec<String>,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--provenance" => o.provenance = true,
            "--json" => o.json = true,
            "--dry-run" => o.dry_run = true,
            "--apply" => o.apply = true,
            "--layer" | "--file" | "--work" | "--set" => {
                let flag = args[i].clone();
                let Some(value) = args.get(i + 1) else {
                    return Err(format!("missing value for {flag}"));
                };
                match flag.as_str() {
                    "--layer" => o.layer = Some(value.clone()),
                    "--file" => o.file = Some(value.clone()),
                    "--work" => o.work = Some(value.clone()),
                    _ => o.sets.push(value.clone()),
                }
                i += 2;
                continue;
            }
            other if other.starts_with('-') => return Err(format!("unknown argument {other}")),
            other => o.positionals.push(other.to_string()),
        }
        i += 1;
    }
    Ok(o)
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn workdir(o: &Opts) -> PathBuf {
    PathBuf::from(o.work.clone().unwrap_or_else(|| ".".into()))
}

fn load_options(o: &Opts) -> LoadOptions {
    LoadOptions {
        workdir: workdir(o),
        home: home(),
        sets: o.sets.clone(),
    }
}

fn parse_layer_name(name: &str) -> Result<LayerId, ConfigError> {
    LayerId::parse(name).ok_or_else(|| {
        ConfigError::semantic(format!("unknown layer {name:?} (user|project|local)"))
    })
}

fn layer_path(id: LayerId, work: &Path) -> PathBuf {
    let h = home();
    match id {
        LayerId::User => telos_core::settings::user_path(&h),
        LayerId::Project => telos_core::settings::project_path(work),
        LayerId::Local => telos_core::settings::local_path(work),
        LayerId::Defaults | LayerId::Session => h,
    }
}

fn leaf_json(path: &str, value: &LeafVal) -> serde_json::Value {
    match value {
        LeafVal::Str(s) => {
            if is_secret_value_path(path) || looks_like_secret(s) {
                serde_json::Value::String(REDACTED.to_string())
            } else {
                serde_json::Value::String(s.clone())
            }
        }
        LeafVal::Int(i) => serde_json::Value::from(*i),
        LeafVal::Float(f) => serde_json::Value::from(*f),
        LeafVal::Bool(b) => serde_json::Value::from(*b),
        LeafVal::Datetime(d) => serde_json::Value::String(d.clone()),
        LeafVal::List(items) => {
            serde_json::Value::Array(items.iter().map(|v| leaf_json(path, v)).collect())
        }
    }
}

fn show(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    let effective = load_layers(&load_options(&o))?;
    if o.json {
        let mut values = serde_json::Map::new();
        let mut provenance = serde_json::Map::new();
        for (path, value) in &effective.values {
            values.insert(path.clone(), leaf_json(path, value));
            if let Some(p) = effective.provenance.get(path) {
                provenance.insert(
                    path.clone(),
                    serde_json::json!({
                        "layer": p.layer.as_str(),
                        "file": p.file.as_ref().map(|f| f.display().to_string()),
                        "line": p.line,
                    }),
                );
            }
        }
        let doc = serde_json::json!({
            "schema_version": telos_core::settings::SCHEMA_VERSION,
            "defaults_version": telos_core::settings::DEFAULTS_VERSION,
            "values": values,
            "provenance": provenance,
        });
        let text = serde_json::to_string_pretty(&doc)
            .map_err(|e| ConfigError::semantic(format!("serialize config: {e}")))?;
        println!("{text}");
    } else if o.provenance {
        print!("{}", effective.render_provenance());
    } else {
        print!("{}", effective.render_plain());
    }
    Ok(())
}

fn get(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    let key = o
        .positionals
        .first()
        .ok_or_else(|| ConfigError::semantic("get requires <key>"))?;
    let effective = load_layers(&load_options(&o))?;
    match effective.get(key) {
        Some(value) => {
            let prov = effective
                .provenance
                .get(key)
                .map(ToString::to_string)
                .unwrap_or_default();
            let rendered = render_leaf(key, value);
            println!("{key} = {rendered}  ← {prov}");
            Ok(())
        }
        None => {
            let err = unknown_key(key);
            Err(err)
        }
    }
}

fn unknown_key(key: &str) -> ConfigError {
    let schema = schema_json().unwrap_or(serde_json::Value::Null);
    let paths: Vec<String> = schema["settings"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|k| k["path"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let suggestion = telos_core::settings::nearest_key(key, &paths);
    ConfigError {
        file: None,
        line: None,
        col: None,
        key: Some(key.to_string()),
        message: format!("unknown key `{key}`").into(),
        suggestion,
    }
}

fn coerce_value(raw: &str) -> String {
    let t = raw.trim();
    if t == "null"
        || t == "true"
        || t == "false"
        || t.starts_with('"')
        || t.starts_with('\'')
        || t.starts_with('[')
        || t.starts_with('{')
        || t.parse::<f64>().is_ok()
    {
        t.to_string()
    } else {
        format!("{t:?}")
    }
}

fn set(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    if o.positionals.len() != 2 {
        return Err(ConfigError::semantic(
            "set requires <key> <value> (quote list values, e.g. '[\"a\"]')",
        ));
    }
    let raw_key = &o.positionals[0];
    let (key, append) = match raw_key.strip_suffix('+') {
        Some(k) => (k.to_string(), true),
        None => (raw_key.clone(), false),
    };
    let value = coerce_value(&o.positionals[1]);
    let spec = if append {
        format!("{key}+={value}")
    } else {
        format!("{key}={value}")
    };
    let layer = parse_layer_name(o.layer.as_deref().unwrap_or("user"))?;
    if matches!(layer, LayerId::Defaults | LayerId::Session) {
        return Err(ConfigError::semantic(
            "set writes user|project|local; use --set for a session value",
        ));
    }
    let edit = parse_set_arg(&spec, layer, Actor::Cli)?;
    write_edit(&o, layer, &edit)
}

fn unset(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    let key = o
        .positionals
        .first()
        .ok_or_else(|| ConfigError::semantic("unset requires <key>"))?
        .clone();
    let layer = parse_layer_name(o.layer.as_deref().unwrap_or("user"))?;
    if matches!(layer, LayerId::Defaults | LayerId::Session) {
        return Err(ConfigError::semantic("unset writes user|project|local"));
    }
    let path = layer_path(layer, &workdir(&o));
    let text = read_or_new(&path)?;
    let edited = apply_unset(&text, &key, layer, Actor::Cli)?;
    commit(&o, layer, &path, &edited, &[(key, None, None)], Actor::Cli)
}

fn write_edit(o: &Opts, layer: LayerId, edit: &ConfigEdit) -> Result<(), ConfigError> {
    let path = layer_path(layer, &workdir(o));
    let text = read_or_new(&path)?;
    let edited = apply_edit(&text, edit)?;
    commit(
        o,
        layer,
        &path,
        &edited,
        &[(edit.key.clone(), Some(edit.patch.clone()), None)],
        edit.actor,
    )
}

fn read_or_new(path: &Path) -> Result<String, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(ConfigError::semantic(format!(
            "read {}: {e}",
            path.display()
        ))),
    }
}

/// Validate the *effective* config the edit would produce, emit one event per
/// changed key, then write the file atomically.
fn commit(
    o: &Opts,
    layer: LayerId,
    path: &Path,
    edited: &str,
    specs: &[(String, Option<Patch>, Option<LeafVal>)],
    actor: Actor,
) -> Result<(), ConfigError> {
    let before = load_layers(&load_options(o))?;
    let after = load_layers_with(&load_options(o), Some((layer, edited.to_string())))?;
    // The edited layer must itself be structurally valid (unknown key/type/secret).
    if path.exists() || !edited.trim().is_empty() {
        parse_layer(layer, Some(path), edited)?;
    }
    for (key, _, explicit_new) in specs {
        let old = before.get(key);
        let new = match explicit_new {
            Some(v) => Some(v),
            None => after.get(key),
        };
        if old == new {
            // No-op change: no event, no receipt (re-running changes nothing).
            continue;
        }
        let change = config_change(key, old, new, layer, Some(path), actor);
        emit(&workdir(o), &change)?;
    }
    write_atomic(path, edited)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ConfigError::semantic(format!("create {}: {e}", parent.display())))?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, text)
        .map_err(|e| ConfigError::semantic(format!("write {}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| ConfigError::semantic(format!("rename {}: {e}", path.display())))
}

fn emit(workdir: &Path, change: &ConfigChange) -> Result<(), ConfigError> {
    use std::io::Write;
    let dir = workdir.join(".intent");
    std::fs::create_dir_all(&dir)
        .map_err(|e| ConfigError::semantic(format!("create {}: {e}", dir.display())))?;
    let path = dir.join("config-events.jsonl");
    let line = change.to_jsonl();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| ConfigError::semantic(format!("open {}: {e}", path.display())))?;
    writeln!(file, "{line}")
        .map_err(|e| ConfigError::semantic(format!("write {}: {e}", path.display())))?;
    if is_boundary(&change.key) {
        eprintln!(
            "telos-runtime: {} changed ({} → {}); receipt {}",
            change.key,
            change.old.as_deref().unwrap_or("<unset>"),
            change.new.as_deref().unwrap_or("<unset>"),
            change.receipt.as_deref().unwrap_or("<none>")
        );
    }
    Ok(())
}

/// One changed key: `(path, Option<Patch>, explicit new value)`. The middle slot
/// is unused by [`commit`]; the third is `None` to take the post-edit effective
/// value from the merged tree.
type Spec = (String, Option<Patch>, Option<LeafVal>);

fn edit(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    let path = layer_path(LayerId::User, &workdir(&o));
    let original = read_or_new(&path)?;
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .map_err(|_| ConfigError::semantic("set $VISUAL or $EDITOR to use `config edit`"))?;
    if editor.trim().is_empty() {
        return Err(ConfigError::semantic(
            "set $VISUAL or $EDITOR to use `config edit`",
        ));
    }
    // Edit a scratch copy so a refused or cancelled edit cannot touch the real
    // file; the diff is then validated, evented and receipted by `commit`.
    let seed = if original.trim().is_empty() {
        format!(
            "schema_version = {}\n",
            telos_core::settings::SCHEMA_VERSION
        )
    } else {
        original.clone()
    };
    let scratch = path.with_file_name(format!("config.edit-{}.toml", std::process::id()));
    if let Some(parent) = scratch.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ConfigError::semantic(format!("create {}: {e}", parent.display())))?;
    }
    std::fs::write(&scratch, &seed)
        .map_err(|e| ConfigError::semantic(format!("write {}: {e}", scratch.display())))?;
    let status = std::process::Command::new(&editor)
        .arg(&scratch)
        .status()
        .map_err(|e| ConfigError::semantic(format!("run {editor}: {e}")))?;
    if !status.success() {
        let _ = std::fs::remove_file(&scratch);
        return Err(ConfigError::semantic(format!("{editor} exited {status}")));
    }
    let edited = std::fs::read_to_string(&scratch)
        .map_err(|e| ConfigError::semantic(format!("read {}: {e}", scratch.display())))?;
    let _ = std::fs::remove_file(&scratch);
    if edited == original {
        // No-op: no event, no receipt, no write.
        return Ok(());
    }
    let specs = changed_specs(&original, &edited)?;
    commit(&o, LayerId::User, &path, &edited, &specs, Actor::Cli)
}

/// Parse one layer's text into `path → Set(value)` entries (the only patches a
/// file layer produces). Pure; an empty document yields an empty map.
fn layer_values(text: &str) -> Result<std::collections::BTreeMap<String, LeafVal>, ConfigError> {
    let layer = parse_layer(LayerId::User, None, text)?;
    let mut map = std::collections::BTreeMap::new();
    for entry in layer.entries {
        if let Patch::Set(value) = entry.patch {
            map.insert(entry.path, value);
        }
    }
    Ok(map)
}

/// The keys whose value differs between the pre- and post-edit documents, in
/// sorted order. Deterministic, and the input to the same `commit` path `set`,
/// `unset` and `import` use.
fn changed_specs(before: &str, after: &str) -> Result<Vec<Spec>, ConfigError> {
    let before = layer_values(before)?;
    let after = layer_values(after)?;
    let keys: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let mut specs = Vec::new();
    for key in keys {
        if before.get(key) != after.get(key) {
            specs.push((key.clone(), None, after.get(key).cloned()));
        }
    }
    Ok(specs)
}

fn validate(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    if let Some(file) = &o.file {
        let path = PathBuf::from(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| ConfigError::semantic(format!("read {file}: {e}")))?;
        parse_layer(LayerId::User, Some(&path), &text)?;
        println!("ok   {} is valid", path.display());
        return Ok(());
    }
    load_layers(&load_options(&o))?;
    let sets = if o.sets.is_empty() {
        String::new()
    } else {
        format!(" ({} session override(s))", o.sets.len())
    };
    println!("ok   effective configuration is valid{sets}");
    Ok(())
}

fn schema() -> Result<(), ConfigError> {
    let doc = schema_json()?;
    let text = serde_json::to_string_pretty(&doc)
        .map_err(|e| ConfigError::semantic(format!("serialize schema: {e}")))?;
    println!("{text}");
    Ok(())
}

fn sources(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    let h = home();
    let w = workdir(&o);
    for (id, path) in [
        (LayerId::Defaults, PathBuf::from("<built-in>")),
        (LayerId::User, telos_core::settings::user_path(&h)),
        (LayerId::Project, telos_core::settings::project_path(&w)),
        (LayerId::Local, telos_core::settings::local_path(&w)),
    ] {
        let status = if id == LayerId::Defaults {
            format!(
                "defaults_version {}",
                telos_core::settings::DEFAULTS_VERSION
            )
        } else if path.is_file() {
            "present".to_string()
        } else {
            "absent".to_string()
        };
        println!("{:<8} {:<32} {status}", id.as_str(), path.display());
    }
    Ok(())
}

fn import_cmd(args: &[String]) -> Result<(), ConfigError> {
    let o = parse(args).map_err(ConfigError::semantic)?;
    let name = o
        .positionals
        .first()
        .ok_or_else(|| ConfigError::semantic("import requires <tool>"))?;
    let tool = ImportTool::parse(name)
        .ok_or_else(|| ConfigError::semantic(format!("unknown import tool {name:?}")))?;
    let root = home();
    let diff = import(tool, &root)?;
    print!("{}", diff.render());
    if !o.apply {
        return Ok(());
    }
    // --apply writes mapped rows to the project layer, one validated edit at a time.
    let layer = LayerId::Project;
    let path = layer_path(layer, &workdir(&o));
    let mut text = read_or_new(&path)?;
    if text.trim().is_empty() {
        text = format!(
            "schema_version = {}\n",
            telos_core::settings::SCHEMA_VERSION
        );
    }
    let mut specs = Vec::new();
    for row in diff.writable() {
        let Some(target) = &row.target_key else {
            continue;
        };
        let Some(value) = &row.apply_value else {
            continue;
        };
        let edit = ConfigEdit {
            key: target.clone(),
            patch: Patch::Set(value.clone()),
            layer,
            actor: Actor::Import,
        };
        text = apply_edit(&text, &edit)?;
        specs.push((target.clone(), Some(Patch::Set(value.clone())), None));
    }
    commit(&o, layer, &path, &text, &specs, Actor::Import)
}
