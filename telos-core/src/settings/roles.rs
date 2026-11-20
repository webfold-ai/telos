//! W25 T1 — the model role registry: role → `provider/model` from the resolved
//! effective config (`docs/ARCHITECTURE.md` §3/§5, `docs/waves/w25-model-switching.md`).
//!
//! The registry is a pure finite map: a role name is known or it is not, and an
//! unknown name MUST NOT fall through to a default (a typo is not a new role).
//! It is filed as an owed `#[pure_core]` candidate — no Aeneas claim is made
//! until the function is actually extracted (`proof/register.toml`).

use telos_pure_core::pure_core;

use super::merge::{Effective, LeafVal};

/// The known model roles, in registry order. Mirrors the `[model.roles]` table
/// of the versioned defaults; a test pins the two together so a role added on
/// one side cannot silently drift from the other.
pub const ROLE_NAMES: [&str; 6] = [
    "policy",
    "proposer",
    "critic",
    "analyst",
    "summarize",
    "classify",
];

/// The one role whose model is frozen while an evaluation job is active
/// (`docs/w25-model-switching.md` T3; `docs/ARCHITECTURE.md` §5).
pub const POLICY_ROLE: &str = "policy";

/// A role-resolution refusal. Never a fallback: the caller gets the known list
/// so a typo is attributable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoleError {
    /// The role is not in the registry; `known` is the full finite map.
    Unknown {
        requested: String,
        known: &'static [&'static str],
    },
    /// A known role has no value in the effective config. The merged defaults
    /// always set every role, so this is only reachable from a hand-built
    /// `Effective`; it MUST NOT be silently treated as a default model.
    Unset { role: String },
}

impl RoleError {
    /// The known role list, for callers that only have the error.
    pub fn known() -> &'static [&'static str] {
        &ROLE_NAMES
    }
}

impl std::fmt::Display for RoleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RoleError::Unknown { requested, known } => {
                write!(
                    f,
                    "unknown model role `{requested}` (known: {})",
                    known.join(", ")
                )
            }
            RoleError::Unset { role } => {
                write!(f, "model role `{role}` is not set in the effective config")
            }
        }
    }
}

impl std::error::Error for RoleError {}

/// Resolve `role` to its `provider/model` string from the effective config.
///
/// The name check is the finite map (unknown ⇒ [`RoleError::Unknown`] carrying
/// the known list); the value lookup is the config boundary. The returned
/// string is not re-parsed here — the admission path does that.
#[pure_core]
pub fn resolve_role(effective: &Effective, role: &str) -> Result<String, RoleError> {
    if !ROLE_NAMES.contains(&role) {
        return Err(RoleError::Unknown {
            requested: role.to_string(),
            known: &ROLE_NAMES,
        });
    }
    let path = format!("model.roles.{role}");
    match effective.get(&path) {
        Some(LeafVal::Str(value)) if !value.trim().is_empty() => Ok(value.clone()),
        _ => Err(RoleError::Unset {
            role: role.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{defaults_layer, merge_effective};

    fn defaults() -> Effective {
        merge_effective(&[defaults_layer().expect("built-in defaults parse")])
            .expect("defaults merge")
    }

    /// The register row's acceptance test (`ctrl-w25-unknown-role`): an unknown
    /// role is a typed error whose message carries the known list, and a known
    /// role resolves to its configured `provider/model`.
    #[test]
    fn ctrl_w25_unknown_role_is_typed_with_the_known_list() {
        let effective = defaults();
        let err = resolve_role(&effective, "polciy").expect_err("typo MUST be refused");
        match &err {
            RoleError::Unknown { requested, known } => {
                assert_eq!(requested, "polciy");
                assert_eq!(*known, &ROLE_NAMES);
            }
            other => panic!("expected Unknown, got {other:?}"),
        }
        let message = err.to_string();
        assert!(message.contains("unknown model role"), "{message}");
        assert!(message.contains("policy"), "known list missing: {message}");

        assert_eq!(
            resolve_role(&effective, "policy").expect("policy resolves"),
            "deepseek/deepseek-chat"
        );
    }

    /// The registry `ROLE_NAMES` and the versioned defaults cannot drift.
    #[test]
    fn role_names_cover_every_default_model_role() {
        let effective = defaults();
        for role in ROLE_NAMES {
            let path = format!("model.roles.{role}");
            assert!(
                matches!(effective.get(&path), Some(LeafVal::Str(_))),
                "defaults are missing {path}"
            );
        }
        // Every `model.roles.*` key in the defaults is a registry member.
        let default_keys: Vec<String> = effective
            .values
            .keys()
            .filter_map(|k| k.strip_prefix("model.roles.").map(str::to_string))
            .collect();
        for key in default_keys {
            assert!(
                ROLE_NAMES.contains(&key.as_str()),
                "defaults define an unregistered role {key:?}"
            );
        }
    }

    #[test]
    fn a_hand_built_effective_does_not_default_a_role() {
        let effective = Effective::default();
        let err = resolve_role(&effective, "policy").expect_err("unset MUST refuse");
        assert!(matches!(err, RoleError::Unset { .. }), "{err:?}");
    }
}
