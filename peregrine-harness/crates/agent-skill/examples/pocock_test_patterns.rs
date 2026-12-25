//! Pocock-test-patterns example: emit the five Rust test patterns
//! adapted from mattpocock/skills.
//!
//! Run: `cargo run -p agent-skill --example pocock_test_patterns`

use agent_skill::{PocockPattern, pocock_to_rust_pattern};

fn main() {
	let patterns = [
		PocockPattern::FailingCases,
		PocockPattern::SnapshotTesting,
		PocockPattern::PropertyTesting,
		PocockPattern::TestPyramid,
		PocockPattern::AvoidMocking,
	];
	for p in patterns.iter() {
		let s = pocock_to_rust_pattern(p.clone());
		println!("{}", s);
		println!("---");
	}
}
