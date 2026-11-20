//! Typed configuration schema (W30 T1).
//!
//! One typed value tree; every layer file is deserialized into [`Settings`] with
//! `deny_unknown_fields`, so an unrecognised key is a hard error rather than a
//! silent default (the fix for finding #2 of `docs/study/config-ux.md`).
//!
//! The built-in defaults are a *versioned TOML document* ([`DEFAULT_TOML`]) parsed
//! through the same strict path as a layer file, so the defaults cannot drift from
//! the schema and always carry provenance.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::ConfigError;

/// Version of the built-in defaults layer (L0). A bump changes effective values
/// for keys the user did not set and MUST be receipted (design §6).
pub const DEFAULTS_VERSION: u32 = 1;

/// Schema version this build reads and writes. A file naming a different version
/// is refused rather than guessed.
pub const SCHEMA_VERSION: u32 = 1;

/// The complete typed configuration tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// File schema version. Omitted means the inheriting/lower value applies.
    pub schema_version: Option<u32>,
    pub model: ModelSettings,
    pub permissions: Permissions,
    pub sandbox: Sandbox,
    pub providers: BTreeMap<String, ProviderSettings>,
    pub credentials: BTreeMap<String, SecretRef>,
    pub skills: Skills,
    pub keybinds: BTreeMap<String, String>,
    pub theme: String,
    pub color: ColorSettings,
    pub log: LogSettings,
    pub diagnostics: Diagnostics,
    pub sessions: Sessions,
    pub rrsi: crate::config::RrsiConfig,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelSettings {
    pub roles: Roles,
}

/// The named model roles of `docs/ARCHITECTURE.md` §5. A typo in a role name is
/// an unknown field, not a new role.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Roles {
    pub policy: String,
    pub proposer: String,
    pub critic: String,
    pub analyst: String,
    pub summarize: String,
    pub classify: String,
}

/// Approval defaults. `permissions` is a boundary class: a change is receipted.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Permissions {
    pub default: ApprovalDefault,
    /// Ordered rules; a list replaces unless written with `+=`.
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    /// The operator's grant windows, per project
    /// (`design/settings-design.md:282` `permissions.grants.ttl`).
    pub grants: Grants,
}

/// `[permissions.grants]`: the window a grant is offered with, and the windows
/// the operator has granted, kept in the project so a later session honours
/// them.
///
/// The two units are deliberately different. A grant offered in-session is
/// counted in turns, because the seam that offers it has no clock and the event
/// log labels every event with its turn; a window that must outlive the session
/// is a wall-clock deadline. Nothing converts one to the other: `ttl` is what the
/// operator's window becomes when the session ends.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grants {
    /// The offered window, in whole minutes. `0` offers none — the seam then
    /// appends `grant_window: None` and the surface's `g` stays unbound
    /// (`docs/waves/w03b-live-session.md:243`), so nothing is ever persisted.
    /// The design's worked example is `grant 5m`
    /// (`design/lexicon.md:111`, `design/keymap.md:155`).
    pub ttl: u64,
    /// Granted windows, keyed by [`encode_grant_key`] on the cut-in target the
    /// operator was shown (`write secret.txt` → `write%20secret%2Etxt`).
    pub windows: BTreeMap<String, PersistedWindow>,
}

/// One persisted grant window: the wall-clock instant after which the target is
/// asked again, in epoch **milliseconds**.
///
/// An integer rather than a TOML datetime because the workspace has no calendar
/// dependency to parse one, and a deadline is compared against a clock reading,
/// not rendered for a reader. A window in the past is a revoked window, so
/// revocation is a value edit and needs no separate flag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersistedWindow {
    pub expires_at: i64,
}

/// The config key a cut-in target is stored under: RFC 3986 percent-encoding of
/// every byte outside `[A-Za-z0-9_-]`.
///
/// A target is a tool name and a path (`write src/main.rs`), and a config key
/// here is a dotted path segment — a target containing `.` would be re-read as
/// nested tables. Encoding is injective and reversible, so the operator reads
/// back the action the grant was for. O(bytes of the target).
pub fn encode_grant_key(target: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(target.len());
    for byte in target.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' => out.push(*byte as char),
            other => {
                out.push('%');
                out.push(HEX[usize::from(other >> 4)] as char);
                out.push(HEX[usize::from(other & 0x0f)] as char);
            }
        }
    }
    out
}

/// The cut-in target a [`encode_grant_key`] key names, or `None` for a
/// malformed escape. `None` is a key this build cannot read, and a window whose
/// key does not decode names no action, so it covers nothing. O(bytes of the
/// key).
pub fn decode_grant_key(key: &str) -> Option<String> {
    let bytes = key.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let high = hex_value(*bytes.get(i + 1)?)?;
            let low = hex_value(*bytes.get(i + 2)?)?;
            out.push(high << 4 | low);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalDefault {
    #[default]
    Sovereign,
    Guarded,
    Plan,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sandbox {
    pub mode: SandboxMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SandboxMode {
    None,
    #[default]
    Namespace,
    Landlock,
    Seatbelt,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProviderSettings {
    pub endpoint: Option<String>,
}

/// A secret is a *reference*, never a value. The typed form is the only shape a
/// secret-valued key accepts; a literal string is rejected by the loader.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretRef {
    pub source: SecretSource,
    #[serde(default)]
    pub opt_in: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SecretSource {
    /// `{env = "NAME"}`-style reference to an environment variable.
    Env,
    /// A file path (the file contents are the secret; the path is not).
    File,
    Keyring,
    Prompt,
    /// Opt-in read of OpenCode's `auth.json` (ARCHITECTURE §5).
    OpencodeAuth,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Skills {
    pub paths: Vec<String>,
    pub trust: SkillsTrust,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillsTrust {
    #[default]
    Ask,
    Always,
    Never,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ColorSettings {
    pub depth: ColorDepth,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorDepth {
    #[default]
    Auto,
    #[serde(rename = "16")]
    Ansi16,
    #[serde(rename = "256")]
    Ansi256,
    Truecolor,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogSettings {
    pub level: LogLevel,
    pub verbosity: Verbosity,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verbosity {
    Quiet,
    #[default]
    Normal,
    Verbose,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Diagnostics {
    pub overlays: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sessions {
    pub retention: String,
}

/// The built-in defaults layer, versioned by [`DEFAULTS_VERSION`].
pub const DEFAULT_TOML: &str = r#"schema_version = 1
theme = "calm"

[model.roles]
policy    = "deepseek/deepseek-chat"
proposer  = "deepseek/deepseek-chat"
critic    = "deepseek/deepseek-chat"
analyst   = "deepseek/deepseek-chat"
summarize = "deepseek/deepseek-chat"
classify  = "deepseek/deepseek-chat"

[permissions]
default = "sovereign"
allow = []
deny = []

# The offered grant window in whole minutes; 0 offers none. Granted windows land
# under `windows` keyed on the percent-encoded cut-in target.
[permissions.grants]
ttl = 0
windows = {}

[sandbox]
mode = "namespace"

[skills]
paths = []
trust = "ask"

[color]
depth = "auto"

[log]
level = "info"
verbosity = "normal"

[diagnostics]
overlays = []

[sessions]
retention = "30d"

[rrsi]
t_rounds = 20
k = 2
m = 2
b_min = 1
b_max = 4
w = 3
m_draft = 1
delta_z = 2.0
beta0 = 0.1
beta1 = 40.0
w_s = 100.0
w_c = 15.0
w_n = 0.5
n_prune = 4
repair_rounds = 5
invalid_missing_frac = 0.15
n_fail_traces = 22
n_success_traces = 6
eval_parallel = 1
proposer_model = "deepseek/deepseek-chat"
analyst_model = "deepseek/deepseek-chat"
critic_model = "deepseek/deepseek-chat"
policy_model = "deepseek/deepseek-chat"
"#;

/// Parse the built-in defaults through the strict path. Panics only if the
/// compiled-in document is inconsistent with the schema — a build defect.
pub fn defaults() -> Settings {
    super::parse_strict_no_file(DEFAULT_TOML).expect("built-in defaults are valid")
}

/// Semantic checks that serde's type system cannot express: the file's declared
/// schema version. Role/format checks belong to the *effective* tree (a layer
/// file may legitimately set only one key), so they live in
/// [`crate::settings::validate_effective`].
pub fn validate(s: &Settings) -> Result<(), ConfigError> {
    if let Some(v) = s.schema_version {
        if v != SCHEMA_VERSION {
            return Err(ConfigError::semantic(format!(
                "unsupported schema_version {v} (this build supports {SCHEMA_VERSION})"
            )));
        }
    }
    Ok(())
}

/// The role-format check for one `model.roles.*` value. `None` means valid.
pub fn role_error(role: &str, value: &str) -> Option<String> {
    if value.trim().is_empty() {
        Some(format!("model.roles.{role} must not be empty"))
    } else if !value.contains('/') {
        Some(format!(
            "model.roles.{role} = {value:?} must be `provider/model`"
        ))
    } else {
        None
    }
}
