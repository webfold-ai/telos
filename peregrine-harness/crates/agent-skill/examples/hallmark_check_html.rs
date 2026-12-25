//! Hallmark-check example: run the 58-gate check against a sample HTML
//! artifact and write the violations to stdout as JSON.
//!
//! Run: `cargo run -p agent-skill --example hallmark_check_html`

use agent_skill::{HallmarkSeverity, check_hallmark};

fn main() {
	let html = include_str!("../tests/data/sample.html");
	let report = check_hallmark(html);
	println!("artifact_kind: {:?}", report.artifact_kind);
	println!("passed: {}", report.passed);
	println!("violations: {}", report.violations.len());
	for v in &report.violations {
		let sev = match v.severity {
			HallmarkSeverity::High => "HIGH",
			HallmarkSeverity::Medium => "MEDIUM",
			HallmarkSeverity::Low => "LOW",
		};
		println!("  [{}] {}: {} — evidence: {}", sev, v.gate, v.description, v.evidence);
	}
	let json = serde_json::to_string_pretty(&report).unwrap();
	println!("\n{}", json);
}
