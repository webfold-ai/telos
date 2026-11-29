#![cfg(feature = "auto-decide")]

//! Actual SearchCompressor consumer, with canonical named AUTO and rule fallback.

use headroom_core::signals::auto_unit_tier::DistillConfig;
use headroom_core::signals::{
    AutoUnitTier, ImportanceCategory, ImportanceClass, KeywordDetector, LineImportanceDetector,
    Tiered,
};
use headroom_core::transforms::{SearchCompressor, SearchCompressorConfig};

fn chain() -> Tiered<dyn LineImportanceDetector> {
    let examples = [
        ("routine", "routine cycle complete"),
        ("critical", "credential exposure detected"),
        ("routine", "routine cycle finished"),
        ("critical", "credential exposure incident"),
    ]
    .map(|(name, text)| (name.to_string(), text.to_string()));
    let policy = vec![
        ImportanceClass::new("critical", ImportanceCategory::Error, 0.95),
        ImportanceClass::new("routine", ImportanceCategory::Importance, 0.1),
    ];
    let auto = AutoUnitTier::from_labelled(
        "constructed-search-importance",
        &examples,
        &DistillConfig::default(),
        policy,
        0.3,
    )
    .unwrap();
    Tiered::<dyn LineImportanceDetector>::new()
        .with_detector(auto)
        .with_detector(KeywordDetector::new())
}

fn compressor() -> SearchCompressor {
    SearchCompressor::with_detector(
        SearchCompressorConfig {
            max_matches_per_file: 1,
            always_keep_first: false,
            always_keep_last: false,
            enable_ccr: false,
            ..SearchCompressorConfig::default()
        },
        chain(),
    )
}

#[test]
fn the_actual_search_consumer_keeps_the_named_model_critical_match() {
    let content = "sample.txt:1:routine cycle complete\nsample.txt:2:credential exposure detected";
    let (result, _) = compressor().compress(content, "", 1.0);
    assert_eq!(result.original_match_count, 2);
    assert_eq!(result.compressed_match_count, 1);
    assert!(result.compressed.contains("credential exposure detected"));
    assert!(!result.compressed.contains("routine cycle complete"));
}

#[test]
fn the_actual_search_consumer_preserves_rule_evidence_on_an_unseen_error() {
    let content = "sample.txt:1:routine cycle complete\nsample.txt:2:ERROR zephyr quartz zircon";
    let (result, _) = compressor().compress(content, "", 1.0);
    assert_eq!(result.compressed_match_count, 1);
    assert!(result.compressed.contains("ERROR zephyr quartz zircon"));
}
