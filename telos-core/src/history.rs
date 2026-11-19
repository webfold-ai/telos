//! The edit history L_t and the summaries the paper computes from it.
//!
//! ```text
//!     L_t = {(t_i, l_i, h_i, d_i, dS_i, dC_i, a_i) : i <= n_t}
//!     T_t = {l_i : i <= n_t}                       (tried components)
//!     g_t(l) = max{dS_i : l_i = l, t - t_i <= n_prune}
//!     B_t = {l in T_t : g_t(l) <= 0}               (prune set)
//! ```
//!
//! One record per EDIT. A candidate that bundles n edits carries the same
//! measurement on every record; unmeasured candidates (critic reject, smoke fail,
//! invalid eval) have `delta_s = None` and do not enter `T_t` or `g_t`.
//!
//! `a_i`, `predicted_affected`, is the hypothesis about which components the edit
//! reaches; it enters no summary here and is read by [`crate::attribution`]'s
//! W08 scoreboard, which ranks it against the measured deltas.
//!
//! Storage is behind [`HistoryStore`] so the backend can move to apeiron's
//! `Table` without touching the summaries.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::components::K;

pub const MEASURED_OUTCOMES: &[&str] = &["ACCEPTED", "REJECTED", "LOST"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct EditRecord {
    pub t: i64,
    #[serde(default)]
    pub variant: Option<String>,
    #[serde(default)]
    pub edit_id: Option<String>,
    #[serde(default)]
    pub component: Option<String>,
    #[serde(default)]
    pub hypothesis: Option<String>,
    #[serde(default)]
    pub targets_mode: Option<String>,
    #[serde(default)]
    pub predicted_affected: Option<Vec<String>>,
    #[serde(default)]
    pub diff: Option<String>,
    #[serde(default)]
    pub delta_s: Option<f64>,
    #[serde(default)]
    pub delta_c: Option<f64>,
    #[serde(default)]
    pub accepted: bool,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub s: Option<f64>,
    #[serde(default)]
    pub c: Option<f64>,
    #[serde(default)]
    pub bundle: usize,
    #[serde(default)]
    pub detail: String,
}

/// Where L_t lives. `MemStore` is the M0 backend; an apeiron `Table`-backed
/// store implements the same trait later.
pub trait HistoryStore {
    fn records(&self) -> Vec<EditRecord>;
    fn append(&mut self, rec: EditRecord) -> anyhow::Result<()>;
    fn replace_round(&mut self, t: i64) -> anyhow::Result<()>;
}

#[derive(Default)]
pub struct MemStore {
    records: Vec<EditRecord>,
}

impl HistoryStore for MemStore {
    fn records(&self) -> Vec<EditRecord> {
        self.records.clone()
    }
    fn append(&mut self, rec: EditRecord) -> anyhow::Result<()> {
        self.records.push(rec);
        Ok(())
    }
    fn replace_round(&mut self, t: i64) -> anyhow::Result<()> {
        self.records.retain(|r| r.t != t || r.edit_id.is_none());
        Ok(())
    }
}

/// JSONL-backed store (resume-safe, one record per line).
pub struct JsonlStore {
    path: std::path::PathBuf,
}

impl JsonlStore {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(Self {
            path: path.to_path_buf(),
        })
    }
}

impl HistoryStore for JsonlStore {
    fn records(&self) -> Vec<EditRecord> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }
    fn append(&mut self, rec: EditRecord) -> anyhow::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(f, "{}", serde_json::to_string(&rec)?)?;
        Ok(())
    }
    fn replace_round(&mut self, t: i64) -> anyhow::Result<()> {
        let kept: Vec<EditRecord> = self
            .records()
            .into_iter()
            .filter(|r| r.t != t || r.edit_id.is_none())
            .collect();
        let mut out = String::new();
        for r in kept {
            out.push_str(&serde_json::to_string(&r)?);
            out.push('\n');
        }
        std::fs::write(&self.path, out)?;
        Ok(())
    }
}

pub struct History<S: HistoryStore> {
    pub store: S,
}

impl<S: HistoryStore> History<S> {
    pub fn new(store: S) -> Self {
        Self { store }
    }

    pub fn records(&self) -> Vec<EditRecord> {
        self.store.records()
    }

    /// Records with a measurement on a known component (the ones that count).
    pub fn measured(&self) -> Vec<EditRecord> {
        self.store
            .records()
            .into_iter()
            .filter(|r| {
                r.delta_s.is_some() && r.component.as_deref().is_some_and(|c| K.contains(&c))
            })
            .collect()
    }

    /// T_t: components with at least one measured edit.
    pub fn tried(&self) -> BTreeSet<String> {
        self.measured()
            .into_iter()
            .filter_map(|r| r.component)
            .collect()
    }

    /// The accepted machinery currently in the incumbent, per component.
    pub fn accepted_edits(&self) -> BTreeMap<String, Vec<EditRecord>> {
        let mut out: BTreeMap<String, Vec<EditRecord>> =
            K.iter().map(|c| (c.to_string(), Vec::new())).collect();
        for r in self.records() {
            if r.accepted {
                if let Some(c) = r.component.clone() {
                    if let Some(v) = out.get_mut(&c) {
                        v.push(r);
                    }
                }
            }
        }
        out
    }

    pub fn incumbent_component_counts(&self) -> BTreeMap<String, usize> {
        self.accepted_edits()
            .into_iter()
            .map(|(k, v)| (k, v.len()))
            .collect()
    }

    /// g_t(l) for every tried component; `None` when nothing recent.
    pub fn yield_g(&self, t: i64, n_prune: i64) -> BTreeMap<String, Option<f64>> {
        let mut g: BTreeMap<String, Option<f64>> =
            self.tried().into_iter().map(|c| (c, None)).collect();
        for r in self.measured() {
            if crate::cores::history::in_window(t - r.t, n_prune) {
                if let (Some(c), Some(d)) = (r.component, r.delta_s) {
                    let e = g.entry(c).or_insert(None);
                    *e = Some(e.map_or(d, |v| v.max(d)));
                }
            }
        }
        g
    }

    /// The W08 attribution scoreboard over the store's records: every candidate's
    /// `predicted_affected` hypothesis beside its measured per-component deltas
    /// (`crate::attribution`). Reporting-only — it feeds no selection decision.
    ///
    /// `band` is the round's noise floor; a non-finite or negative band is refused
    /// rather than defaulted.
    pub fn attribution_board(
        &self,
        band: f64,
    ) -> Result<crate::attribution::AttributionBoard, crate::attribution::BandError> {
        crate::attribution::scoreboard(&self.store.records(), band)
    }

    /// B_t with, for each component, the accepted machinery to remove.
    pub fn prune_set(&self, t: i64, n_prune: i64) -> Vec<PruneEntry> {
        let g = self.yield_g(t, n_prune);
        let acc = self.accepted_edits();
        g.into_iter()
            .filter(|(_, v)| v.is_none_or(|d| d <= 0.0))
            .map(|(component, recent)| PruneEntry {
                accepted: acc.get(&component).cloned().unwrap_or_default(),
                recent_best_gain: recent,
                component,
            })
            .collect()
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PruneEntry {
    pub component: String,
    pub recent_best_gain: Option<f64>,
    pub accepted: Vec<EditRecord>,
}

/// `sigma_t = 1[S_t - S_{t-w} <= delta]`; 0 while fewer than w rounds exist.
///
/// The window bounds stay integer; the comparison quantizes the f64 levels to
/// nanounits (encoding boundary, `docs/PROOF.md` §1) and runs through the frozen
/// core `cores::history::stall_at`.
pub fn stall_flag(trajectory: &[f64], t: usize, w: usize, delta: f64) -> bool {
    if t < w || t >= trajectory.len() || t - w >= trajectory.len() {
        return false;
    }
    crate::cores::history::stall_at(
        quantize_nano(trajectory[t - w]),
        quantize_nano(trajectory[t]),
        quantize_nano(delta),
    )
}

/// Encoding boundary: score (bounded) → i64 nanounits. Saturating; NaN → 0.
fn quantize_nano(v: f64) -> i64 {
    // Difference-safe band: the frozen core computes `cur - prev`, so saturation
    // stays at a quarter of the i64 range; the difference of two quantized
    // levels can therefore never overflow.
    const NANO_SAT: i64 = i64::MAX / 4;
    if v.is_nan() {
        return 0;
    }
    let scaled = v * 1e9;
    if scaled >= NANO_SAT as f64 {
        NANO_SAT
    } else if scaled <= -(NANO_SAT as f64) {
        -NANO_SAT
    } else {
        scaled.round() as i64
    }
}

/// E_t = (sigma_t, U_t, m_draft) plus the text handed to the proposer.
#[derive(Clone, Debug)]
pub struct Exploration {
    pub sigma: bool,
    pub untried: Vec<String>,
    pub m_draft: usize,
    pub text: String,
}

pub fn exploration(stall: bool, tried: &BTreeSet<String>, m_draft: usize) -> Exploration {
    let untried: Vec<String> = K
        .iter()
        .filter(|c| !tried.contains(**c))
        .map(|c| c.to_string())
        .collect();
    let text = if stall && !untried.is_empty() {
        format!(
            "STALL: the incumbent has not moved by more than the noise band over the last \
             rounds (sigma_t = 1). {m_draft} candidate slot(s) this round are RESERVED for \
             exploratory edits on components the run has never exercised: {untried:?}."
        )
    } else if !untried.is_empty() {
        format!(
            "Components not yet exercised in this run: {untried:?}. Not mandatory this round \
             (sigma_t = 0), but evidence about them is still missing."
        )
    } else {
        "Every component in K has been exercised at least once.".to_string()
    };
    Exploration {
        sigma: stall,
        untried,
        m_draft,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(t: i64, component: &str, delta_s: Option<f64>, accepted: bool) -> EditRecord {
        EditRecord {
            t,
            component: Some(component.into()),
            delta_s,
            accepted,
            edit_id: Some("C1".into()),
            ..Default::default()
        }
    }

    #[test]
    fn unmeasured_records_do_not_enter_tried() {
        let mut h = History::new(MemStore::default());
        h.store.append(rec(0, "prompt", None, false)).unwrap();
        h.store.append(rec(0, "memory", Some(0.02), false)).unwrap();
        assert_eq!(h.tried(), BTreeSet::from(["memory".to_string()]));
    }

    #[test]
    fn prune_set_is_the_non_positive_yield() {
        let mut h = History::new(MemStore::default());
        h.store.append(rec(0, "prompt", Some(0.03), true)).unwrap();
        h.store
            .append(rec(1, "memory", Some(-0.01), false))
            .unwrap();
        let b = h.prune_set(1, 4);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].component, "memory");
        assert_eq!(b[0].accepted.len(), 0);
    }

    #[test]
    fn the_attribution_scoreboard_reads_the_jsonl_store() {
        // W08/T2: `predicted_affected` reaches the scoreboard over the real store
        // backend, not over a vector the test built itself.
        let dir = std::env::temp_dir().join(format!("intent-w08t2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.jsonl");
        let _ = std::fs::remove_file(&path);
        let mut history = History::new(JsonlStore::open(&path).unwrap());
        let mut with_hypothesis = rec(0, "prompt", Some(0.040), false);
        with_hypothesis.edit_id = Some("C1".into());
        with_hypothesis.predicted_affected = Some(vec!["prompt".into(), "memory".into()]);
        history.store.append(with_hypothesis).unwrap();
        let mut silent = rec(1, "prompt", Some(0.090), false);
        silent.edit_id = Some("C2".into());
        history.store.append(silent).unwrap();

        let board = history.attribution_board(0.017).unwrap();
        assert_eq!(
            board
                .rank()
                .iter()
                .map(|r| r.candidate.as_str())
                .collect::<Vec<_>>(),
            vec!["C1", "C2"],
            "the candidate that named what moved leads the candidate that stated nothing"
        );
        assert_eq!(
            board.row("C1").unwrap().verdict("memory"),
            Some(crate::attribution::Verdict::Unmeasured),
            "`memory` is named by C1 but carries no measurement of its own"
        );
        assert_eq!(board.row("C2").unwrap().surprises(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stall_uses_the_window() {
        let traj = vec![0.70, 0.705, 0.706, 0.7065];
        assert!(stall_flag(&traj, 3, 3, 0.017));
        assert!(!stall_flag(&traj, 2, 3, 0.017));
    }

    #[test]
    fn quantization_is_monotone_and_round_trips_within_scale() {
        for x in [-1.0, -0.5, 0.0, 0.001, 0.5, 0.999] {
            let back = quantize_nano(x) as f64 / 1e9;
            assert!((back - x).abs() <= 5e-10, "round-trip within scale: {x}");
        }
        assert!(quantize_nano(0.1) < quantize_nano(0.2));
        assert_eq!(quantize_nano(f64::NAN), 0);
        // Difference-safe saturation band (W15 review): the frozen core subtracts
        // two quantized levels, so saturation stops at a quarter of i64 range.
        assert_eq!(quantize_nano(f64::INFINITY), i64::MAX / 4);
        assert_eq!(quantize_nano(f64::NEG_INFINITY), -(i64::MAX / 4));
        assert!(quantize_nano(f64::INFINITY)
            .checked_sub(quantize_nano(f64::NEG_INFINITY))
            .is_some());
    }

    #[test]
    fn stall_matches_the_float_reference_on_the_corpus() {
        let traj = vec![0.70, 0.705, 0.706, 0.7065, 0.5, 0.9];
        for delta in [0.0, 0.017, 0.5] {
            for w in 0..=traj.len() {
                for t in 0..=traj.len() {
                    let want = t >= w
                        && t < traj.len()
                        && t - w < traj.len()
                        && traj[t] - traj[t - w] <= delta;
                    assert_eq!(stall_flag(&traj, t, w, delta), want);
                }
            }
        }
    }

    #[test]
    fn window_inclusion_is_monotone_in_the_window() {
        // T5: a record inside a narrow window is inside every wider window, and
        // the window is closed at its right edge (`age == n_prune` is inside).
        assert!(crate::cores::history::in_window(4, 4));
        assert!(!crate::cores::history::in_window(5, 4));
        for age in -2i64..5 {
            for n in 0i64..4 {
                if crate::cores::history::in_window(age, n) {
                    assert!(crate::cores::history::in_window(age, n + 1));
                }
            }
        }
    }
}

#[cfg(test)]
mod w15_boundary_tests {
    use super::quantize_nano;

    #[test]
    fn quantization_saturates_inside_a_difference_safe_band() {
        let hi = quantize_nano(f64::INFINITY);
        let lo = quantize_nano(f64::NEG_INFINITY);
        assert_eq!(hi, i64::MAX / 4);
        assert_eq!(lo, -(i64::MAX / 4));
        assert!(
            hi.checked_sub(lo).is_some(),
            "quantized extremes MUST not overflow a difference"
        );
    }
}
