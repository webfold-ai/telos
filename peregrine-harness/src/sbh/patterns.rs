//! Artifact pattern classification — straight port of
//! `syndesi_sbh::scanner::patterns::ArtifactCategory` + the obvious-build
//! heuristics Peregrine itself uses. No external state; pure functions.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactCategory {
	/// Cargo `target/` (debug / release / custom).
	CargoTarget,
	/// Node `node_modules/` (root-level only — nested `node_modules` is
	/// treated as a separate signal that the parent is itself a
	/// workspace).
	NodeModules,
	/// Python `__pycache__/` / `.pyc` files / `.pytest_cache/`.
	PythonCache,
	/// Build wrapper: `dist/`, `build/`, `out/`, `.next/`, `target/`.
	BuildOutput,
	/// Editor / IDE: `.idea/`, `.vscode/`, `*.swp`.
	Editor,
	/// VCS metadata: `.git/`, `.hg/`, `.svn/`.
	Vcs,
	/// OS noise: `.DS_Store`, `Thumbs.db`, `desktop.ini`.
	OsNoise,
	/// Generic tmp / cache (anywhere in tree, capped by age).
	TmpCache,
	/// Not a deletion candidate.
	NotArtifact,
}

#[derive(Debug, Clone)]
pub struct StructuralSignals {
	pub category:            ArtifactCategory,
	pub is_root:             bool,
	pub is_inside_cargo_src: bool,
	pub contains_git:        bool,
	pub is_writable_parent:  bool,
	pub age_seconds:         Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpaqueTreeDisposition {
	/// Tree of files of unknown purpose; conservative — only delete if
	/// the registry whitelist says so.
	Conservative,
	/// Tree with at least one known extension / filename signature; can
	/// be classified.
	Classified,
	/// Opaque tree inside another opaque tree (double-nested). Refuse
	/// unless explicit `Review` ack.
	RefuseNested,
}

#[derive(Debug, Clone)]
pub struct ArtifactClassification {
	pub category:    ArtifactCategory,
	pub disposition: OpaqueTreeDisposition,
	pub label:       String,
}

/// `true` when the basename alone screams "build artifact" — short-circuits
/// the full heuristic so `target/`, `dist/`, `build/`, `node_modules/`,
/// `__pycache__/` are caught even when the parent tree looks opaque.
pub fn is_obvious_build_artifact_basename(name: &str) -> bool {
	matches!(
		name,
		"target"
			| "node_modules"
			| "__pycache__"
			| ".pytest_cache"
			| "dist"
			| "build"
			| "out"
			| ".next"
			| ".nuxt"
			| ".svelte-kit"
			| ".gradle"
			| ".idea"
			| ".vscode"
			| ".DS_Store"
			| "Thumbs.db"
	)
}

/// Classify by basename + parent. `is_root` is `true` if the candidate is
/// a top-level entry of the worktree (not a nested child of a known
/// source tree).
pub fn classify(candidate: &Path, parent_is_cargo_src: bool) -> ArtifactClassification {
	let name = candidate
		.file_name()
		.and_then(|s| s.to_str())
		.unwrap_or_default();
	let label = name.to_string();
	if is_obvious_build_artifact_basename(name) {
		return match name {
			"target" | ".gradle" => ArtifactClassification {
				category: ArtifactCategory::CargoTarget,
				disposition: OpaqueTreeDisposition::Classified,
				label,
			},
			"node_modules" => ArtifactClassification {
				category: ArtifactCategory::NodeModules,
				disposition: OpaqueTreeDisposition::Classified,
				label,
			},
			"__pycache__" | ".pytest_cache" => ArtifactClassification {
				category: ArtifactCategory::PythonCache,
				disposition: OpaqueTreeDisposition::Classified,
				label,
			},
			"dist" | "build" | "out" | ".next" | ".nuxt" | ".svelte-kit" => ArtifactClassification {
				category: ArtifactCategory::BuildOutput,
				disposition: OpaqueTreeDisposition::Classified,
				label,
			},
			".idea" | ".vscode" => ArtifactClassification {
				category: ArtifactCategory::Editor,
				disposition: OpaqueTreeDisposition::Classified,
				label,
			},
			".DS_Store" | "Thumbs.db" => ArtifactClassification {
				category: ArtifactCategory::OsNoise,
				disposition: OpaqueTreeDisposition::Classified,
				label,
			},
			_ => ArtifactClassification {
				category: ArtifactCategory::NotArtifact,
				disposition: OpaqueTreeDisposition::Conservative,
				label,
			},
		};
	}
	if parent_is_cargo_src {
		// We're inside `src/` of a Cargo crate. Refuse to classify — the
		// `deletion` guard has a separate check (no `.git/` inside, not
		// a source root misclassification), and this branch keeps it
		// conservative.
		return ArtifactClassification {
			category: ArtifactCategory::NotArtifact,
			disposition: OpaqueTreeDisposition::Conservative,
			label,
		};
	}
	ArtifactClassification {
		category: ArtifactCategory::NotArtifact,
		disposition: OpaqueTreeDisposition::Conservative,
		label,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn obvious_names_classified() {
		for name in ["target", "node_modules", "dist", "build", "out", "__pycache__"] {
			assert!(is_obvious_build_artifact_basename(name), "{name} should match");
		}
	}

	#[test]
	fn non_obvious_does_not_match() {
		for name in ["src", "tests", "README.md", "Cargo.toml"] {
			assert!(!is_obvious_build_artifact_basename(name), "{name} should not match");
		}
	}

	#[test]
	fn cargo_src_refuses_classification() {
		let path = Path::new("/work/foo/src/subdir");
		let cls = classify(path, true);
		assert_eq!(cls.category, ArtifactCategory::NotArtifact);
		assert_eq!(cls.disposition, OpaqueTreeDisposition::Conservative);
	}

	#[test]
	fn target_classified_as_cargo_target() {
		let path = Path::new("/work/foo/target");
		let cls = classify(path, false);
		assert_eq!(cls.category, ArtifactCategory::CargoTarget);
	}

	#[test]
	fn node_modules_classified() {
		let path = Path::new("/work/foo/node_modules");
		let cls = classify(path, false);
		assert_eq!(cls.category, ArtifactCategory::NodeModules);
	}
}
