//! D4: the per-class evidence types, the stratified gate and the ranking key
//! (`docs/EVOLVER.md` D4).
//!
//! Split out of `super` to meet the per-file size cap. Every item below is the body it
//! carried in `super`, unchanged. The four `pub` items that were module-private in `super`
//! are `pub` here only so `super` can name them: `super` re-exports the three helpers at
//! `pub(crate)` and the four evidence types at `pub`, under their own names, so every path
//! outside this module is the path it was before the split.

use super::{Decision, Verdict};

/// Whether a declared user class has a corpus (`docs/EVOLVER.md` D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorpusState {
    /// The class has a corpus. `S_u'`, `M_u` and `δ_u` are measured and its floor binds.
    Covered,
    /// The class is declared but has no corpus yet. Reported `not_loop_covered`; never blocking.
    NoCorpus,
}

/// One declared user class's slice of a candidate's evaluation (`docs/EVOLVER.md` D4).
///
/// `S`, `M` and `δ` are per class, so the slice carries all three; the pooled mean on
/// [`Candidate::s`](super::Candidate::s) is a summary of these, never a substitute for them.
/// A cold-start class uses
/// the shared stratum until a corpus exists, which is [`CorpusState::NoCorpus`].
#[derive(Clone, Debug, PartialEq)]
pub struct ClassSlice {
    /// Declared class id (`workspace`, `companion`, `operator`, or a sub-class).
    pub class: String,
    pub corpus: CorpusState,
    /// `S_u'`: the candidate's score on this class.
    pub s_prime: Option<f64>,
    /// `M_u`: the class high-water mark the ratchet holds.
    pub m: Option<f64>,
    /// `δ_u`: the class noise band, `z · sd(null ΔS_u)`.
    pub delta: Option<f64>,
    /// Declared class priority, lower first: safety-relevant classes are ranked first.
    pub priority: u8,
}

impl ClassSlice {
    /// A covered class with all three measurements present.
    pub fn covered(class: &str, s_prime: f64, m: f64, delta: f64, priority: u8) -> Self {
        Self {
            class: class.to_string(),
            corpus: CorpusState::Covered,
            s_prime: Some(s_prime),
            m: Some(m),
            delta: Some(delta),
            priority,
        }
    }

    /// A declared class with no corpus yet: `not_loop_covered`.
    pub fn no_corpus(class: &str, priority: u8) -> Self {
        Self {
            class: class.to_string(),
            corpus: CorpusState::NoCorpus,
            s_prime: None,
            m: None,
            delta: None,
            priority,
        }
    }
}

/// The per-class outcome of the D4 gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassOutcome {
    /// `S_u' ≥ M_u + δ_u`: the class clears its floor and carries the gain.
    AboveCeiling,
    /// `M_u − δ_u ≤ S_u' < M_u + δ_u`: the class clears its floor without carrying the gain.
    ClearedFloor,
    /// `S_u' < M_u − δ_u`: the class regressed past its own floor.
    BelowFloor,
    /// The class has no corpus: reported, and blocking nothing.
    NotLoopCovered,
    /// The class has a corpus but this candidate carries no finite measurement for it.
    EvidenceMissing,
    /// A shared edit was scored on a subset of the classes the round is scoring.
    OmittedClass,
}

/// The D4 report for one class, carried in [`Decision`] so a receipt can show the slice map.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassReport {
    pub class: String,
    pub corpus: CorpusState,
    pub outcome: ClassOutcome,
    pub priority: u8,
    pub s_prime: Option<f64>,
    pub m: Option<f64>,
    pub delta: Option<f64>,
}

/// Apply the D4 stratified gate to one already-admissible [`Decision`].
///
/// Returns `true` when the candidate stays admissible. The gate is the only thing that stops a
/// pooled-mean gain from carrying a class regression, and it runs *before* any weight is read:
///
/// - every class with a corpus MUST report finite `S_u'`, `M_u`, `δ_u` ([`ClassOutcome::EvidenceMissing`]);
/// - every such class MUST satisfy `S_u' ≥ M_u − δ_u` ([`ClassOutcome::BelowFloor`]);
/// - at least one such class MUST satisfy `S_u' ≥ M_u + δ_u`;
/// - a class with no corpus is reported [`ClassOutcome::NotLoopCovered`] and blocks nothing;
/// - a `shared_edit` MUST carry a slice for every class in `round_classes`.
pub fn d4_gate(d: &mut Decision, round_classes: &[String]) -> bool {
    let mut reports: Vec<ClassReport> = Vec::with_capacity(d.class_reports.len());
    let mut breaches: Vec<String> = Vec::new();
    let mut omissions: Vec<&str> = Vec::new();
    let mut above_ceiling = 0usize;
    let mut covered = 0usize;

    if d.shared_edit {
        for class in round_classes {
            if !d.class_reports.iter().any(|report| &report.class == class) {
                omissions.push(class);
            }
        }
    }

    for report in &d.class_reports {
        // A class with no corpus is reported and blocks nothing, whatever it carries.
        let outcome = if report.corpus == CorpusState::NoCorpus {
            ClassOutcome::NotLoopCovered
        } else {
            match report.s_prime.zip(report.m).zip(report.delta) {
                Some(((s_prime, m), delta))
                    if s_prime.is_finite()
                        && m.is_finite()
                        && delta.is_finite()
                        && delta >= 0.0 =>
                {
                    covered += 1;
                    if s_prime < m - delta {
                        breaches.push(format!(
                            "{} S_u' {:+.4} < M_u {:+.4} - delta_u {:.4} = {:+.4}",
                            report.class,
                            s_prime,
                            m,
                            delta,
                            m - delta
                        ));
                        ClassOutcome::BelowFloor
                    } else if s_prime >= m + delta {
                        above_ceiling += 1;
                        ClassOutcome::AboveCeiling
                    } else {
                        ClassOutcome::ClearedFloor
                    }
                }
                _ => ClassOutcome::EvidenceMissing,
            }
        };
        reports.push(ClassReport {
            outcome,
            ..report.clone()
        });
    }

    for class in &omissions {
        reports.push(ClassReport {
            class: (*class).to_string(),
            corpus: CorpusState::Covered,
            outcome: ClassOutcome::OmittedClass,
            priority: u8::MAX,
            s_prime: None,
            m: None,
            delta: None,
        });
    }
    reports.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| a.class.cmp(&b.class))
    });
    d.class_reports = reports;

    if !omissions.is_empty() {
        d.verdict = Verdict::ClassFloor;
        d.admissible = false;
        d.reason = format!(
            "D4: shared edit MUST clear every class floor; no slice for {} (round classes: {})",
            omissions.join(", "),
            round_classes.join(", ")
        );
        return false;
    }
    if !breaches.is_empty() {
        d.verdict = Verdict::ClassFloor;
        d.admissible = false;
        d.reason = format!(
            "D4: per-class floor refused the candidate; pooled mean does not mask a class \
             regression: {}",
            breaches.join("; ")
        );
        return false;
    }
    if covered > 0 && above_ceiling == 0 {
        d.verdict = Verdict::ClassFloor;
        d.admissible = false;
        d.reason = format!(
            "D4: no class reached S_u' >= M_u + delta_u ({} class(es) with a corpus cleared only \
             their floor); the shared stratum is not a substitute",
            covered
        );
        return false;
    }
    if covered == 0 {
        d.verdict = Verdict::ClassFloor;
        d.admissible = false;
        d.reason = "D4: no class carries a corpus-backed slice; a pooled mean alone is not \
                    admissible evidence (all classes not_loop_covered)"
            .to_string();
        return false;
    }
    true
}

/// The D4 ranking key: per-class margins in declared priority order, then the pooled mean
/// margin over the surviving classes, then the scalar tie-break weight.
///
/// The class vector comes first, so the highest-priority class decides; the pooled mean only
/// ranks candidates that already cleared every floor; the scalar weight is reached only when
/// both are exactly equal.
pub fn d4_rank_key(d: &Decision) -> Vec<f64> {
    let mut key: Vec<f64> = Vec::new();
    let mut pooled = 0.0;
    let mut counted = 0usize;
    for report in &d.class_reports {
        if let (Some(s_prime), Some(m)) = (report.s_prime, report.m) {
            if report.outcome != ClassOutcome::NotLoopCovered
                && s_prime.is_finite()
                && m.is_finite()
            {
                key.push(s_prime - m);
                pooled += s_prime - m;
                counted += 1;
            }
        }
    }
    if counted > 0 {
        key.push(pooled / counted as f64);
    }
    key.push(d.class_weight);
    key
}

/// Total order over [`d4_rank_key`] vectors, shorter keys padded with `-inf`.
pub fn cmp_d4_key(a: &[f64], b: &[f64]) -> std::cmp::Ordering {
    for i in 0..a.len().max(b.len()) {
        let left = a.get(i).copied().unwrap_or(f64::NEG_INFINITY);
        let right = b.get(i).copied().unwrap_or(f64::NEG_INFINITY);
        let ord = left
            .partial_cmp(&right)
            .unwrap_or(std::cmp::Ordering::Equal);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}
