//! Change events and receipts (W30 T3, `docs/DIAGNOSTICS.md` §1).
//!
//! Every settings change emits one `config_change` with the key, the old and new
//! effective values, the layer, the actor and (for boundary keys) a receipt id.
//! Secret paths are redacted before the event exists, so no path can leak a
//! value into the log.

use serde::{Deserialize, Serialize};

use super::merge::{LayerId, LeafVal};
use super::secret::{is_secret_value_path, looks_like_secret, redact, REDACTED};

/// Who made the change. `file_watch` exists in the vocabulary even though the
/// watcher lands with the overlay pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    Cli,
    Tui,
    FileWatch,
    Migrate,
    Import,
}

impl Actor {
    pub fn as_str(self) -> &'static str {
        match self {
            Actor::Cli => "cli",
            Actor::Tui => "tui",
            Actor::FileWatch => "file_watch",
            Actor::Migrate => "migrate",
            Actor::Import => "import",
        }
    }
}

/// The trust-boundary classes of `design/settings-design.md` §3: a change to one
/// of these is receipted, so loosening a boundary is never silent.
pub fn is_boundary(path: &str) -> bool {
    matches!(
        path.split('.').next().unwrap_or(""),
        "policy" | "approvals" | "permissions" | "sandbox" | "providers" | "credentials"
    )
}

/// One settings change. Field set follows the design's event model; additive
/// fields MAY appear later without breaking readers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConfigChange {
    pub kind: String,
    pub key: String,
    pub old: Option<String>,
    pub new: Option<String>,
    pub layer: String,
    pub source_file: Option<String>,
    pub actor: String,
    pub schema_version: u32,
    pub boundary: bool,
    pub receipt: Option<String>,
}

impl ConfigChange {
    /// Serialize as one JSONL line (the log's on-disk form).
    ///
    /// Every field is a string, boolean or integer, so serialization cannot
    /// fail. The near-impossible `Err` yields an empty line, which every reader
    /// skips, rather than a panic on a library path. The signature stays
    /// infallible for the Settings/Log overlay consumer.
    pub fn to_jsonl(&self) -> String {
        // Structurally cannot fail (every field is a string/bool/number); a
        // total fallback rather than a panic on a library path.
        serde_json::to_string(self).unwrap_or_default()
    }
}

fn render(path: &str, value: Option<&LeafVal>) -> Option<String> {
    value.map(|v| render_leaf(path, v))
}

/// Render one leaf for the event log, redacting a secret path or a
/// *secret-looking unquoted string* (the value, not its `Debug` quoting), and
/// checking nested list items too.
fn render_leaf(path: &str, value: &LeafVal) -> String {
    match value {
        LeafVal::Str(s) => {
            if is_secret_value_path(path) || looks_like_secret(s) {
                REDACTED.to_string()
            } else {
                format!("{s:?}")
            }
        }
        LeafVal::List(items) => {
            let rendered: Vec<String> = items.iter().map(|item| render_leaf(path, item)).collect();
            format!("[{}]", rendered.join(", "))
        }
        other => other.to_string(),
    }
}

/// Build a `config_change`. `old`/`new` are redacted; a boundary key gets a
/// stable receipt id.
pub fn config_change(
    key: &str,
    old: Option<&LeafVal>,
    new: Option<&LeafVal>,
    layer: LayerId,
    source_file: Option<&std::path::Path>,
    actor: Actor,
) -> ConfigChange {
    let boundary = is_boundary(key);
    let old_s = render(key, old);
    let new_s = render(key, new);
    let receipt = if boundary {
        Some(receipt_id(key, &old_s, &new_s, layer, actor))
    } else {
        None
    };
    ConfigChange {
        kind: "config_change".into(),
        key: key.to_string(),
        old: old_s,
        new: new_s,
        layer: layer.as_str().into(),
        source_file: source_file.map(|p| p.display().to_string()),
        actor: actor.as_str().into(),
        schema_version: super::model::SCHEMA_VERSION,
        boundary,
        receipt,
    }
}

/// A deterministic receipt id over the canonical (redacted) change fields.
pub fn receipt_id(
    key: &str,
    old: &Option<String>,
    new: &Option<String>,
    layer: LayerId,
    actor: Actor,
) -> String {
    let canonical = format!(
        "config_change\0{key}\0{}\0{}\0{}\0{}",
        old.as_deref().unwrap_or("<unset>"),
        new.as_deref().unwrap_or("<unset>"),
        layer.as_str(),
        actor.as_str(),
    );
    format!("rcpt-{}", crate::store::sha256_hex(canonical.as_bytes()))
}

/// Redact a free string for a log surface (used by the CLI's diagnostics).
pub fn redact_text(path: &str, value: &str) -> String {
    if looks_like_secret(value) {
        super::secret::REDACTED.to_string()
    } else {
        redact(path, value)
    }
}
