//! W08 — attribution: the `predicted_affected` scoreboard.
//!
//! [`crate::history::EditRecord::predicted_affected`] is the hypothesis a candidate
//! stated about which components its change reaches. This module is the consumer it
//! had none of: it sets that hypothesis beside the measured per-component deltas of
//! the same candidate and ranks the pair.
//!
//! **Reporting-only in round v0.** Nothing here is on the selection path. The signal
//! this hands to the analyst's trace ranker is D6's prediction error
//! (`docs/EVOLVER.md`); a scoreboard that ever fed selection would be a *new*
//! selection signal and would owe that document a decision of its own.
//!
//! ## Measured against what
//!
//! A bundle carries one measurement on every one of its records (`L_t`,
//! [`crate::history`]), so the measured side is the `delta_s` on each of the
//! candidate's own edit records. The data does not decompose a bundle's movement
//! across its edits and this module does not invent a decomposition. A component is
//! *movement* when `|delta_s| > band`: at the band the component sits inside the noise
//! floor, which confirms nothing and refutes nothing. A record measured only in
//! tokens (`delta_s: None`) is not a movement, so a prediction naming its component
//! is [`Verdict::Unmeasured`] rather than refuted.
//!
//! A prediction naming a component with no record on the candidate is
//! [`Verdict::Unmeasured`], including a name outside `K`: the scoreboard can neither
//! confirm nor refute a claim it has no measurement for, and dropping the claim would
//! lose the evidence. A candidate that stated no hypothesis at all — `None` or empty —
//! has every one of its movements [`Verdict::Surprise`].
//!
//! ## Rank order
//!
//! [`rank_order`]: fewest wrong claims first, then most confirmed, then the larger
//! movement, then candidate and round. The scoreboard's job is to surface hypotheses
//! the measurement accounts for; unexplained movement is flagged
//! ([`AttributionBoard::unexplained`]), not celebrated — ranking surprise *first* is
//! D6's analyst ranker in [`crate::round::analyst`], which is not this task.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::components::K;
use crate::history::EditRecord;

/// The band's refusal: a scoreboard on a nonsensical band is not a scoreboard.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BandError {
    pub band: f64,
}

/// One component's standing against the candidate's own measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Named, and its component moved by more than the band.
    Confirmed,
    /// Named, measured, and did not move: the hypothesis is refuted.
    Refuted,
    /// Named, and never measured on this candidate: no verdict either way.
    Unmeasured,
    /// Moved, and no record of the candidate named it.
    Surprise,
}

/// One candidate's attribution row: the hypothesis, the measurement, the verdicts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AttributionRow {
    /// `L_t`'s `edit_id`: the candidate the records belong to.
    pub candidate: String,
    /// `t`: the round that produced the candidate.
    pub t: i64,
    /// The largest `bundle` over the candidate's records (1 for a single edit).
    pub bundle: usize,
    /// How many records carry this candidate (a bundle of n edits carries n).
    pub records: usize,
    /// Component → verdict, every component the two sides speak about.
    pub verdicts: BTreeMap<String, Verdict>,
    /// The measured side: component → `delta_s` on its own edit record.
    pub measured: BTreeMap<String, f64>,
    /// The largest `|delta_s|` over the candidate's measured records.
    pub movement: f64,
}

impl AttributionRow {
    /// Distinct components the candidate named.
    pub fn named(&self) -> usize {
        self.components(Verdict::Confirmed).len()
            + self.components(Verdict::Refuted).len()
            + self.components(Verdict::Unmeasured).len()
    }

    /// The verdict on one component, `None` when neither side speaks about it.
    pub fn verdict(&self, component: &str) -> Option<Verdict> {
        self.verdicts.get(component).copied()
    }

    /// The components standing at `verdict`, in component order.
    pub fn components(&self, verdict: Verdict) -> Vec<&str> {
        self.verdicts
            .iter()
            .filter(|(_, v)| **v == verdict)
            .map(|(c, _)| c.as_str())
            .collect()
    }

    pub fn confirmed(&self) -> usize {
        self.components(Verdict::Confirmed).len()
    }

    pub fn refuted(&self) -> usize {
        self.components(Verdict::Refuted).len()
    }

    pub fn unmeasured(&self) -> usize {
        self.components(Verdict::Unmeasured).len()
    }

    pub fn surprises(&self) -> usize {
        self.components(Verdict::Surprise).len()
    }

    /// Claims and movement the measurement did not account for: every refuted claim,
    /// every claim with no measurement, and every movement nothing named.
    pub fn error(&self) -> usize {
        self.refuted() + self.unmeasured() + self.surprises()
    }
}

/// The ranked scoreboard over one round's candidates.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AttributionBoard {
    /// The band the verdicts were cut at.
    pub band: f64,
    /// The rows, in [`rank_order`].
    pub rows: Vec<AttributionRow>,
    /// Records skipped for carrying no `edit_id`: their measurement belongs to no
    /// candidate, and a dropped row would hide it.
    pub unattributed: usize,
}

impl AttributionBoard {
    /// The ranking.
    pub fn rank(&self) -> &[AttributionRow] {
        &self.rows
    }

    pub fn row(&self, candidate: &str) -> Option<&AttributionRow> {
        self.rows.iter().find(|r| r.candidate == candidate)
    }

    /// Rows the measurement did not account for, most wrong first: every refuted
    /// claim, every claim with no measurement, every unpredicted movement.
    pub fn unexplained(&self) -> Vec<&AttributionRow> {
        self.rows.iter().filter(|r| r.error() > 0).collect()
    }
}

/// The scoreboard over `records`.
///
/// `band` is the round's noise floor and a declared parameter: a non-finite or
/// negative band is refused rather than defaulted, because every comparison against it
/// would silently answer `false` (`docs/TRUST.md` #15).
pub fn scoreboard(records: &[EditRecord], band: f64) -> Result<AttributionBoard, BandError> {
    if !band.is_finite() || band < 0.0 {
        return Err(BandError { band });
    }
    // `(t, edit_id)` is the identity `HistoryStore::replace_round` drops, so it is the
    // candidate's identity: a candidate re-run in a later round is a separate row.
    let mut groups: BTreeMap<(i64, &str), Vec<&EditRecord>> = BTreeMap::new();
    let mut unattributed = 0usize;
    for record in records {
        match record.edit_id.as_deref() {
            Some(id) => groups.entry((record.t, id)).or_default().push(record),
            None => unattributed += 1,
        }
    }
    let mut rows: Vec<AttributionRow> = groups
        .iter()
        .map(|((t, id), group)| score_candidate(*t, id, group, band))
        .collect();
    rows.sort_by(rank_order);
    Ok(AttributionBoard {
        band,
        rows,
        unattributed,
    })
}

/// `|delta_s| > band`. NaN is not movement: an absent measurement is not a change.
fn movement(delta_s: f64, band: f64) -> bool {
    delta_s.abs() > band
}

fn score_candidate(t: i64, candidate: &str, records: &[&EditRecord], band: f64) -> AttributionRow {
    let mut measured: BTreeMap<String, f64> = BTreeMap::new();
    let mut predicted: BTreeSet<String> = BTreeSet::new();
    let mut bundle = 0usize;
    let mut largest = 0.0f64;
    for record in records {
        bundle = bundle.max(record.bundle);
        if let (Some(component), Some(delta_s)) = (record.component.as_deref(), record.delta_s) {
            if K.contains(&component) {
                measured
                    .entry(component.to_string())
                    .and_modify(|seen| {
                        if delta_s.abs() > seen.abs() {
                            *seen = delta_s;
                        }
                    })
                    .or_insert(delta_s);
                largest = largest.max(delta_s.abs());
            }
        }
        if let Some(names) = record.predicted_affected.as_deref() {
            predicted.extend(
                names
                    .iter()
                    .map(|name| name.trim())
                    .filter(|name| !name.is_empty())
                    .map(str::to_string),
            );
        }
    }

    let mut verdicts: BTreeMap<String, Verdict> = BTreeMap::new();
    for component in &predicted {
        verdicts.insert(
            component.clone(),
            match measured.get(component) {
                Some(delta_s) if movement(*delta_s, band) => Verdict::Confirmed,
                Some(_) => Verdict::Refuted,
                None => Verdict::Unmeasured,
            },
        );
    }
    for (component, delta_s) in &measured {
        if movement(*delta_s, band) && !predicted.contains(component) {
            verdicts.insert(component.clone(), Verdict::Surprise);
        }
    }

    AttributionRow {
        candidate: candidate.to_string(),
        t,
        bundle,
        records: records.len(),
        verdicts,
        measured,
        movement: largest,
    }
}

/// Fewest wrong claims first, then most confirmed, then the larger movement, then
/// candidate and round so two runs over the same records read the same.
///
/// The first two clauses are the `predicted_affected` term: dropping them ranks by
/// movement alone, which is the control `rank_puts_the_explained_hypothesis_first`
/// exists to redden.
fn rank_order(a: &AttributionRow, b: &AttributionRow) -> Ordering {
    a.error()
        .cmp(&b.error())
        .then_with(|| b.confirmed().cmp(&a.confirmed()))
        .then_with(|| {
            b.movement
                .partial_cmp(&a.movement)
                .unwrap_or(Ordering::Equal)
        })
        .then_with(|| a.candidate.cmp(&b.candidate))
        .then_with(|| a.t.cmp(&b.t))
}

#[cfg(test)]
mod w08_t2_attribution {
    use super::*;
    use crate::history::{History, HistoryStore, MemStore};

    /// The round's noise floor in every fixture here.
    const BAND: f64 = 0.017;

    fn rec(
        t: i64,
        candidate: &str,
        component: &str,
        delta_s: Option<f64>,
        predicted: Option<&[&str]>,
    ) -> EditRecord {
        EditRecord {
            t,
            edit_id: Some(candidate.to_string()),
            component: Some(component.to_string()),
            delta_s,
            predicted_affected: predicted
                .map(|names| names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>()),
            ..Default::default()
        }
    }

    /// Three candidates, one rank each:
    ///
    /// - `C1` states `prompt`+`memory` and both move (error 0, movement 0.040);
    /// - `C2` states nothing and moves `prompt` by 0.090 (one surprise, movement 0.090);
    /// - `C3` states `skill`, is measured on a quiet `control_flow` (error 1, movement 0.010).
    fn board() -> AttributionBoard {
        scoreboard(
            &[
                rec(0, "C1", "prompt", Some(0.040), Some(&["prompt", "memory"])),
                rec(0, "C1", "memory", Some(0.030), Some(&["prompt", "memory"])),
                rec(1, "C2", "prompt", Some(0.090), None),
                rec(2, "C3", "control_flow", Some(0.010), Some(&["skill"])),
            ],
            BAND,
        )
        .unwrap()
    }

    #[test]
    fn rank_puts_the_explained_hypothesis_first() {
        let board = board();
        let names: Vec<&str> = board.rank().iter().map(|r| r.candidate.as_str()).collect();
        assert_eq!(
            names,
            vec!["C1", "C2", "C3"],
            "rank_puts_the_explained_hypothesis_first: C1 states what moved and is confirmed, \
             so it leads; C2 moved S by 0.090 having stated nothing — one surprise, second; \
             C3's `skill` was never measured and its own edit did not move, third"
        );
        assert_eq!(board.row("C1").unwrap().error(), 0);
        assert_eq!(board.row("C2").unwrap().error(), 1);
    }

    #[test]
    fn a_named_component_that_moved_is_confirmed() {
        let board = board();
        let c1 = board.row("C1").unwrap();
        assert_eq!(c1.verdict("prompt"), Some(Verdict::Confirmed));
        assert_eq!(c1.verdict("memory"), Some(Verdict::Confirmed));
        assert_eq!(c1.named(), 2);
        assert_eq!(c1.records, 2, "a bundle carries one record per edit");
        assert_eq!(c1.movement, 0.040);
    }

    #[test]
    fn a_named_component_that_did_not_move_is_refuted() {
        let records = [rec(0, "C1", "prompt", Some(0.005), Some(&["prompt"]))];
        let board = scoreboard(&records, BAND).unwrap();
        let row = board.row("C1").unwrap();
        assert_eq!(row.verdict("prompt"), Some(Verdict::Refuted));
        assert_eq!(row.error(), 1);
    }

    #[test]
    fn a_named_component_with_no_measurement_is_unmeasured_not_refuted() {
        let records = [rec(0, "C1", "prompt", Some(0.090), Some(&["skill"]))];
        let board = scoreboard(&records, BAND).unwrap();
        let row = board.row("C1").unwrap();
        assert_eq!(
            row.verdict("skill"),
            Some(Verdict::Unmeasured),
            "a name outside the candidate's own records has no measurement either way"
        );
        assert_eq!(row.verdict("prompt"), Some(Verdict::Surprise));
        assert_eq!(row.error(), 2);
    }

    #[test]
    fn movement_inside_the_band_is_neither_confirmed_nor_a_surprise() {
        let records = [rec(0, "C1", "prompt", Some(BAND), None)];
        let board = scoreboard(&records, BAND).unwrap();
        let row = board.row("C1").unwrap();
        assert!(
            row.verdicts.is_empty(),
            "at the band the component is inside the noise floor: it neither moves nor refutes"
        );
        assert_eq!(row.error(), 0);
        assert_eq!(row.movement, BAND);
    }

    #[test]
    fn a_candidate_with_no_hypothesis_has_every_movement_unexplained() {
        let records = [
            rec(0, "C1", "prompt", Some(0.050), Some(&[])),
            rec(0, "C1", "memory", Some(0.040), None),
        ];
        let board = scoreboard(&records, BAND).unwrap();
        let row = board.row("C1").unwrap();
        assert_eq!(row.named(), 0);
        assert_eq!(row.surprises(), 2);
        assert_eq!(row.error(), 2);
        assert_eq!(board.unexplained()[0].candidate, "C1");
    }

    #[test]
    fn a_record_with_no_delta_s_is_not_a_movement() {
        let records = [rec(0, "C1", "prompt", None, Some(&["prompt"]))];
        let board = scoreboard(&records, BAND).unwrap();
        let row = board.row("C1").unwrap();
        assert!(row.measured.is_empty());
        assert_eq!(
            row.verdict("prompt"),
            Some(Verdict::Unmeasured),
            "a record measured only in tokens cannot refute a claim about S"
        );
        assert_eq!(row.error(), 1);
    }

    #[test]
    fn a_record_without_an_edit_id_is_counted_not_scored() {
        let mut orphan = rec(0, "C1", "prompt", Some(0.090), None);
        orphan.edit_id = None;
        let board = scoreboard(&[orphan], BAND).unwrap();
        assert!(board.rank().is_empty(), "no candidate, so no row");
        assert_eq!(
            board.unattributed, 1,
            "the skipped measurement is reported rather than dropped"
        );
    }

    #[test]
    fn the_same_candidate_in_two_rounds_is_two_rows() {
        let records = [
            rec(0, "C1", "prompt", Some(0.040), Some(&["prompt"])),
            rec(1, "C1", "prompt", Some(0.050), Some(&["prompt"])),
        ];
        let board = scoreboard(&records, BAND).unwrap();
        assert_eq!(board.rank().len(), 2, "(t, edit_id) is the identity");
        assert_eq!(board.rank()[0].t, 1);
    }

    #[test]
    fn the_band_is_declared_and_a_nonsense_band_refuses() {
        let records = [rec(0, "C1", "prompt", Some(0.040), Some(&["prompt"]))];
        assert_eq!(scoreboard(&records, BAND).unwrap().band, BAND);
        for band in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.001] {
            let refused = scoreboard(&records, band).expect_err("band MUST refuse");
            assert!(
                refused.band.is_nan() && band.is_nan() || refused.band == band,
                "the refusal carries the band it refused: {refused:?}"
            );
            assert!(
                scoreboard(&records, band).is_err(),
                "band {band} MUST refuse rather than answer every comparison false"
            );
        }
    }

    #[test]
    fn ranking_is_deterministic_under_ties() {
        let records = [
            rec(0, "C3", "prompt", Some(0.040), Some(&["prompt"])),
            rec(0, "C1", "prompt", Some(0.040), Some(&["prompt"])),
            rec(0, "C2", "prompt", Some(0.040), Some(&["prompt"])),
        ];
        let rank: Vec<String> = scoreboard(&records, BAND)
            .unwrap()
            .rank()
            .iter()
            .map(|r| r.candidate.clone())
            .collect();
        assert_eq!(rank, vec!["C1", "C2", "C3"], "ties break on candidate id");
        let mut reversed = records.to_vec();
        reversed.reverse();
        let flipped: Vec<String> = scoreboard(&reversed, BAND)
            .unwrap()
            .rank()
            .iter()
            .map(|r| r.candidate.clone())
            .collect();
        assert_eq!(rank, flipped, "record order MUST NOT reach the rank");
    }

    #[test]
    fn the_board_reads_through_the_history_store() {
        let mut history = History::new(MemStore::default());
        for record in [
            rec(0, "C1", "prompt", Some(0.040), Some(&["prompt"])),
            rec(1, "C2", "prompt", Some(0.090), None),
        ] {
            history.store.append(record).unwrap();
        }
        let board = history.attribution_board(BAND).unwrap();
        assert_eq!(
            board
                .rank()
                .iter()
                .map(|r| r.candidate.as_str())
                .collect::<Vec<_>>(),
            vec!["C1", "C2"]
        );
        assert_eq!(board.row("C2").unwrap().surprises(), 1);
    }
}
