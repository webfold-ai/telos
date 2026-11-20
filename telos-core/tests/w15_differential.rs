//! W15 differential fixture: the refined numeric core against the model-free
//! reference (`~/Workspace/rrsi`, `ROADMAP.md` §5).
//!
//! The reference checkout is not vendored; when it is absent the test SKIPs
//! (prints and returns) rather than asserting a weaker property — a skipped
//! differential is missing evidence, not success. Set `INTENT_RRSI_DIR` to
//! override the location.

use std::path::PathBuf;
use std::process::Command;

fn rrsi_dir() -> Option<PathBuf> {
    let dir = match std::env::var("INTENT_RRSI_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(_) => PathBuf::from(std::env::var("HOME").ok()?).join("Workspace/rrsi"),
    };
    dir.join("rrsi/schedule.py").exists().then_some(dir)
}

#[test]
fn edit_budget_matches_the_rrsi_reference() {
    let Some(dir) = rrsi_dir() else {
        eprintln!("skip: rrsi reference checkout not present");
        return;
    };
    let script = r#"
import sys
sys.path.insert(0, sys.argv[1])
from rrsi.schedule import edit_budget
print(" ".join(str(edit_budget(t, 20, 1, 4)) for t in range(20)))
"#;
    let out = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(&dir)
        .output()
        .expect("run python3");
    assert!(
        out.status.success(),
        "rrsi reference failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).expect("utf8");
    let expected: Vec<usize> = text
        .split_whitespace()
        .map(|s| s.parse().expect("usize"))
        .collect();
    let got = telos_core::schedule::budget_table(20, 1, 4);
    assert_eq!(
        got, expected,
        "the refined core diverges from the rrsi reference"
    );
}
