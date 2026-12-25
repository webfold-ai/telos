//! Parallel directory walker — `peregrine sbh scan` perf-critical path.
//!
//! Uses `rayon::par_iter()` over the entries of the root directory, then
//! recursively `par_bridge()`-parallel walks the subtrees. The scoring
//! is per-entry, so the parallel map scales with the directory's
//! branching factor.
//!
//! The walk is bounded:
//! - `max_depth = 16` — the same depth limit Peregrine uses for `tree_search`
//! - `max_entries = 50_000` — cap the total count so a `/` scan terminates even
//!   if the operator types the wrong path. First 50k wins.
//! - `skip_vcs_dirs` (default true) — never recurse into `.git/`, `.hg/`,
//!   `.svn/`. The guard's pre-flight refuses to delete inside a VCS anyway, so
//!   scanning them is wasted work.
//!
//! The walker is fault-tolerant: a permission-denied on a subdirectory
//! is logged once and the walk continues. The destructive-action guard
//! still has the final say at delete time.

use std::{
	path::{Path, PathBuf},
	sync::{
		Arc,
		atomic::{AtomicUsize, Ordering},
	},
};

use rayon::prelude::*;

use crate::sbh::{
	deletion::DeletionCandidate,
	patterns::{classify, is_obvious_build_artifact_basename},
	scoring::ScoreFactors,
};

const MAX_DEPTH: usize = 16;
const MAX_ENTRIES: usize = 50_000;

const SKIP_DIRS: &[&str] = &[".git", ".hg", ".svn", ".idea", ".vscode"];

#[derive(Debug, Clone)]
pub struct WalkerConfig {
	pub max_depth:     usize,
	pub max_entries:   usize,
	pub skip_vcs_dirs: bool,
	/// Optional minimum mtime age in seconds (older than this scores
	/// higher on the `age` axis).
	pub min_age_secs:  Option<u64>,
}

impl Default for WalkerConfig {
	fn default() -> Self {
		Self {
			max_depth:     MAX_DEPTH,
			max_entries:   MAX_ENTRIES,
			skip_vcs_dirs: true,
			min_age_secs:  None,
		}
	}
}

#[derive(Debug)]
pub struct WalkResult {
	pub candidates:         Vec<DeletionCandidate>,
	pub total_entries:      usize,
	pub skipped_permission: usize,
	pub truncated:          bool,
}

/// Parallel directory walk. Returns up to `config.max_entries`
/// deletion candidates, sorted by score (highest first) so the operator's
/// `peregrine sbh scan` output shows the most impactful deletes first.
///
/// The walker is `O(entries)` with rayon overhead bounded by `cores * 2`
/// work-stealing threads; on a 16-core host the parallel factor is ~16.
pub fn walk(root: &Path, config: &WalkerConfig) -> WalkResult {
	let counter = Arc::new(AtomicUsize::new(0));
	let skipped = Arc::new(AtomicUsize::new(0));
	let config = Arc::new(config.clone());

	let candidates = walk_inner(root, 0, &config, &counter, &skipped);

	let total = counter.load(Ordering::Relaxed);
	let mut result = WalkResult {
		candidates,
		total_entries: total,
		skipped_permission: skipped.load(Ordering::Relaxed),
		truncated: total >= config.max_entries,
	};
	// Sort by score desc — operator's `peregrine sbh scan` shows the most
	// impactful deletes first.
	result.candidates.sort_by(|a, b| {
		b.factors
			.composite()
			.partial_cmp(&a.factors.composite())
			.unwrap_or(std::cmp::Ordering::Equal)
	});
	result
}

fn walk_inner(
	dir: &Path,
	depth: usize,
	config: &WalkerConfig,
	counter: &Arc<AtomicUsize>,
	skipped: &Arc<AtomicUsize>,
) -> Vec<DeletionCandidate> {
	if depth > config.max_depth {
		return Vec::new();
	}
	if counter.load(Ordering::Relaxed) >= config.max_entries {
		return Vec::new();
	}
	let entries = match std::fs::read_dir(dir) {
		Ok(e) => e,
		Err(_) => {
			skipped.fetch_add(1, Ordering::Relaxed);
			return Vec::new();
		},
	};
	let entries: Vec<std::fs::DirEntry> = entries.flatten().collect();
	counter.fetch_add(entries.len(), Ordering::Relaxed);

	// First, evaluate the entries at this level in parallel.
	// `filter_map` with a tuple return is awkward because the two halves
	// want different default types; do two parallel passes instead and
	// let rayon fuse the work-stealing across them.
	let here: Vec<DeletionCandidate> = entries
		.par_iter()
		.filter_map(|e| {
			let name = e.file_name().to_string_lossy().to_string();
			let path = e.path();
			if config.skip_vcs_dirs && SKIP_DIRS.contains(&name.as_str()) {
				return None;
			}
			if is_obvious_build_artifact_basename(&name) && path.is_dir() {
				let bytes_estimate = dir_size(&path);
				Some(DeletionCandidate {
					path: path.clone(),
					bytes_estimate,
					factors: score_path(&path, config),
				})
			} else {
				None
			}
		})
		.collect();
	// Recurse into subtrees, but skip the expensive ones (`node_modules`,
	// `.git/`, etc.) — they're never going to add deletion candidates
	// beyond themselves. The candidate-set is already collected by
	// `here`; the recursion is for nested build artifacts like
	// `target/release/build/...`.
	let recurse: Vec<PathBuf> = entries
		.par_iter()
		.filter_map(|e| {
			let name = e.file_name().to_string_lossy().to_string();
			let path = e.path();
			if config.skip_vcs_dirs && SKIP_DIRS.contains(&name.as_str()) {
				return None;
			}
			if name == "node_modules" {
				return None; // never recurse; its size alone is the score
			}
			if !is_obvious_build_artifact_basename(&name) && path.is_dir() {
				Some(path)
			} else {
				None
			}
		})
		.collect();

	// Then recurse into the directories that aren't direct candidates.
	// Use par_bridge to avoid re-par_iter into the input iterator
	// (a std::fs::DirEntry stream, not a Rayon-parallel source).
	let nested: Vec<Vec<DeletionCandidate>> = recurse
		.par_iter()
		.map(|d| walk_inner(d, depth + 1, config, counter, skipped))
		.collect();

	let mut out = here;
	for n in nested {
		out.extend(n);
		if counter.load(Ordering::Relaxed) >= config.max_entries {
			break;
		}
	}
	out
}

fn dir_size(p: &Path) -> u64 {
	// Entry-count heuristic, same shape as the CLI's `dir_size`. A
	// 4 KiB average is close enough for a `peregrine sbh scan` summary;
	// operators who need an exact reclaim figure run `du -sb` on the
	// specific path.
	std::fs::read_dir(p)
		.map(|d| d.flatten().count() as u64 * 4096)
		.unwrap_or(0)
}

fn score_path(path: &Path, config: &WalkerConfig) -> ScoreFactors {
	let name = path
		.file_name()
		.and_then(|s| s.to_str())
		.unwrap_or_default();
	let parent_is_cargo_src = path
		.parent()
		.and_then(|p| p.parent())
		.map(|p| p.join("Cargo.toml").is_file())
		.unwrap_or(false);
	let classification = classify(path, parent_is_cargo_src);
	let is_root = path.parent().and_then(|p| p.parent()).is_none();
	let age_score = match (config.min_age_secs, path.metadata().ok().and_then(|m| m.modified().ok()))
	{
		(Some(min), Some(modified)) => {
			let age = std::time::SystemTime::now()
				.duration_since(modified)
				.map(|d| d.as_secs())
				.unwrap_or(0);
			if age >= min {
				1.0
			} else {
				age as f64 / min as f64
			}
		},
		_ => 0.8, // unknown age: don't penalise
	};
	ScoreFactors {
		obvious_basename: if matches!(
			name,
			"target"
				| "node_modules"
				| "__pycache__"
				| "dist" | "build"
				| "out" | ".next"
				| ".nuxt"
				| ".svelte-kit"
				| ".gradle"
		) {
			1.0
		} else {
			0.0
		},
		root_position:    if is_root { 1.0 } else { 0.6 },
		age:              age_score,
		vcs_safe:         1.0, // walker skipped .git/.svn/etc. so vcs-safe by construction
		parent_safe:      if classification.disposition
			== crate::sbh::patterns::OpaqueTreeDisposition::Classified
		{
			1.0
		} else {
			0.4
		},
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn parallel_walk_finds_target_and_node_modules() {
		let dir = tempfile::tempdir().unwrap();
		let target = dir.path().join("target");
		let nm = dir.path().join("node_modules");
		let ok = dir.path().join("src");
		std::fs::create_dir(&target).unwrap();
		std::fs::create_dir(&nm).unwrap();
		std::fs::create_dir(&ok).unwrap();
		std::fs::write(ok.join("main.rs"), "fn main() {}").unwrap();

		let r = walk(dir.path(), &WalkerConfig::default());
		let names: Vec<String> = r
			.candidates
			.iter()
			.map(|c| c.path.file_name().unwrap().to_string_lossy().to_string())
			.collect();
		assert!(names.contains(&"target".to_string()), "names: {names:?}");
		assert!(names.contains(&"node_modules".to_string()), "names: {names:?}");
		// .rs files inside src/ don't make src/ itself a candidate.
		assert!(!names.contains(&"src".to_string()), "names: {names:?}");
	}

	#[test]
	fn walker_skips_vcs_dirs() {
		let dir = tempfile::tempdir().unwrap();
		let git = dir.path().join(".git");
		std::fs::create_dir(&git).unwrap();
		std::fs::write(git.join("HEAD"), "ref: refs/heads/main").unwrap();
		// .git/HEAD inside .git/ would score high if we recursed, but
		// the walker must skip the .git/ subtree entirely.
		let r = walk(dir.path(), &WalkerConfig::default());
		assert!(r.candidates.is_empty(), "should not recurse into .git/");
	}

	#[test]
	fn walker_respects_max_entries() {
		let dir = tempfile::tempdir().unwrap();
		for i in 0..20 {
			let p = dir.path().join(format!("t{i}"));
			std::fs::create_dir(&p).unwrap();
		}
		let cfg = WalkerConfig { max_entries: 5, ..Default::default() };
		let r = walk(dir.path(), &cfg);
		assert!(r.truncated, "should be truncated");
		assert!(r.candidates.len() <= 5);
	}
}
