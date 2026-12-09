//! The stage prompts as data.
//!
//! A prompt is data, not a literal at a call site: the host renders
//! `StagePrompt::text`, substitutes the named `placeholders`, and sends it under the
//! role `StagePrompt::role` (`docs/ARCHITECTURE.md` §5). D1 freezes the policy model
//! during eval, so the evaluate wrapper here is a constant of the constitution rather
//! than a per-run string.
//!
//! Nothing in this module is formatted at the call site and nothing is read from the
//! environment: `Stage::ORDER` decides which stage a prompt serves, so a stage cannot
//! borrow another stage's prompt by accident.
//!
//! Grade: `tested` (`w07_prompts`). The obligation owed with it is the host-side render
//! and the D1 fence that refuses a policy prompt differing from this constant, which
//! lands with W07-T4's executable round; nothing here proves the frozen policy.

use super::Stage;

/// A model-calling stage's prompt: its stage, the role that renders it, the frozen
/// text, and the tokens the render substitutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StagePrompt {
    /// The stage whose model call carries this prompt.
    pub stage: Stage,
    /// The model role (`docs/ARCHITECTURE.md` §5): `analyst`, `proposer`, `critic`,
    /// `policy`.
    pub role: &'static str,
    /// The prompt text. Frozen at eval time under D1.
    pub text: &'static str,
    /// The substitution tokens `text` carries. Every entry MUST occur in `text`, so a
    /// renamed placeholder is a red test rather than a silently unsubstituted `{{…}}`.
    pub placeholders: &'static [&'static str],
}

impl StagePrompt {
    /// `true` when `text` carries every declared placeholder.
    pub fn placeholders_resolve(&self) -> bool {
        self.placeholders.iter().all(|ph| self.text.contains(ph))
    }
}

/// Stage 1. The analyst reads traces and `L_t` and says where the run has no evidence.
pub const ANALYST: StagePrompt = StagePrompt {
    stage: Stage::Analyst,
    role: "analyst",
    text: "You are the analyst of round {{round}} of the RRSI loop.\n\
         The components with a measured edit in the history are: {{tried}}.\n\
         The components with no measured edit are: {{seeds}}.\n\
         For each untried component, name the failure class it is untried in and the \
         trace ids where that class appears. Report; do not propose an edit.",
    placeholders: &["{{round}}", "{{tried}}", "{{seeds}}"],
};

/// Stage 2. The proposer drafts one bounded edit per slot under `b_t`.
pub const PROPOSER: StagePrompt = StagePrompt {
    stage: Stage::Proposer,
    role: "proposer",
    text: "Draft one edit to the component {{seed}} for round {{round}} of {{mode}} \
         at ring {{ring}}.\n\
         The edit MUST change at most {{budget}} lines. It MUST NOT touch the \
         constitution, a protected acceptability surface, the held-out split or the \
         evaluation oracle.\n\
         Answer with the hypothesis in one sentence, then the diff, then nothing else.",
    placeholders: &[
        "{{seed}}",
        "{{round}}",
        "{{mode}}",
        "{{ring}}",
        "{{budget}}",
    ],
};

/// Stage 3. The critic screens one filled diff. The model's objection is an input to
/// the review; [`super::critic::review`] holds the veto.
pub const CRITIC: StagePrompt = StagePrompt {
    stage: Stage::Critic,
    role: "critic",
    text: "You are the critic. Screen this diff to {{seed}}, bounded at {{budget}} \
         lines.\n\
         Refuse material copied from the evaluation oracle, from the held-out split \
         or from a per-task expected output; refuse an edit to the constitution or to a \
         protected acceptability surface; refuse a diff that changes nothing.\n\
         Answer with the single strongest objection, or the word pass.",
    placeholders: &["{{seed}}", "{{budget}}"],
};

/// Stage 4, under the `policy` role. The frozen policy model answers the evaluation
/// wrapper; the harness itself is part of `Φ` and is not this prompt's business.
pub const EVALUATE: StagePrompt = StagePrompt {
    stage: Stage::Evaluate,
    role: "policy",
    text: "Solve the task below. The harness is frozen for the duration of this \
         evaluation and must not be modified.\n\
         Task: {{task}}",
    placeholders: &["{{task}}"],
};

/// Every prompt, in round order.
pub const ALL: [StagePrompt; 4] = [ANALYST, PROPOSER, CRITIC, EVALUATE];

/// The prompt a stage's model call renders, or `None` for a stage that makes no model
/// call.
///
/// [`Stage::Selection`] has none on purpose: the acceptance fold is pure, so a prompt
/// there would put a model on the path that decides acceptance.
pub fn prompt(stage: Stage) -> Option<&'static StagePrompt> {
    ALL.iter().find(|p| p.stage == stage)
}

#[cfg(test)]
mod w07_prompts {
    use super::*;

    #[test]
    fn every_model_calling_stage_carries_exactly_one_prompt() {
        for stage in Stage::ORDER {
            let found: Vec<&StagePrompt> = ALL.iter().filter(|p| p.stage == stage).collect();
            assert!(
                found.len() <= 1,
                "{stage:?} carries {} prompts, one at most",
                found.len()
            );
        }
        for stage in [Stage::Analyst, Stage::Proposer, Stage::Critic, Stage::Evaluate] {
            assert!(
                prompt(stage).is_some(),
                "{stage:?} is a model-calling stage and carries a prompt"
            );
        }
    }

    #[test]
    fn the_selection_fold_carries_no_prompt() {
        assert_eq!(
            prompt(Stage::Selection),
            None,
            "the acceptance fold is pure; a model on that path edits the acceptance \
             predicate (EVOLVER I5)"
        );
    }

    #[test]
    fn every_declared_placeholder_occurs_in_its_prompt() {
        for p in ALL {
            assert!(
                p.placeholders_resolve(),
                "{} declares a placeholder its text does not carry",
                p.stage.as_str()
            );
            assert!(
                !p.placeholders.is_empty(),
                "{} declares no placeholder, so its text cannot be a template",
                p.stage.as_str()
            );
        }
    }

    #[test]
    fn each_prompt_carries_one_of_the_four_roles() {
        for p in ALL {
            assert!(
                ["analyst", "proposer", "critic", "policy"].contains(&p.role),
                "{} names role {:?}, which is not a model role",
                p.stage.as_str(),
                p.role
            );
            assert!(
                !p.text.trim().is_empty(),
                "{} carries an empty prompt",
                p.stage.as_str()
            );
        }
    }

    #[test]
    fn the_prompts_are_distinct_and_prompts_become_selection() {
        for (i, a) in ALL.iter().enumerate() {
            for b in ALL.iter().skip(i + 1) {
                assert_ne!(
                    a.text, b.text,
                    "{} and {} share a prompt",
                    a.stage.as_str(),
                    b.stage.as_str()
                );
            }
        }
        let roles: Vec<&str> = ALL.iter().map(|p| p.role).collect();
        assert_eq!(
            roles,
            ["analyst", "proposer", "critic", "policy"],
            "ALL is in round order and each stage has its own role"
        );
    }

    #[test]
    fn the_proposer_prompt_names_the_bound_the_proposer_stamps() {
        let p = prompt(Stage::Proposer).unwrap();
        assert!(
            p.placeholders.contains(&"{{budget}}"),
            "the proposer prompt MUST carry the annealed bound b_t it was given"
        );
        assert!(
            prompt(Stage::Critic).unwrap().placeholders.contains(&"{{budget}}"),
            "the critic prompt MUST carry the same bound, so it reviews against b_t"
        );
        for banned in ["constitution", "held-out", "oracle"] {
            assert!(
                p.text.contains(banned),
                "the proposer prompt MUST state the refusal it is asked to honour: {banned}"
            );
        }
    }
}