//! Reviewer personas and document standards, embedded from static `.md` files.
//!
//! The files are verbatim copies of google/elephant-goldfish-model
//! (Apache-2.0); see `NOTICE`. Prompts live in static markdown, never in code
//! (repository rule).

/// A goldfish reviewer persona: a shortname and the persona prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Persona {
	pub shortname: &'static str,
	pub body:      &'static str,
}

/// A document standard a reviewer is judged against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standard {
	pub shortname: &'static str,
	pub body:      &'static str,
}

pub const PERSONAS: [Persona; 7] = [
	Persona { shortname: "design_critic", body: include_str!("../prompts/design_critic.md") },
	Persona {
		shortname: "codebase_details",
		body:      include_str!("../prompts/codebase_details.md"),
	},
	Persona { shortname: "comprehension", body: include_str!("../prompts/comprehension.md") },
	Persona {
		shortname: "implementation_readiness",
		body:      include_str!("../prompts/implementation_readiness.md"),
	},
	Persona { shortname: "structural", body: include_str!("../prompts/structural.md") },
	Persona { shortname: "style", body: include_str!("../prompts/style.md") },
	Persona { shortname: "zoom_out", body: include_str!("../prompts/zoom_out.md") },
];

pub const STANDARDS: [Standard; 6] = [
	Standard {
		shortname: "feature-spec-standard",
		body:      include_str!("../standards/feature-spec-standard.md"),
	},
	Standard {
		shortname: "heilmeier-standard",
		body:      include_str!("../standards/heilmeier-standard.md"),
	},
	Standard {
		shortname: "implementation-readiness-standard",
		body:      include_str!("../standards/implementation-readiness-standard.md"),
	},
	Standard {
		shortname: "re-implementation-standard",
		body:      include_str!("../standards/re-implementation-standard.md"),
	},
	Standard {
		shortname: "zoom-out-standard",
		body:      include_str!("../standards/zoom-out-standard.md"),
	},
	// Webfold's own standard, not an upstream copy; see NOTICE.
	Standard {
		shortname: "wf-rd-001-standard",
		body:      include_str!("../standards/wf-rd-001-standard.md"),
	},
];

pub fn persona(shortname: &str) -> Option<Persona> {
	PERSONAS.iter().copied().find(|p| p.shortname == shortname)
}

pub fn standard(shortname: &str) -> Option<Standard> {
	STANDARDS.iter().copied().find(|s| s.shortname == shortname)
}

/// The tools a goldfish reviewer is given. Read-only by construction.
pub const REVIEWER_TOOLS: [&str; 3] = ["Read", "Grep", "Glob"];
