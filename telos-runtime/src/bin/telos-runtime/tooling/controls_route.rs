//! Frozen route binding for `control_catalog.json`.
//!
//! # SCOPE (read this before trusting a green gate)
//!
//! **Planning / tested-METADATA only.** Everything in this module reads the
//! already-parsed catalogue and compares its binding; it never spawns an accept
//! command, never copies a tree and never builds. "All recipes resolve" here
//! means *every recipe's NAME, its full [`Edit`](super::controls::Edit) path
//! set, its accept argv, its `cwd` and its parsed Cargo dependency route match a
//! frozen registration entry* — not that any recipe ran.
//!
//! # The contract
//!
//! A catalogue entry is bound as a whole, not by name alone:
//!
//! * NAME — the control id;
//! * every `edit_set` path, in order;
//! * the full accept argv, in order;
//! * `cwd`;
//! * the **dependency route** — a canonical parse of which package(s), test
//!   target(s) and feature set the accept command selects. This is an exact
//!   positional parse (no keyword scan), so an argv extension that pulls in an
//!   unlisted dependency, target or feature is not hidden behind a matching
//!   program name.
//!
//! [`resolve`] compares each of those components against [`REGISTRATION`] and
//! refuses any mismatch under a NAMED gate. An UNKNOWN name, a KNOWN name whose
//! source path changed, and a KNOWN name whose argv changed are each a distinct
//! non-null refusal — never a silent skip and never a count-only check.
//!
//! [`FROZEN_REGISTRATION_SHA256`] is the frozen digest of the registration table
//! itself: editing an entry without re-freezing the hash is refused
//! ([`GATE_FROZEN_HASH`]). The table is CONSISTENT with the current catalogue
//! only when every entry matches, so the gate is content-binding, not
//! self-consistent-counting.

use std::collections::{BTreeMap, BTreeSet};

use super::controls::Catalog;

/// Refused because a catalogue control is absent from the frozen registration.
pub const GATE_UNKNOWN_CONTROL: &str = "route_unknown_control";
/// Refused because a registered control's `edit_set` paths changed.
pub const GATE_CHANGED_PATH: &str = "route_changed_path";
/// Refused because a registered control's accept argv changed.
pub const GATE_CHANGED_ARGV: &str = "route_changed_argv";
/// Refused because a registered control's `cwd` changed.
pub const GATE_CHANGED_CWD: &str = "route_changed_cwd";
/// Refused because a registered control's dependency route changed.
pub const GATE_CHANGED_DEPENDENCY: &str = "route_changed_dependency";
/// Refused because a registered control is no longer in the catalogue (stale).
pub const GATE_MISSING_CONTROL: &str = "route_missing_control";
/// Refused because the registration table's digest does not match the frozen
/// constant (the table was edited without re-freezing).
pub const GATE_FROZEN_HASH: &str = "route_frozen_hash";
/// Refused because the registration table names one control twice.
pub const GATE_DUPLICATE_REGISTRATION: &str = "route_duplicate_registration";

/// The parsed dependency route of an accept command: the compiled unit's
/// selection, extracted positionally from argv (never by scanning for keywords).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyRoute {
    pub program: String,
    /// Cargo's subcommand word (`test`), or `None` for non-cargo routes.
    pub subcommand: Option<String>,
    /// `-p`/`--package` values, in order.
    pub packages: Vec<String>,
    /// Target selectors (`--test NAME`, `--bin NAME`, `--lib`, ...), in order.
    pub targets: Vec<String>,
    /// `--features`/`-F` values, in order (raw, not comma-split).
    pub features: Vec<String>,
}

impl DependencyRoute {
    /// Parse an accept argv positionally. Flags that consume a following value
    /// are paired with it; unknown flags are skipped. No keyword scanning.
    pub fn parse(accept: &[String]) -> Self {
        let program = accept.first().cloned().unwrap_or_default();
        let subcommand = if program == "cargo" {
            accept.get(1).cloned()
        } else {
            None
        };
        let mut packages = Vec::new();
        let mut targets = Vec::new();
        let mut features = Vec::new();
        let mut index = 0;
        while index < accept.len() {
            let arg = accept[index].as_str();
            if matches!(
                arg,
                "-p" | "--package"
                    | "--features"
                    | "-F"
                    | "--test"
                    | "--bin"
                    | "--example"
                    | "--bench"
            ) {
                if let Some(value) = accept.get(index + 1) {
                    let labelled = match arg {
                        "-p" | "--package" => format!("pkg={value}"),
                        "--features" | "-F" => format!("feature={value}"),
                        _ => format!("target={value}"),
                    };
                    match arg {
                        "-p" | "--package" => packages.push(labelled),
                        "--features" | "-F" => features.push(labelled),
                        _ => targets.push(labelled),
                    }
                }
                index += 2;
            } else {
                if matches!(
                    arg,
                    "--lib" | "--bins" | "--examples" | "--benches" | "--all-targets"
                ) {
                    targets.push(arg.to_owned());
                }
                index += 1;
            }
        }
        Self {
            program,
            subcommand,
            packages,
            targets,
            features,
        }
    }

    /// A canonical digest of the parsed route.
    pub fn digest(&self) -> String {
        let mut fields = vec![
            self.program.clone(),
            self.subcommand.clone().unwrap_or_default(),
        ];
        for (tag, list) in [
            ("pkg", &self.packages),
            ("target", &self.targets),
            ("feature", &self.features),
        ] {
            fields.push(format!("{tag}:{}", list.len()));
            fields.extend(list.iter().cloned());
        }
        let refs: Vec<&str> = fields.iter().map(String::as_str).collect();
        hash_fields(&refs)
    }
}

/// One frozen registration entry. All fields are `'static` so the table is a
/// source constant; runtime/synthetic tables borrow the same shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteBinding<'a> {
    pub name: &'a str,
    pub paths_sha256: &'a str,
    pub argv_sha256: &'a str,
    pub cwd: Option<&'a str>,
    pub dependency_sha256: &'a str,
}

/// The computed binding of one catalogue control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlBinding {
    pub name: String,
    pub paths_sha256: String,
    pub argv_sha256: String,
    pub cwd: Option<String>,
    pub dependency_sha256: String,
}

/// Compute the binding of one control exactly as [`REGISTRATION`] must record it.
pub fn bind_control(control: &super::controls::Control) -> ControlBinding {
    ControlBinding {
        name: control.name.clone(),
        paths_sha256: paths_digest(control),
        argv_sha256: argv_digest(control),
        cwd: control.cwd.clone(),
        dependency_sha256: DependencyRoute::parse(&control.accept).digest(),
    }
}

/// A named refusal: a stable `gate`, the control it attributes to and a detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteRefusal {
    pub gate: &'static str,
    pub name: String,
    pub detail: String,
}

impl std::fmt::Display for RouteRefusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: `{}`: {}", self.gate, self.name, self.detail)
    }
}

/// The result of a route-resolution pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// How many catalogue controls matched their frozen binding exactly.
    pub resolved: usize,
    pub refusals: Vec<RouteRefusal>,
}

impl Resolution {
    pub fn is_ok(&self) -> bool {
        self.refusals.is_empty()
    }

    /// The distinct named gates that fired, for a compact report.
    pub fn gates(&self) -> Vec<&'static str> {
        let mut gates: Vec<&'static str> = self.refusals.iter().map(|r| r.gate).collect();
        gates.sort_unstable();
        gates.dedup();
        gates
    }
}

/// Resolve every catalogue control against `registration` under the frozen
/// digest `frozen`. Pure metadata: no command is spawned.
pub fn resolve(catalog: &Catalog, registration: &[RouteBinding<'_>], frozen: &str) -> Resolution {
    let mut refusals = Vec::new();

    let found_hash = registration_sha256(registration);
    if found_hash != frozen {
        refusals.push(RouteRefusal {
            gate: GATE_FROZEN_HASH,
            name: "*".to_owned(),
            detail: format!(
                "registration digest {} does not match the frozen digest {frozen}",
                short(&found_hash)
            ),
        });
    }

    let mut registered: BTreeMap<&str, &RouteBinding<'_>> = BTreeMap::new();
    for entry in registration {
        if registered.insert(entry.name, entry).is_some() {
            refusals.push(RouteRefusal {
                gate: GATE_DUPLICATE_REGISTRATION,
                name: entry.name.to_owned(),
                detail: "the registration table names this control twice".to_owned(),
            });
        }
    }

    let mut seen = BTreeSet::new();
    let mut resolved = 0usize;
    for control in catalog.controls() {
        seen.insert(control.name.as_str());
        let Some(entry) = registered.get(control.name.as_str()).copied() else {
            refusals.push(RouteRefusal {
                gate: GATE_UNKNOWN_CONTROL,
                name: control.name.clone(),
                detail: "the catalogue control has no frozen registration entry".to_owned(),
            });
            continue;
        };
        let binding = bind_control(control);
        let mut matched = true;
        if entry.paths_sha256 != binding.paths_sha256 {
            matched = false;
            refusals.push(RouteRefusal {
                gate: GATE_CHANGED_PATH,
                name: control.name.clone(),
                detail: format!(
                    "edit_set paths digest {} differs from the listed {}",
                    short(&binding.paths_sha256),
                    short(entry.paths_sha256)
                ),
            });
        }
        if entry.argv_sha256 != binding.argv_sha256 {
            matched = false;
            refusals.push(RouteRefusal {
                gate: GATE_CHANGED_ARGV,
                name: control.name.clone(),
                detail: format!(
                    "accept argv digest {} differs from the listed {}",
                    short(&binding.argv_sha256),
                    short(entry.argv_sha256)
                ),
            });
        }
        if entry.cwd != binding.cwd.as_deref() {
            matched = false;
            refusals.push(RouteRefusal {
                gate: GATE_CHANGED_CWD,
                name: control.name.clone(),
                detail: format!(
                    "cwd {:?} differs from the listed {:?}",
                    binding.cwd, entry.cwd
                ),
            });
        }
        if entry.dependency_sha256 != binding.dependency_sha256 {
            matched = false;
            refusals.push(RouteRefusal {
                gate: GATE_CHANGED_DEPENDENCY,
                name: control.name.clone(),
                detail: format!(
                    "dependency-route digest {} differs from the listed {}",
                    short(&binding.dependency_sha256),
                    short(entry.dependency_sha256)
                ),
            });
        }
        if matched {
            resolved += 1;
        }
    }

    for entry in registration {
        if !seen.contains(entry.name) {
            refusals.push(RouteRefusal {
                gate: GATE_MISSING_CONTROL,
                name: entry.name.to_owned(),
                detail: "the registration entry is absent from the catalogue".to_owned(),
            });
        }
    }

    refusals.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then_with(|| left.gate.cmp(right.gate))
    });
    Resolution { resolved, refusals }
}

/// Resolve the built-in catalogue against the frozen [`REGISTRATION`].
pub fn verify(catalog: &Catalog) -> Resolution {
    resolve(catalog, REGISTRATION, FROZEN_REGISTRATION_SHA256)
}

/// Digest of the registration table's canonical encoding (name, paths, argv,
/// cwd, dependency route per entry, in order).
pub fn registration_sha256(registration: &[RouteBinding<'_>]) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(registration.len() as u64).to_le_bytes());
    for entry in registration {
        encode_entry(
            &mut bytes,
            entry.name,
            entry.paths_sha256,
            entry.argv_sha256,
            entry.cwd,
            entry.dependency_sha256,
        );
    }
    telos_core::store::sha256_hex(&bytes)
}

/// Digest of the binding the current catalogue WOULD register. Equals
/// [`registration_sha256`]`(REGISTRATION)` exactly when the table is consistent.
pub fn catalog_registration_sha256(catalog: &Catalog) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(catalog.len() as u64).to_le_bytes());
    for control in catalog.controls() {
        let binding = bind_control(control);
        encode_entry(
            &mut bytes,
            &binding.name,
            &binding.paths_sha256,
            &binding.argv_sha256,
            binding.cwd.as_deref(),
            &binding.dependency_sha256,
        );
    }
    telos_core::store::sha256_hex(&bytes)
}

/// Render the frozen registration table (and its digest) as Rust source. Used
/// ONCE to freeze a new table, and by the ignored emitter test for regeneration.
pub fn render_registration(catalog: &Catalog) -> String {
    let mut out = String::new();
    out.push_str("pub const REGISTRATION: &[RouteBinding<'static>] = &[\n");
    for control in catalog.controls() {
        let binding = bind_control(control);
        out.push_str(&format!(
            "    RouteBinding {{ name: {:?}, paths_sha256: {:?}, argv_sha256: {:?}, cwd: {:?}, dependency_sha256: {:?} }},\n",
            binding.name,
            binding.paths_sha256,
            binding.argv_sha256,
            binding.cwd.as_deref(),
            binding.dependency_sha256,
        ));
    }
    out.push_str("];\n");
    out.push_str(&format!(
        "pub const FROZEN_REGISTRATION_SHA256: &str = {:?};\n",
        catalog_registration_sha256(catalog)
    ));
    out
}

fn paths_digest(control: &super::controls::Control) -> String {
    let edits = control.edit_set();
    let refs: Vec<&str> = edits.iter().map(|edit| edit.path).collect();
    hash_fields(&refs)
}

fn argv_digest(control: &super::controls::Control) -> String {
    let refs: Vec<&str> = control.accept.iter().map(String::as_str).collect();
    hash_fields(&refs)
}

fn hash_fields(fields: &[&str]) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(fields.len() as u64).to_le_bytes());
    for field in fields {
        bytes.extend_from_slice(field.as_bytes());
        bytes.push(0);
    }
    telos_core::store::sha256_hex(&bytes)
}

fn encode_entry(
    bytes: &mut Vec<u8>,
    name: &str,
    paths: &str,
    argv: &str,
    cwd: Option<&str>,
    dependency: &str,
) {
    for field in [name, paths, argv, cwd.unwrap_or(""), dependency] {
        bytes.extend_from_slice(field.as_bytes());
        bytes.push(0);
    }
    bytes.push(1);
}

fn short(digest: &str) -> &str {
    if digest.len() >= 12 {
        &digest[..12]
    } else {
        digest
    }
}

#[path = "route/registration.rs"]
pub mod registration;
pub use registration::{FROZEN_REGISTRATION_SHA256, REGISTRATION};
