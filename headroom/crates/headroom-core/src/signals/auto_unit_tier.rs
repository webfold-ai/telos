//! Named line-importance adapter for canonical Autofold.
//!
//! A bare AutoUnit artifact carries numeric classes, not their importance
//! meaning. This adapter accepts the Labeller produced from a named Rubric:
//! the training taxonomy, class index and predicted name must agree. Every
//! trained class needs an explicit category/priority policy. No class ordinal
//! is interpreted as admit/reject, and no model or guard is reimplemented.
//!
//! Deopt, unknown output, invalid probability and below-floor predictions carry
//! no opinion, allowing the existing Tiered rule detector to answer instead.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use autofold::label::Labelled;
pub use autofold::label::{Labeller, Rubric};
pub use autofold::{DistillConfig, DistillError};

use super::line_importance::{
    ImportanceCategory, ImportanceContext, ImportanceSignal, LineImportanceDetector,
};

/// Caller policy for one actual training label. Priority is not confidence.
#[derive(Debug, Clone)]
pub struct ImportanceClass {
    pub name: String,
    pub category: ImportanceCategory,
    pub priority: f32,
}

impl ImportanceClass {
    pub fn new(name: impl Into<String>, category: ImportanceCategory, priority: f32) -> Self {
        Self {
            name: name.into(),
            category,
            priority,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum AutoImportanceError {
    InvalidConfidenceFloor,
    EmptyClassName,
    DuplicateClassName(String),
    DuplicateMapping(String),
    MissingClass(String),
    UnknownClass(String),
    InvalidPriority(String),
    Compile(DistillError),
}

impl fmt::Display for AutoImportanceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfidenceFloor => {
                f.write_str("confidence floor must be finite and in [0, 1]")
            }
            Self::EmptyClassName => f.write_str("training class names must not be empty"),
            Self::DuplicateClassName(name) => write!(f, "duplicate training class {name:?}"),
            Self::DuplicateMapping(name) => write!(f, "duplicate importance mapping {name:?}"),
            Self::MissingClass(name) => write!(f, "missing importance mapping for {name:?}"),
            Self::UnknownClass(name) => {
                write!(f, "importance mapping names an untrained class {name:?}")
            }
            Self::InvalidPriority(name) => {
                write!(f, "priority for {name:?} must be finite and in [0, 1]")
            }
            Self::Compile(error) => write!(f, "canonical Autofold training refused: {error:?}"),
        }
    }
}

impl std::error::Error for AutoImportanceError {}

pub struct AutoUnitTier {
    labeller: Labeller,
    classes: BTreeMap<String, ImportanceClass>,
    min_confidence: f64,
}

impl AutoUnitTier {
    /// Bind a complete named policy to the taxonomy retained by actual training.
    /// Raw AutoUnit bytes cannot establish this contract and are not accepted.
    pub fn new(
        labeller: Labeller,
        classes: Vec<ImportanceClass>,
        min_confidence: f64,
    ) -> Result<Self, AutoImportanceError> {
        if !min_confidence.is_finite() || !(0.0..=1.0).contains(&min_confidence) {
            return Err(AutoImportanceError::InvalidConfidenceFloor);
        }
        let mut names = BTreeSet::new();
        for name in labeller.class_names() {
            if name.trim().is_empty() {
                return Err(AutoImportanceError::EmptyClassName);
            }
            if !names.insert(name.clone()) {
                return Err(AutoImportanceError::DuplicateClassName(name.clone()));
            }
        }
        let mut policy = BTreeMap::new();
        for class in classes {
            if !class.priority.is_finite() || !(0.0..=1.0).contains(&class.priority) {
                return Err(AutoImportanceError::InvalidPriority(class.name));
            }
            if !names.contains(&class.name) {
                return Err(AutoImportanceError::UnknownClass(class.name));
            }
            let name = class.name.clone();
            if policy.insert(name.clone(), class).is_some() {
                return Err(AutoImportanceError::DuplicateMapping(name));
            }
        }
        for name in names {
            if !policy.contains_key(&name) {
                return Err(AutoImportanceError::MissingClass(name));
            }
        }
        Ok(Self {
            labeller,
            classes: policy,
            min_confidence,
        })
    }

    /// Compile already-labelled examples with Autofold's named, interleaved
    /// Rubric. The caller's training/holdout configuration is passed unchanged.
    pub fn from_labelled(
        rubric_name: impl Into<String>,
        examples: &[(String, String)],
        config: &DistillConfig,
        classes: Vec<ImportanceClass>,
        min_confidence: f64,
    ) -> Result<Self, AutoImportanceError> {
        let labeller = Rubric::from_labelled(rubric_name, examples)
            .compile(config)
            .map_err(AutoImportanceError::Compile)?;
        Self::new(labeller, classes, min_confidence)
    }

    pub fn class_names(&self) -> &[String] {
        self.labeller.class_names()
    }

    fn signal_for(&self, result: Labelled) -> ImportanceSignal {
        let Labelled::Class { index, name, proba } = result else {
            return ImportanceSignal::neutral();
        };
        if self.labeller.class_names().get(index) != Some(&name)
            || !proba.is_finite()
            || !(0.0..=1.0).contains(&proba)
            || proba < self.min_confidence
        {
            return ImportanceSignal::neutral();
        }
        let Some(class) = self.classes.get(&name) else {
            return ImportanceSignal::neutral();
        };
        // The consumer trait uses f32; only its representation is rounded.
        // No clamping, placeholder confidence or class-dependent multiplier.
        ImportanceSignal::matched(class.category, class.priority, proba as f32)
    }
}

impl LineImportanceDetector for AutoUnitTier {
    fn score(&self, line: &str, context: ImportanceContext) -> ImportanceSignal {
        let signal = self.signal_for(self.labeller.label(line));
        // Markdown is a text-only category in the existing consumer contract.
        if signal.category == Some(ImportanceCategory::Markdown)
            && context != ImportanceContext::Text
        {
            ImportanceSignal::neutral()
        } else {
            signal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{KeywordDetector, Tiered};

    fn rubric() -> Rubric {
        Rubric::new("constructed-importance")
            // Deliberately declare routine first: ordinal zero is not "keep".
            .class(
                "routine",
                &["routine routine cycle complete", "routine cycle finished"],
            )
            .class(
                "security",
                &[
                    "credential exposure detected",
                    "credential exposure incident",
                ],
            )
    }

    fn policy() -> Vec<ImportanceClass> {
        // Policy order is deliberately different from training order.
        vec![
            ImportanceClass::new("security", ImportanceCategory::Security, 0.95),
            ImportanceClass::new("routine", ImportanceCategory::Importance, 0.1),
        ]
    }

    fn tier() -> AutoUnitTier {
        AutoUnitTier::new(
            rubric().compile(&DistillConfig::default()).unwrap(),
            policy(),
            0.3,
        )
        .unwrap()
    }

    #[test]
    fn named_training_class_and_actual_probability_reach_the_consumer() {
        let labeller = rubric().compile(&DistillConfig::default()).unwrap();
        let Labelled::Class { name, proba, .. } = labeller.label("credential exposure detected")
        else {
            panic!("a witnessed security example must be admitted");
        };
        assert_eq!(name, "security");
        assert!(proba.is_finite() && (0.0..=1.0).contains(&proba));
        let tier = AutoUnitTier::new(labeller, policy(), 0.0).unwrap();
        let signal = tier.score("credential exposure detected", ImportanceContext::Search);
        assert_eq!(signal.category, Some(ImportanceCategory::Security));
        assert_eq!(signal.priority, 0.95);
        assert_eq!(signal.confidence, proba as f32);
        let routine = tier.score("routine routine cycle complete", ImportanceContext::Text);
        assert_eq!(
            routine.priority, 0.1,
            "training class zero follows its name, not an ordinal rule"
        );
    }

    #[test]
    fn missing_unknown_and_duplicate_mappings_are_configuration_errors() {
        let missing = vec![policy().remove(0)];
        assert!(matches!(
            AutoUnitTier::new(
                rubric().compile(&DistillConfig::default()).unwrap(),
                missing,
                0.3
            ),
            Err(AutoImportanceError::MissingClass(_))
        ));
        let mut unknown = policy();
        unknown.push(ImportanceClass::new(
            "untrained",
            ImportanceCategory::Error,
            0.9,
        ));
        assert!(matches!(
            AutoUnitTier::new(
                rubric().compile(&DistillConfig::default()).unwrap(),
                unknown,
                0.3
            ),
            Err(AutoImportanceError::UnknownClass(_))
        ));
        let mut duplicate = policy();
        duplicate.push(policy().remove(0));
        assert!(matches!(
            AutoUnitTier::new(
                rubric().compile(&DistillConfig::default()).unwrap(),
                duplicate,
                0.3
            ),
            Err(AutoImportanceError::DuplicateMapping(_))
        ));
    }

    #[test]
    fn invalid_policy_numbers_are_rejected_instead_of_clamped() {
        for invalid in [f64::NAN, f64::INFINITY, -0.01, 1.01] {
            assert!(matches!(
                AutoUnitTier::new(
                    rubric().compile(&DistillConfig::default()).unwrap(),
                    policy(),
                    invalid
                ),
                Err(AutoImportanceError::InvalidConfidenceFloor)
            ));
        }
        for invalid in [f32::NAN, f32::NEG_INFINITY, -0.01, 1.01] {
            let mut classes = policy();
            classes[0].priority = invalid;
            assert!(matches!(
                AutoUnitTier::new(
                    rubric().compile(&DistillConfig::default()).unwrap(),
                    classes,
                    0.3
                ),
                Err(AutoImportanceError::InvalidPriority(_))
            ));
        }
    }

    #[test]
    fn invalid_or_below_floor_model_confidence_has_no_opinion() {
        let tier = tier();
        for proba in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.01,
            1.01,
            0.29,
        ] {
            assert_eq!(
                tier.signal_for(Labelled::Class {
                    index: 1,
                    name: "security".into(),
                    proba
                }),
                ImportanceSignal::neutral()
            );
        }
        assert_eq!(
            tier.signal_for(Labelled::Class {
                index: 0,
                name: "security".into(),
                proba: 0.99
            }),
            ImportanceSignal::neutral(),
            "a mismatched index/name is not a trained label"
        );
        assert_eq!(
            tier.signal_for(Labelled::Class {
                index: 99,
                name: "security".into(),
                proba: 0.99
            }),
            ImportanceSignal::neutral()
        );
    }

    #[test]
    fn the_confidence_floor_compares_against_the_actual_model_probability() {
        let config = DistillConfig {
            n_rounds: 1,
            learning_rate: 0.01,
            ..DistillConfig::default()
        };
        let labeller = rubric().compile(&config).unwrap();
        let line = "credential exposure detected";
        let Labelled::Class { proba, .. } = labeller.label(line) else {
            panic!("a witnessed example must be admitted");
        };
        assert!(proba.is_finite() && (0.0..1.0).contains(&proba));
        let above_actual = (proba + 1.0) / 2.0;
        let tier = AutoUnitTier::new(labeller, policy(), above_actual).unwrap();
        assert_eq!(
            tier.score(line, ImportanceContext::Text),
            ImportanceSignal::neutral()
        );
    }

    #[test]
    fn trained_markdown_keeps_the_existing_text_only_context_boundary() {
        let labeller = Rubric::new("constructed-markdown-context")
            .class(
                "routine",
                &["routine cycle complete", "routine cycle finished"],
            )
            .class(
                "heading",
                &["summary section heading", "detailed section heading"],
            )
            .compile(&DistillConfig::default())
            .unwrap();
        let classes = vec![
            ImportanceClass::new("heading", ImportanceCategory::Markdown, 0.45),
            ImportanceClass::new("routine", ImportanceCategory::Importance, 0.1),
        ];
        let tier = AutoUnitTier::new(labeller, classes, 0.0).unwrap();
        let line = "summary section heading";
        assert_eq!(
            tier.score(line, ImportanceContext::Text).category,
            Some(ImportanceCategory::Markdown)
        );
        for context in [
            ImportanceContext::Search,
            ImportanceContext::Log,
            ImportanceContext::Diff,
        ] {
            assert_eq!(tier.score(line, context), ImportanceSignal::neutral());
        }
    }

    #[test]
    fn empty_or_duplicate_training_names_do_not_create_an_ambiguous_mapping() {
        let empty = Rubric::new("constructed-empty-label")
            .class("", &["routine cycle complete"])
            .class("security", &["credential exposure detected"])
            .compile(&DistillConfig::default())
            .unwrap();
        assert!(matches!(
            AutoUnitTier::new(empty, policy(), 0.3),
            Err(AutoImportanceError::EmptyClassName)
        ));
        let duplicate = Rubric::new("constructed-duplicate-label")
            .class("security", &["credential exposure detected"])
            .class("security", &["routine cycle complete"])
            .compile(&DistillConfig::default())
            .unwrap();
        assert!(matches!(
            AutoUnitTier::new(duplicate, policy(), 0.3),
            Err(AutoImportanceError::DuplicateClassName(_))
        ));
    }

    #[test]
    fn deopt_preserves_the_actual_keyword_rule_fallback() {
        let tier = tier();
        let line = "ERROR zephyr quartz zircon";
        assert!(
            matches!(tier.labeller.label(line), Labelled::Deopt),
            "this constructed out-of-distribution probe must exercise Deopt"
        );
        assert_eq!(
            tier.score(line, ImportanceContext::Log),
            ImportanceSignal::neutral()
        );
        let expected = KeywordDetector::new().score(line, ImportanceContext::Log);
        assert_eq!(expected.category, Some(ImportanceCategory::Error));
        let chain = Tiered::<dyn LineImportanceDetector>::new()
            .with_detector(tier)
            .with_detector(KeywordDetector::new());
        assert_eq!(chain.score(line, ImportanceContext::Log), expected);
    }
}
