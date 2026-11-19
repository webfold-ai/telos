//! The editable component set K and its structural subset K_str, plus the
//! declaration-vs-diff validation (ported from `rrsi/components.py`).

use regex::Regex;

/// Fixed vocabulary of edit tags.
pub const K: &[&str] = &[
    "prompt",
    "control_flow",
    "config",
    "output_plumbing",
    "context_mgmt",
    "client_tool",
    "skill",
    "memory",
    "subagent",
];

/// Components that add machinery rather than changing text or constants.
pub const K_STR: &[&str] = &["client_tool", "skill", "memory", "subagent"];

/// Signals shared by every domain. A domain supplies its own list first.
pub fn generic_signals() -> Vec<(&'static str, Vec<&'static str>)> {
    vec![
        (
            "memory",
            vec![r"\bMemory\(", r"\.remember\(", r"\.recall\(", r"_STATE_DIR"],
        ),
        (
            "skill",
            vec![r"skills/", r"SkillRegistry", r"skill_use", r"skill_catalog"],
        ),
        (
            "client_tool",
            vec![
                r"ToolRegistry",
                r"register_tool",
                r"tool_spec",
                r"CLIENT_TOOLS",
            ],
        ),
        ("subagent", vec![r"\bsubcall\(", r"sub_agent", r"subagent"]),
    ]
}

/// True when every changed line is a string literal or a comment: a model-facing
/// text edit, i.e. `prompt`, whatever words the prose contains.
pub fn text_only(diff: &str) -> bool {
    let string_line = Regex::new(r#"^[+-]\s*(?:[frb]?["']|""")"#).unwrap();
    let mut any = false;
    for line in diff.lines() {
        if !(line.starts_with('+') || line.starts_with('-'))
            || line.starts_with("+++")
            || line.starts_with("---")
            || line[1..].trim().is_empty()
        {
            continue;
        }
        any = true;
        let trimmed = line[1..].trim_start();
        if !(string_line.is_match(line) || trimmed.starts_with('#')) {
            return false;
        }
    }
    any
}

/// First matching component in (domain signals, then generic); default `prompt`.
pub fn classify_diff(diff: &str, domain_signals: &[(&str, Vec<&str>)]) -> String {
    if text_only(diff) {
        return "prompt".into();
    }
    for (component, pats) in domain_signals.iter().chain(generic_signals().iter()) {
        if pats
            .iter()
            .any(|p| Regex::new(p).map(|r| r.is_match(diff)).unwrap_or(false))
        {
            return (*component).to_string();
        }
    }
    "prompt".into()
}

/// Does the diff contain any signal of `component`?
pub fn has_evidence(component: &str, diff: &str, domain_signals: &[(&str, Vec<&str>)]) -> bool {
    for (comp, pats) in domain_signals.iter().chain(generic_signals().iter()) {
        if *comp == component
            && pats
                .iter()
                .any(|p| Regex::new(p).map(|r| r.is_match(diff)).unwrap_or(false))
        {
            return true;
        }
    }
    false
}

/// Keep a declared tag only when the diff carries evidence for it; otherwise
/// re-tag from the diff.
pub fn normalize(
    declared: Option<&str>,
    diff: &str,
    domain_signals: &[(&str, Vec<&str>)],
) -> String {
    let d = declared.unwrap_or("").trim().to_lowercase();
    if K.contains(&d.as_str()) && has_evidence(&d, diff, domain_signals) {
        return d;
    }
    classify_diff(diff, domain_signals)
}

/// `nu`: number of structural components the candidate touches that the incumbent
/// has never had an accepted edit on.
/// The fragment core is `cores::components::novelty_count`; this function is the
/// encoding boundary that maps component names to their ids in `K` and builds the
/// parallel slices. Behaviour-identical (dedup by name == dedup by id).
pub fn novelty(
    edit_components: &[String],
    incumbent_counts: &std::collections::BTreeMap<String, usize>,
) -> usize {
    let ids: Vec<i64> = edit_components
        .iter()
        .map(|c| match K.iter().position(|k| *k == c.as_str()) {
            Some(i) => i as i64,
            None => -1,
        })
        .collect();
    let structural: Vec<bool> = edit_components
        .iter()
        .map(|c| K_STR.contains(&c.as_str()))
        .collect();
    let counts: Vec<i64> = edit_components
        .iter()
        .map(|c| incumbent_counts.get(c).copied().unwrap_or(0) as i64)
        .collect();
    crate::cores::components::novelty_count(&ids, &counts, &structural) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pure_string_edit_is_a_prompt() {
        let diff = "+    \"be more careful\",\n-    \"be careful\",";
        assert!(text_only(diff));
        assert_eq!(classify_diff(diff, &[]), "prompt");
    }

    #[test]
    fn declared_skill_without_evidence_is_retagged() {
        let diff = "-    let x = 1;\n+    let x = 2;";
        assert_eq!(normalize(Some("skill"), diff, &[]), "prompt");
    }

    #[test]
    fn evidence_keeps_a_structural_tag() {
        let diff = "+    let tool = ToolRegistry::new();";
        assert_eq!(normalize(Some("client_tool"), diff, &[]), "client_tool");
    }

    #[test]
    fn novelty_counts_only_unseen_structural_components() {
        let mut counts = std::collections::BTreeMap::new();
        counts.insert("client_tool".to_string(), 0usize);
        counts.insert("memory".to_string(), 1usize);
        let n = novelty(
            &["client_tool".into(), "memory".into(), "prompt".into()],
            &counts,
        );
        assert_eq!(n, 1);
    }

    #[test]
    fn novelty_dedups_a_repeated_component_and_stays_bounded() {
        // T3: dedup soundness — a component named twice counts once.
        let counts = std::collections::BTreeMap::new();
        let edits = vec![
            "skill".to_string(),
            "skill".to_string(),
            "memory".to_string(),
        ];
        assert_eq!(novelty(&edits, &counts), 2);
        // 0 <= nu <= |components| for every corpus.
        for corpus in [
            vec![],
            vec!["prompt".to_string()],
            vec!["skill".to_string(), "skill".to_string()],
            vec![
                "subagent".to_string(),
                "prompt".to_string(),
                "client_tool".to_string(),
            ],
        ] {
            let n = novelty(&corpus, &counts);
            assert!(n <= corpus.len(), "nu must not exceed the component count");
        }
    }
}
