//! Solvability/headroom fixtures; all tasks, independent of a selected split.
use super::{
    isolation::TrialWork,
    oracle::{self, GradeLimits},
    suite::Suite,
};
use anyhow::{bail, Context};

/// A solvability input is only usable as a measurement when it is a certified
/// COMPLETE observation. A grader fault, a campaign total-deadline truncation,
/// or any slot without a candidate verdict is unobserved instrument work: it is
/// neither measured headroom nor a measured zero, so it is refused before it can
/// enter the mean. An incomplete seed must not supply headroom and an incomplete
/// reference must not certify the task.
pub(crate) fn require_complete_observation(
    id: &str,
    role: &str,
    grade: &oracle::Grade,
) -> anyhow::Result<()> {
    if !grade.status.is_complete() || grade.observed() != grade.total {
        bail!(
            "{id}: {role} grade is incomplete ({}; observed {}/{}); refusing to score an unobserved slot",
            grade.status.name(),
            grade.observed(),
            grade.total
        );
    }
    Ok(())
}

pub fn check(suite: &Suite) -> anyhow::Result<()> {
    let mut seed_sum = 0.0;
    for id in suite.tasks.keys() {
        let task = suite.root.join("tasks").join(id);
        let seed = TrialWork::new()?;
        crate::suite_cmd::copy_dir(&task.join("seed"), seed.as_path())?;
        let seed_grade = oracle::grade(&task, seed.as_path(), GradeLimits::production())?;
        require_complete_observation(id, "seed", &seed_grade)?;
        let reference = TrialWork::new()?;
        crate::suite_cmd::copy_dir(&task.join("seed"), reference.as_path())?;
        let file = suite.root.join("reference").join(format!("{id}.py"));
        let directory = suite.root.join("reference").join(id);
        if file.is_file() {
            std::fs::copy(file, reference.as_path().join("solution.py"))?;
        } else if directory.is_dir() {
            crate::suite_cmd::copy_dir(&directory, reference.as_path())?;
        } else {
            bail!("{id}: missing reference");
        }
        let ref_grade = oracle::grade(&task, reference.as_path(), GradeLimits::production())?;
        require_complete_observation(id, "reference", &ref_grade)?;
        if ref_grade.passed != ref_grade.total {
            bail!(
                "{id}: reference failed {}/{}",
                ref_grade.passed,
                ref_grade.total
            );
        }
        if seed_grade.passed == seed_grade.total {
            bail!("{id}: seed has no headroom");
        }
        oracle::fixed_score_micros(seed_grade.passed, seed_grade.total)
            .context("invalid seed counts")?;
        let score = seed_grade.score();
        seed_sum += score;
        println!(
            "{id}: seed={score:.6} ({}/{}) reference=1.000000 ({}/{})",
            seed_grade.passed, seed_grade.total, ref_grade.passed, ref_grade.total
        );
    }
    println!(
        "seed mean={:.6}; Rust oracle references pass; calibration remains unmeasured",
        seed_sum / suite.tasks.len() as f64
    );
    Ok(())
}
