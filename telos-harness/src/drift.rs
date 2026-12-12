//! R-O drift and ownership analysis — the pure half of the pre-merge drift check. PROPOSAL STATUS
//! (AUTO-002, TELOS-RD-008): binding only when the owner merges the F7 rules proposal
//! (`docs/proposals/F7-RULES.md`, decision records D-001 to D-006).
//!
//! No I/O here by the floor's own law: the caller (`telos-hook drift-check`, a pre-push git hook
//! or a CI job) reads git and the filesystem, fills [`DriftInput`], and refuses (exit 2) when
//! [`analyse`] returns any finding with `deny = true`. The rule closes F7-17 (a lane 145 commits
//! behind main that re-introduced a purged dependency, duplicated four upstream-owned modules,
//! registered zero claim rows and kept 26 commits of evidence unpushed) and F7-06, M-01, M-25.

/// Everything the check judges, gathered by the caller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriftInput {
    /// Commits the base ref holds that this branch does not (`git rev-list --count HEAD..base`):
    /// how far the lane's basis missed main. A lane PR rebased onto the base counts 0.
    pub behind_main: u32,
    /// Days since the merge base commit (`git show -s --format=%ct $(git merge-base base HEAD)`).
    pub merge_base_age_days: u32,
    /// The staleness bound in commits. The proposal's default is 0: a lane pull request rebases.
    pub max_behind: u32,
    /// Crates the repository has purged and a lane must not re-introduce (apeiron: `iotadb`).
    pub denylist: Vec<String>,
    /// Added lines (`^+`) in Cargo.toml files on the branch, verbatim.
    pub added_dep_lines: Vec<String>,
    /// (added path, base path): files added on the branch whose FILE NAME already exists in base
    /// somewhere else — the duplicate-module heuristic. Semantic duplication is NOT caught; stated.
    pub duplicates: Vec<(String, String)>,
    /// Duplicate findings the branch declares accepted (the base path it superseded).
    pub allow_duplicates: Vec<String>,
    /// Added receipt/evidence paths no claim row references.
    pub unregistered_receipts: Vec<String>,
    /// Receipt/evidence paths mentioned in changed text or the PR body that do not resolve on the
    /// pushed ref.
    pub unpushed_receipts: Vec<String>,
}

/// One drift finding. `deny` findings block; the rest report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriftFinding {
    pub id: &'static str,
    pub deny: bool,
    pub message: String,
}

fn tag(id: &str, message: impl Into<String>) -> DriftFinding {
    DriftFinding { id: "R-O", deny: false, message: format!("[owner-floor R-O {}] {}", id, message.into()) }
}

fn deny(id: &str, message: impl Into<String>) -> DriftFinding {
    DriftFinding { deny: true, ..tag(id, message) }
}

/// The staleness bound and dependency denylist the proposal ships.
pub const DEFAULT_MAX_BEHIND: u32 = 0;

/// Judge one branch. Deterministic; findings come out in a fixed order (staleness, dependencies,
/// duplicates, claim rows, unpushed evidence).
pub fn analyse(i: &DriftInput) -> Vec<DriftFinding> {
    let mut out = Vec::new();
    if i.behind_main > i.max_behind {
        out.push(deny(
            "merge-base",
            format!(
                "the lane's base missed {} commit(s) of the base ref (bound: {}); the merge base is {} days old. rebase onto the base and re-run before the pull request or the done claim. (class: F7-17 - the tier lane sat 145 commits behind main and rebuilt what main already owned.)",
                i.behind_main, i.max_behind, i.merge_base_age_days
            ),
        ));
    } else {
        out.push(tag(
            "merge-base",
            format!(
                "merge base ok: the base is {} commit(s) ahead at most (bound {}), merge base {} days old.",
                i.behind_main, i.max_behind, i.merge_base_age_days
            ),
        ));
    }
    for dep in &i.denylist {
        let hits: Vec<&String> = i.added_dep_lines.iter().filter(|l| l.contains(dep)).collect();
        if !hits.is_empty() {
            out.push(deny(
                "denylist",
                format!(
                    "the branch re-introduces `{dep}`, which the repository purged ({} added line(s) in Cargo.toml). remove the dependency and use the replacement main owns. (class: F7-17 - iotadb came back after apeiron purged it in PR #26.)",
                    hits.len()
                ),
            ));
        }
    }
    for (added, base) in &i.duplicates {
        if i.allow_duplicates.iter().any(|a| a == base || a == added) {
            continue;
        }
        out.push(deny(
            "duplicate",
            format!(
                "the branch adds `{added}` while the base already holds `{base}`: a duplicate of what main owns. extend the base module instead, or record the accepted exception (--allow-duplicate {base}). (class: F7-17 - the lane duplicated the expert cache, the KV tier, the predictor harness and the REAP analysis.)",
            ),
        ));
    }
    if !i.unregistered_receipts.is_empty() {
        out.push(deny(
            "claims",
            format!(
                "{} added evidence path(s) carry no claim row: {}. register each measured number as a claim row that names its artifact before the pull request. (class: F7-17 - the lane's measured results carried zero CLAIMS.yaml rows.)",
                i.unregistered_receipts.len(),
                i.unregistered_receipts.join(", ")
            ),
        ));
    }
    if !i.unpushed_receipts.is_empty() {
        out.push(deny(
            "unpushed",
            format!(
                "{} receipt path(s) do not resolve on the pushed ref: {}. push the evidence commits before the pull request or the done claim. (class: F7-17 - 26 commits of the lane's only evidence existed on no pushed ref.)",
                i.unpushed_receipts.len(),
                i.unpushed_receipts.join(", ")
            ),
        ));
    }
    out
}

/// Whether any finding blocks.
pub fn any_deny(findings: &[DriftFinding]) -> bool {
    findings.iter().any(|f| f.deny)
}

/// A receipt-ish path: evidence the claim-row and pushed-ref clauses watch.
pub fn receipt_ish(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.contains("receipt") || p.contains("/evidence/") || p.starts_with("evidence/") || p.contains("/bench/") || p.starts_with("bench/") || p.ends_with("results.md") || p.ends_with("result.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> DriftInput {
        DriftInput {
            behind_main: 0,
            merge_base_age_days: 0,
            max_behind: DEFAULT_MAX_BEHIND,
            denylist: vec!["iotadb".into()],
            added_dep_lines: vec![],
            duplicates: vec![],
            allow_duplicates: vec![],
            unregistered_receipts: vec![],
            unpushed_receipts: vec![],
        }
    }

    #[test]
    fn clean_branch_passes() {
        let f = analyse(&input());
        assert!(!any_deny(&f), "{f:?}");
    }

    #[test]
    fn stale_base_denies_at_the_bound() {
        let mut i = input();
        i.behind_main = 145;
        i.merge_base_age_days = 34;
        let f = analyse(&i);
        assert!(any_deny(&f));
        assert!(f[0].message.contains("145 commits behind"), "{:?}", f[0]);
        // at the bound it passes
        i.behind_main = 0;
        assert!(!any_deny(&analyse(&i)));
        // a looser bound admits it
        i.behind_main = 145;
        i.max_behind = 150;
        assert!(!any_deny(&analyse(&i)));
    }

    #[test]
    fn purged_dependency_reintroduced_denies() {
        let mut i = input();
        i.added_dep_lines = vec!["+iotadb = { git = \"https://github.com/webfold-ai/iotadb\" }".into()];
        let f = analyse(&i);
        assert!(any_deny(&f));
        assert!(f.iter().any(|x| x.message.contains("iotadb") && x.message.contains("purged")));
    }

    #[test]
    fn duplicate_module_denies_until_allowed() {
        let mut i = input();
        i.duplicates = vec![("lane/src/expert_cache.rs".into(), "apeiron/src/expert_cache.rs".into())];
        assert!(any_deny(&analyse(&i)));
        i.allow_duplicates = vec!["apeiron/src/expert_cache.rs".into()];
        assert!(!any_deny(&analyse(&i)));
    }

    #[test]
    fn unregistered_and_unpushed_evidence_deny() {
        let mut i = input();
        i.unregistered_receipts = vec!["bench/moe-tier/moe_tier_bench.md".into()];
        i.unpushed_receipts = vec!["bench/moe-tier/real-traces/chat.bin".into()];
        let f = analyse(&i);
        assert!(any_deny(&f));
        assert!(f.iter().any(|x| x.message.contains("zero CLAIMS.yaml rows")));
        assert!(f.iter().any(|x| x.message.contains("no pushed ref")));
    }

    #[test]
    fn receipt_ish_paths() {
        assert!(receipt_ish("bench/moe-tier/moe_tier_bench.md"));
        assert!(receipt_ish("evidence/X-1/RESULTS.md"));
        assert!(receipt_ish("docs/receipts/run-3.md"));
        assert!(!receipt_ish("src/main.rs"));
        assert!(!receipt_ish("README.md"));
    }
}
