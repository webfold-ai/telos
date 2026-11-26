//! The Cedar policy source in the repo must parse (failing closed otherwise).
//! This pins the git-tracked policy file — any edit that breaks parsing fails
//! the build here, before the planner or supervisor ever load it.
use margin_policy::PolicyEngine;

#[test]
fn repo_cedar_policy_parses() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    match PolicyEngine::from_repo(&root) {
        Ok(_) => {}
        Err(e) => panic!("cedar policy does not parse: {e}"),
    }
}
