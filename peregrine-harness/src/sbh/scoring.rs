//! Multi-factor scoring — port of
//! `syndesi_sbh::scanner::scoring::CandidacyScore`.
//!
//! Score is in `[0.0, 1.0]`. Above [`MIN_FOR_AUTO`] the candidate is auto-
//! eligible; above [`MIN_FOR_REVIEW`] it needs human review; below either
//! the score is too low to consider.

/// Auto-eligible threshold. Above this score, the destructive-action
/// guard will delete without a
/// [`Review`](crate::sbh::deletion::CheckedDeletion::Review) verdict.
pub const MIN_FOR_AUTO: f64 = 0.85;

/// Review-required threshold. Between `MIN_FOR_REVIEW` and `MIN_FOR_AUTO`
/// the guard will set the verdict to `Review` so the operator decides.
pub const MIN_FOR_REVIEW: f64 = 0.50;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoreFactors {
	/// 0..=1 — the basename was on the obvious-build-artifact list.
	pub obvious_basename: f64,
	/// 0..=1 — the path is at the worktree root.
	pub root_position:    f64,
	/// 0..=1 — the file mtime is older than 1 day (deletable build artifact
	/// is usually stale).
	pub age:              f64,
	/// 0..=1 — no VCS / lockfile is touched by the deletion.
	pub vcs_safe:         f64,
	/// 0..=1 — parent is writable and not a Cargo source root.
	pub parent_safe:      f64,
}

impl ScoreFactors {
	/// Geometric-ish mean — penalises any single low factor.
	pub fn composite(&self) -> f64 {
		let parts =
			[self.obvious_basename, self.root_position, self.age, self.vcs_safe, self.parent_safe];
		let prod: f64 = parts.iter().product();
		prod.powf(1.0 / parts.len() as f64)
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
	/// Below `MIN_FOR_REVIEW` — leave alone.
	Keep,
	/// Between thresholds — operator must look.
	Review,
	/// Above `MIN_FOR_AUTO` — destructive-action guard may proceed.
	Auto,
}

pub fn classify(score: f64) -> Verdict {
	if score >= MIN_FOR_AUTO {
		Verdict::Auto
	} else if score >= MIN_FOR_REVIEW {
		Verdict::Review
	} else {
		Verdict::Keep
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn obvious_target_scores_above_auto() {
		let f = ScoreFactors {
			obvious_basename: 1.0,
			root_position:    1.0,
			age:              0.9,
			vcs_safe:         1.0,
			parent_safe:      1.0,
		};
		let s = f.composite();
		assert!(s >= MIN_FOR_AUTO);
		assert_eq!(classify(s), Verdict::Auto);
	}

	#[test]
	fn obscure_path_below_review() {
		let f = ScoreFactors {
			obvious_basename: 0.1,
			root_position:    0.1,
			age:              0.5,
			vcs_safe:         0.5,
			parent_safe:      0.5,
		};
		assert!(f.composite() < MIN_FOR_REVIEW);
	}

	#[test]
	fn composite_penalises_low_factors() {
		let high = ScoreFactors {
			obvious_basename: 1.0,
			root_position:    1.0,
			age:              1.0,
			vcs_safe:         1.0,
			parent_safe:      1.0,
		};
		let one_low = ScoreFactors { obvious_basename: 0.0, ..high };
		assert!(high.composite() > one_low.composite());
	}
}
