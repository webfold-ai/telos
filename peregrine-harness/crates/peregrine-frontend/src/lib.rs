//! Which GUI surface a headed peregrine launch shows.
//!
//! There is **one** GUI executable (`peregrine-desktop`), and it has two
//! surfaces: the session controller (desktop) and the Void infinite-canvas
//! terminal (void). This crate holds the *switch* — the flag, the environment
//! fallback, the default, and the policy for an unrecognised value — with no
//! GPU or windowing dependency, so the decision is testable anywhere and cannot
//! drift between the CLI, the environment, and the two surfaces that answer to
//! it.
//!
//! Precedence: `--frontend` beats `PEREGRINE_FRONTEND` beats the default
//! (`desktop`).

use clap::ValueEnum;

/// The canonical name of the Void surface. `peregrine_void` re-exports this as
/// its own `FRONTEND`, so the name a user types, the name the environment
/// accepts, and the name the surface advertises are one string, not three.
pub const VOID_NAME: &str = "void";

/// The canonical name of the desktop surface.
pub const DESKTOP_NAME: &str = "desktop";

/// The environment variable that selects a surface when `--frontend` is absent.
pub const ENV_VAR: &str = "PEREGRINE_FRONTEND";

/// Which GUI surface a headed launch shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum Frontend {
	/// The session controller: chats, agents, sync (`peregrine-ui`).
	#[default]
	Desktop,
	/// The Void infinite-canvas terminal (`peregrine_void`, linked in-process).
	Void,
}

impl Frontend {
	/// The surface's canonical name.
	pub fn name(self) -> &'static str {
		match self {
			Frontend::Desktop => DESKTOP_NAME,
			Frontend::Void => VOID_NAME,
		}
	}

	/// The name the surface is known by in the environment. Aliases exist
	/// because a user reaching for "canvas" or "terminal" should not get the
	/// other surface.
	fn from_alias(value: &str) -> Option<Self> {
		match value {
			DESKTOP_NAME | "session" | "controller" => Some(Frontend::Desktop),
			VOID_NAME | "canvas" | "terminal" => Some(Frontend::Void),
			_ => None,
		}
	}
}

/// The outcome of resolving the surface: the chosen one, and anything the
/// caller should tell the user about how it was chosen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution {
	pub frontend: Frontend,
	/// Set when the requested surface was not understood. The default is still
	/// returned — a typo must not leave the user with no GUI at all — but the
	/// caller reports it rather than silently showing the other surface.
	pub warning:  Option<String>,
}

/// Resolve the surface: the explicit choice wins, then the environment, then
/// the default. An unrecognised environment value yields the default plus a
/// warning.
pub fn resolve(cli: Option<Frontend>, env: Option<&str>) -> Resolution {
	if let Some(frontend) = cli {
		return Resolution { frontend, warning: None };
	}
	let Some(raw) = env else {
		return Resolution { frontend: Frontend::default(), warning: None };
	};
	let value = raw.trim().to_ascii_lowercase();
	if value.is_empty() {
		return Resolution { frontend: Frontend::default(), warning: None };
	}
	match Frontend::from_alias(&value) {
		Some(frontend) => Resolution { frontend, warning: None },
		None => Resolution {
			frontend: Frontend::default(),
			warning:  Some(format!(
				"{ENV_VAR}={raw:?} is not a frontend (expected `{DESKTOP_NAME}` or `{VOID_NAME}`); using the default"
			)),
		},
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A bare launch must behave exactly as it did before the two surfaces were
	/// merged: the desktop session controller.
	#[test]
	fn default_surface_is_desktop() {
		assert_eq!(Frontend::default(), Frontend::Desktop);
		assert_eq!(resolve(None, None).frontend, Frontend::Desktop);
		assert_eq!(resolve(None, None).warning, None);
	}

	/// The flag beats the environment: an explicit choice is never overridden.
	#[test]
	fn explicit_choice_beats_environment() {
		let resolved = resolve(Some(Frontend::Void), Some("desktop"));
		assert_eq!(resolved.frontend, Frontend::Void);
		assert_eq!(resolved.warning, None);
	}

	/// The environment selects a surface when the flag is absent, including the
	/// aliases a user might reach for.
	#[test]
	fn environment_selects_the_surface() {
		for value in ["void", "VOID", " void ", "canvas", "terminal"] {
			let resolved = resolve(None, Some(value));
			assert_eq!(resolved.frontend, Frontend::Void, "value {value:?} should select void");
			assert_eq!(resolved.warning, None);
		}
		for value in ["desktop", "session", "controller"] {
			assert_eq!(resolve(None, Some(value)).frontend, Frontend::Desktop);
		}
	}

	/// A typo must not silently hand the user the other surface: the default is
	/// returned, and the caller is told why.
	#[test]
	fn unknown_environment_value_warns_and_falls_back() {
		let resolved = resolve(None, Some("viod"));
		assert_eq!(resolved.frontend, Frontend::Desktop);
		let warning = resolved.warning.expect("an unknown value must warn");
		assert!(warning.contains("viod"), "warning should name the value: {warning}");
		assert!(warning.contains(VOID_NAME), "warning should name the choices: {warning}");
	}

	/// The CLI exposes exactly the two canonical names, in a stable order.
	#[test]
	fn cli_exposes_exactly_two_surfaces() {
		let names: Vec<String> = Frontend::value_variants()
			.iter()
			.filter_map(|variant| variant.to_possible_value())
			.map(|possible| possible.get_name().to_owned())
			.collect();
		assert_eq!(names, vec![DESKTOP_NAME.to_string(), VOID_NAME.to_string()]);
	}

	/// One string, three places: the canonical name, the surface's own name and
	/// the environment value.
	#[test]
	fn names_are_one_string() {
		assert_eq!(Frontend::Void.name(), VOID_NAME);
		assert_eq!(Frontend::Desktop.name(), DESKTOP_NAME);
		assert_eq!(resolve(None, Some(VOID_NAME)).frontend, Frontend::Void);
	}
}
