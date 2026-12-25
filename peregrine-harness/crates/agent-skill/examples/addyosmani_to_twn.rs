//! Addyosmani-to-TWN example: parse an upstream SKILL.md and emit the
//! TwnSkill record.
//!
//! Run: `cargo run -p agent-skill --example addyosmani_to_twn`

use agent_skill::to_twn_skill;

fn main() {
	let upstream = include_str!("../tests/data/api-design-skill.md");
	match to_twn_skill(upstream) {
		Ok(skill) => {
			println!("name: {}", skill.name);
			println!("description: {}", skill.description);
			println!("steps: {}", skill.steps.len());
			for step in &skill.steps {
				println!("  Step {}: {}", step.index, step.title);
				let preview: String = step.body.chars().take(80).collect();
				println!("    body: {}{}", preview, if step.body.len() > 80 { "..." } else { "" });
			}
			println!("pitfalls: {}", skill.pitfalls.len());
			for p in &skill.pitfalls {
				println!("  - {}", p);
			}
			println!("verification: {:?}", skill.verification);
			let json = serde_json::to_string_pretty(&skill).unwrap();
			println!("\n{}", json);
		},
		Err(e) => {
			eprintln!("adapter error: {}", e);
			std::process::exit(1);
		},
	}
}
