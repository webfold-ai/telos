//! Pure layered merge (W30 T1/T4).
//!
//! Precedence is fixed and documented: built-in defaults (L0) → user (L1) →
//! project (L2) → local (L3) → `--set` (L4). The highest layer that sets a key
//! owns it; [`merge_effective`] is a pure function of the layer list (no I/O), so
//! the CLI and the (later) overlay cannot diverge on precedence.
//!
//! Merge rules (deterministic, property-tested):
//! - **scalars replace** — the highest layer with the key wins;
//! - **maps merge key-by-key** — a child is resolved independently;
//! - **lists replace** unless the patch is [`Patch::Append`] (`+=`);
//! - **[`Patch::Null`] unsets the key at that layer**, so the next lower layer's
//!   value becomes effective (the design's "reset to the lower layer"; TOML has
//!   no `null` token, so this arrives from `--set key=null` and `unset`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::ConfigError;

/// The ordered layers. Order is the precedence contract; `as_str()` is the label
/// shown in provenance and used across CLI/TUI/events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LayerId {
    Defaults,
    User,
    Project,
    Local,
    Session,
}

impl LayerId {
    pub fn as_str(self) -> &'static str {
        match self {
            LayerId::Defaults => "default",
            LayerId::User => "user",
            LayerId::Project => "project",
            LayerId::Local => "local",
            LayerId::Session => "set",
        }
    }

    /// Integer encoding (used by the pure-merge proof/encoding note and tests).
    pub fn index(self) -> u8 {
        match self {
            LayerId::Defaults => 0,
            LayerId::User => 1,
            LayerId::Project => 2,
            LayerId::Local => 3,
            LayerId::Session => 4,
        }
    }

    pub fn parse(name: &str) -> Option<LayerId> {
        match name {
            "default" | "defaults" => Some(LayerId::Defaults),
            "user" => Some(LayerId::User),
            "project" => Some(LayerId::Project),
            "local" => Some(LayerId::Local),
            "set" | "session" => Some(LayerId::Session),
            _ => None,
        }
    }
}

/// A merged leaf value. No `Null`: null is a patch directive, never a value.
#[derive(Clone, Debug, PartialEq)]
pub enum LeafVal {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Datetime(String),
    List(Vec<LeafVal>),
}

impl std::fmt::Display for LeafVal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LeafVal::Str(s) => write!(f, "{s:?}"),
            LeafVal::Int(i) => write!(f, "{i}"),
            LeafVal::Float(v) => write!(f, "{v}"),
            LeafVal::Bool(b) => write!(f, "{b}"),
            LeafVal::Datetime(d) => write!(f, "{d}"),
            LeafVal::List(items) => {
                write!(f, "[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{item}")?;
                }
                write!(f, "]")
            }
        }
    }
}

/// How a layer affects one key.
#[derive(Clone, Debug, PartialEq)]
pub enum Patch {
    /// Replace the value.
    Set(LeafVal),
    /// `+=`: append to the lower list (lists only).
    Append(Vec<LeafVal>),
    /// Explicit unset at this layer; the lower value becomes effective.
    Null,
}

/// One layer's contribution: ordered `(path, patch, line)` entries.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub id: LayerId,
    pub file: Option<PathBuf>,
    pub entries: Vec<LayerEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayerEntry {
    pub path: String,
    pub patch: Patch,
    pub line: Option<usize>,
}

/// Where an effective value came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Provenance {
    pub layer: LayerId,
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
}

impl std::fmt::Display for Provenance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let layer = self.layer.as_str();
        match (&self.file, self.line) {
            (Some(file), Some(line)) => write!(f, "{layer} {}:{line}", file.display()),
            (Some(file), None) => write!(f, "{layer} {}", file.display()),
            (None, _) if self.layer == LayerId::Defaults => {
                write!(
                    f,
                    "default (defaults_version {})",
                    super::model::DEFAULTS_VERSION
                )
            }
            (None, _) => write!(f, "{layer}"),
        }
    }
}

/// A lower-layer value that was overridden by a higher layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Shadow {
    pub provenance: Provenance,
    pub value: LeafVal,
}

/// The resolved configuration plus per-key provenance and shadowed values.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effective {
    pub values: BTreeMap<String, LeafVal>,
    pub provenance: BTreeMap<String, Provenance>,
    pub shadowed: BTreeMap<String, Vec<Shadow>>,
}

impl Effective {
    pub fn get(&self, key: &str) -> Option<&LeafVal> {
        self.values.get(key)
    }

    /// `show` without provenance: one `key = value` line per effective key,
    /// sorted by path (byte-deterministic). Secret paths and secret-looking
    /// values are redacted by [`render_leaf`].
    pub fn render_plain(&self) -> String {
        let mut out = String::new();
        for (path, value) in &self.values {
            out.push_str(&format!("{path} = {}\n", render_leaf(path, value)));
        }
        out
    }

    /// `show --provenance`: each effective value with its layer/file/line, then
    /// each shadowed value below it. Byte-deterministic; every value is passed
    /// through [`render_leaf`], so no surface echoes a secret.
    pub fn render_provenance(&self) -> String {
        let mut out = String::new();
        for (path, value) in &self.values {
            let prov = self
                .provenance
                .get(path)
                .map(ToString::to_string)
                .unwrap_or_else(|| "unknown".into());
            out.push_str(&format!(
                "{path} = {}  ← {prov}\n",
                render_leaf(path, value)
            ));
            if let Some(shadows) = self.shadowed.get(path) {
                for shadow in shadows {
                    out.push_str(&format!(
                        "{path} (shadowed) = {}  ← {}\n",
                        render_leaf(path, &shadow.value),
                        shadow.provenance
                    ));
                }
            }
        }
        out
    }
}

/// Render one leaf for a human surface. A secret path or a secret-looking
/// string becomes [`super::secret::REDACTED`]; nested list items are checked
/// with the same path. Non-string leaves render as their TOML value.
pub fn render_leaf(path: &str, value: &LeafVal) -> String {
    match value {
        LeafVal::Str(s) => format!("{:?}", super::secret::redact(path, s)),
        LeafVal::Int(i) => i.to_string(),
        LeafVal::Float(f) => f.to_string(),
        LeafVal::Bool(b) => b.to_string(),
        LeafVal::Datetime(d) => d.clone(),
        LeafVal::List(items) => {
            let rendered: Vec<String> = items.iter().map(|item| render_leaf(path, item)).collect();
            format!("[{}]", rendered.join(", "))
        }
    }
}

/// Resolve the layers into one effective tree. Pure.
pub fn merge_effective(layers: &[Layer]) -> Result<Effective, ConfigError> {
    let mut effective = Effective::default();
    for layer in layers {
        for entry in &layer.entries {
            match &entry.patch {
                // Unset at this layer: nothing overrides the lower value.
                Patch::Null => {}
                Patch::Set(value) => {
                    apply(&mut effective, layer, entry, value.clone());
                }
                Patch::Append(more) => {
                    let merged = match effective.values.get(&entry.path) {
                        Some(LeafVal::List(existing)) => {
                            let mut list = existing.clone();
                            list.extend(more.iter().cloned());
                            LeafVal::List(list)
                        }
                        Some(other) => {
                            return Err(ConfigError::semantic(format!(
                                "{}: `+=` requires a list, found {other}",
                                entry.path
                            ))
                            .with_key(entry.path.clone()));
                        }
                        None => LeafVal::List(more.clone()),
                    };
                    apply(&mut effective, layer, entry, merged);
                }
            }
        }
    }
    Ok(effective)
}

fn apply(effective: &mut Effective, layer: &Layer, entry: &LayerEntry, value: LeafVal) {
    if let Some(prev) = effective.values.get(&entry.path) {
        let prev_prov = effective
            .provenance
            .get(&entry.path)
            .cloned()
            .unwrap_or(Provenance {
                layer: layer.id,
                file: None,
                line: None,
            });
        effective
            .shadowed
            .entry(entry.path.clone())
            .or_default()
            .push(Shadow {
                provenance: prev_prov,
                value: prev.clone(),
            });
    }
    effective.values.insert(entry.path.clone(), value);
    effective.provenance.insert(
        entry.path.clone(),
        Provenance {
            layer: layer.id,
            file: layer.file.clone(),
            line: entry.line,
        },
    );
}

/// Split a dotted key path into segments. `model.roles.critic` →
/// `["model","roles","critic"]`. Empty segments are rejected.
pub fn parse_path(path: &str) -> Result<Vec<String>, ConfigError> {
    let segments: Vec<String> = path.split('.').map(str::to_string).collect();
    if segments.iter().any(|s| s.trim().is_empty()) {
        return Err(ConfigError::semantic(format!("invalid key path {path:?}")));
    }
    Ok(segments)
}

/// Levenshtein distance over normalised keys (lowercase, `-`≡`_`).
pub fn edit_distance(a: &str, b: &str) -> usize {
    fn norm(s: &str) -> Vec<char> {
        s.to_lowercase().replace('-', "_").chars().collect()
    }
    let (a, b) = (norm(a), norm(b));
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// The nearest known key within edit distance 2, deterministically (smallest
/// distance, then lexicographic).
pub fn nearest_key(unknown: &str, known: &[String]) -> Option<String> {
    known
        .iter()
        .map(|k| (edit_distance(unknown, k), k))
        .filter(|(d, _)| *d <= 2)
        .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)))
        .map(|(_, k)| k.clone())
}
