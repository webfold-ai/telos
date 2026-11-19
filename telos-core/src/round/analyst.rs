//! The analyst — stage 1: where this run has no evidence yet.
//!
//! `docs/ARCHITECTURE.md` §4 puts the analyst first in the round, reading traces
//! and `L_t` before the proposer drafts anything. This stage implements the
//! history-conditioning conjunct of that: [`diagnose`] proposes a component only
//! while `history.tried()` (`T_t`, `docs/EVOLVER.md` §0) does not contain it, so
//! a component that already carries a measured edit is not proposed again for
//! evidence's sake.
//!
//! Owed here, not in this file's owner: D6's `rank(traces, history) -> Vec<TraceId>`
//! over prediction error and momentum. Its prediction-error signal arrives with
//! W08's `predicted_affected` scoreboard (`crate::attribution`, pre-declared and
//! still empty), and no trace type exists in this crate yet; D6's fallback
//! (failure-class rarity × recurrence) is the whole of the corpus until then.
//!
//! The register row this decision function owes `docs/PROOF.md` §2 is owed with it.

use crate::history::{History, HistoryStore};

/// What the analyst concluded for one round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnosis {
    /// `U_t`: the panel components absent from `history.tried()`, in panel
    /// order, each once.
    pub untried: Vec<String>,
}

/// `U_t` — the panel components this run has never exercised.
///
/// The panel is the universe: a component absent from it is never proposed, and a
/// component in it is proposed only while `history.tried()` does not contain it.
/// That conjunct is the round's history conditioning; `docs/ROADMAP.md` §6 W07
/// names its removal as a red control ("disable history conditioning →
/// repeated proposals reappear").
///
/// `T_t` counts measured edits only, so a component whose edits were all
/// unmeasured — a critic reject, a smoke fail — stays proposable: it has no
/// evidence yet, which is what this stage is asked for.
pub fn diagnose<S: HistoryStore>(history: &History<S>, panel: &[String]) -> Diagnosis {
    let tried = history.tried();
    let mut untried: Vec<String> = Vec::new();
    for component in panel {
        if !tried.contains(component) && !untried.contains(component) {
            untried.push(component.clone());
        }
    }
    Diagnosis { untried }
}

#[cfg(test)]
mod w07_analyst {
    use super::*;
    use crate::components::K;
    use crate::history::{EditRecord, MemStore};

    fn record(component: &str, delta_s: Option<f64>) -> EditRecord {
        EditRecord {
            t: 0,
            component: Some(component.to_string()),
            delta_s,
            ..Default::default()
        }
    }

    fn history_with(records: &[EditRecord]) -> History<MemStore> {
        let mut history = History::new(MemStore::default());
        for rec in records {
            history.store.append(rec.clone()).unwrap();
        }
        history
    }

    fn panel(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn an_empty_history_proposes_the_whole_panel() {
        let history = history_with(&[]);
        assert_eq!(
            diagnose(&history, &panel(&["prompt", "memory"])).untried,
            vec!["prompt".to_string(), "memory".to_string()],
            "with no L_t every panel component is untried"
        );
    }

    #[test]
    fn an_already_tried_component_is_not_re_proposed() {
        // The W07 history-conditioning control's named target
        // (`ctrl-w07-c-history-conditioning-off`): dropping
        // `!tried.contains(component)` re-proposes `prompt` and reddens here.
        let history = history_with(&[
            record("prompt", Some(0.02)),
            record("memory", Some(-0.01)),
        ]);
        let got = diagnose(&history, &panel(&["prompt", "memory", "skill"]));
        assert_eq!(
            got.untried,
            vec!["skill".to_string()],
            "a measured component MUST NOT be proposed again"
        );
    }

    #[test]
    fn an_unmeasured_edit_leaves_its_component_proposable() {
        let history = history_with(&[record("prompt", None)]);
        assert_eq!(
            diagnose(&history, &panel(&["prompt"])).untried,
            vec!["prompt".to_string()],
            "T_t is measured-only, so an unmeasured edit is not evidence"
        );
    }

    #[test]
    fn proposals_keep_panel_order_and_name_a_component_once() {
        let history = history_with(&[record("memory", Some(0.01))]);
        let got = diagnose(
            &history,
            &panel(&["skill", "memory", "prompt", "skill", "memory"]),
        );
        assert_eq!(
            got.untried,
            vec!["skill".to_string(), "prompt".to_string()],
            "panel order, first occurrence only"
        );
    }

    #[test]
    fn a_tried_component_outside_the_panel_is_never_proposed() {
        let history = history_with(&[record("not_in_the_panel", Some(0.5))]);
        assert_eq!(
            diagnose(&history, &panel(&["prompt"])).untried,
            vec!["prompt".to_string()],
            "the panel is the universe; the history only subtracts from it"
        );
    }

    #[test]
    fn an_exhausted_panel_yields_no_proposals() {
        let records: Vec<EditRecord> = K.iter().map(|c| record(c, Some(0.01))).collect();
        let history = history_with(&records);
        assert_eq!(history.tried().len(), K.len(), "every panel component measured");
        assert!(
            diagnose(&history, &panel_of_k()).untried.is_empty(),
            "an exhausted panel leaves the round nothing to explore"
        );
    }

    #[test]
    fn the_component_set_k_is_a_usable_panel() {
        let history = history_with(&[record("subagent", Some(0.0))]);
        let got = diagnose(&history, &panel_of_k());
        assert_eq!(got.untried.len(), K.len() - 1);
        assert!(!got.untried.iter().any(|c| c == "subagent"));
        assert_eq!(got.untried[0], "prompt", "K order is preserved");
    }

    fn panel_of_k() -> Vec<String> {
        K.iter().map(|c| (*c).to_string()).collect()
    }
}