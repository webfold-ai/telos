//! The pure edit core (W30 T2/T4).
//!
//! [`ConfigEdit`] is a value; [`apply_edit`] is a pure `text → text` function,
//! so the CLI and the (later) Settings overlay perform byte-identical edits and
//! comments outside the edited key survive (`toml_edit`).

use super::events::Actor;
use super::merge::{parse_path, LayerId, LeafVal, Patch};
use super::ConfigError;

/// One validated edit request. No I/O happened to build it.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigEdit {
    pub key: String,
    pub patch: Patch,
    pub layer: LayerId,
    pub actor: Actor,
}

/// Parse an `telos-runtime --set key=value` / `key+=value` / `key=null` argument into a
/// typed edit. The value fragment is TOML (strings must be quoted).
pub fn parse_set_arg(arg: &str, layer: LayerId, actor: Actor) -> Result<ConfigEdit, ConfigError> {
    let eq = arg
        .find('=')
        .ok_or_else(|| ConfigError::semantic(format!("expected key=value, got {arg:?}")))?;
    let (key, value, append) = if eq > 0 && arg.as_bytes()[eq - 1] == b'+' {
        (&arg[..eq - 1], &arg[eq + 1..], true)
    } else {
        (&arg[..eq], &arg[eq + 1..], false)
    };
    let key = key.trim();
    if key.is_empty() {
        return Err(ConfigError::semantic("empty key"));
    }
    parse_path(key)?;
    let patch = if value.trim() == "null" {
        if append {
            return Err(ConfigError::semantic(format!(
                "{key}: `+= null` is not a reset; use `{key}=null`"
            )));
        }
        Patch::Null
    } else {
        let leaf = parse_toml_value(value)?;
        if append {
            match leaf {
                LeafVal::List(items) => Patch::Append(items),
                other => {
                    return Err(ConfigError::semantic(format!(
                        "{key}: `+=` requires a list value, found {other}"
                    )))
                }
            }
        } else {
            Patch::Set(leaf)
        }
    };
    Ok(ConfigEdit {
        key: key.to_string(),
        patch,
        layer,
        actor,
    })
}

/// Parse one TOML value fragment (`"x"`, `3`, `[1, 2]`, `true`).
pub fn parse_toml_value(raw: &str) -> Result<LeafVal, ConfigError> {
    let doc = format!("__value = {raw}");
    let parsed: toml::Value = toml::from_str(&doc)
        .map_err(|e| ConfigError::semantic(format!("invalid value {raw:?}: {}", e.message())))?;
    let value = parsed
        .get("__value")
        .ok_or_else(|| ConfigError::semantic("invalid value"))?;
    toml_to_leaf(value)
}

fn toml_to_leaf(value: &toml::Value) -> Result<LeafVal, ConfigError> {
    Ok(match value {
        toml::Value::String(s) => LeafVal::Str(s.clone()),
        toml::Value::Integer(i) => LeafVal::Int(*i),
        toml::Value::Float(f) => LeafVal::Float(*f),
        toml::Value::Boolean(b) => LeafVal::Bool(*b),
        toml::Value::Datetime(d) => LeafVal::Datetime(d.to_string()),
        toml::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(toml_to_leaf(item)?);
            }
            LeafVal::List(out)
        }
        toml::Value::Table(_) => {
            return Err(ConfigError::semantic(
                "a bare table is not a leaf value; set its children",
            ))
        }
    })
}

fn leaf_to_edit(value: &LeafVal) -> toml_edit::Value {
    match value {
        LeafVal::Str(s) => toml_edit::Value::from(s.clone()),
        LeafVal::Int(i) => toml_edit::Value::from(*i),
        LeafVal::Float(f) => toml_edit::Value::from(*f),
        LeafVal::Bool(b) => toml_edit::Value::from(*b),
        LeafVal::Datetime(d) => d
            .parse::<toml_edit::Value>()
            .unwrap_or_else(|_| toml_edit::Value::from(d.clone())),
        LeafVal::List(items) => {
            let mut array = toml_edit::Array::new();
            for item in items {
                array.push(leaf_to_edit(item));
            }
            toml_edit::Value::Array(array)
        }
    }
}

/// Render one edit as a standalone TOML document for strict schema validation:
/// the session (`--set`) layer is validated against the typed schema exactly
/// like a file layer. `Patch::Null` carries no value, so it yields `None` (the
/// caller checks key existence separately).
pub fn render_entry(key: &str, patch: &Patch) -> Result<Option<String>, ConfigError> {
    let value = match patch {
        Patch::Null => return Ok(None),
        Patch::Set(value) => leaf_to_edit(value),
        Patch::Append(values) => {
            let mut array = toml_edit::Array::new();
            for value in values {
                array.push(leaf_to_edit(value));
            }
            toml_edit::Value::Array(array)
        }
    };
    let mut doc = toml_edit::DocumentMut::new();
    let segments = parse_path(key)?;
    set_path(&mut doc, &segments, value);
    Ok(Some(doc.to_string()))
}

/// Apply an edit to a document's text, preserving comments and formatting
/// outside the edited key. Pure: same input text + edit ⇒ same output bytes.
pub fn apply_edit(text: &str, edit: &ConfigEdit) -> Result<String, ConfigError> {
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| ConfigError::semantic(format!("parse: {e}")))?;
    let segments = parse_path(&edit.key)?;
    match &edit.patch {
        Patch::Null => remove_path(&mut doc, &segments),
        Patch::Set(value) => set_path(&mut doc, &segments, leaf_to_edit(value)),
        Patch::Append(values) => append_path(&mut doc, &segments, values),
    }
    Ok(doc.to_string())
}

/// `unset`: remove the key at this layer.
pub fn apply_unset(
    text: &str,
    key: &str,
    layer: LayerId,
    actor: Actor,
) -> Result<String, ConfigError> {
    apply_edit(
        text,
        &ConfigEdit {
            key: key.to_string(),
            patch: Patch::Null,
            layer,
            actor,
        },
    )
}

fn set_path(doc: &mut toml_edit::DocumentMut, segments: &[String], value: toml_edit::Value) {
    *item_at(doc, segments) = toml_edit::Item::Value(value);
}

fn append_path(doc: &mut toml_edit::DocumentMut, segments: &[String], values: &[LeafVal]) {
    let item = item_at(doc, segments);
    if let Some(array) = item.as_array_mut() {
        for value in values {
            array.push(leaf_to_edit(value));
        }
    } else {
        let mut array = toml_edit::Array::new();
        for value in values {
            array.push(leaf_to_edit(value));
        }
        *item = toml_edit::Item::Value(toml_edit::Value::Array(array));
    }
}

fn remove_path(doc: &mut toml_edit::DocumentMut, segments: &[String]) {
    let Some((last, parents)) = segments.split_last() else {
        return;
    };
    let mut table = doc.as_table_mut();
    for parent in parents {
        match table.get_mut(parent).and_then(|item| item.as_table_mut()) {
            Some(next) => table = next,
            None => return,
        }
    }
    table.remove(last);
}

/// Navigate (creating intermediate tables) to the item for a dotted path.
fn item_at<'a>(
    doc: &'a mut toml_edit::DocumentMut,
    segments: &[String],
) -> &'a mut toml_edit::Item {
    let mut item = &mut doc[segments[0].as_str()];
    for segment in &segments[1..] {
        item = &mut item[segment.as_str()];
    }
    item
}
