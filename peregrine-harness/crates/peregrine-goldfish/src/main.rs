//! `peregrine-goldfish`: print what a goldfish reviewer would be given.
//!
//! ```text
//! peregrine-goldfish personas
//! peregrine-goldfish context <draft.md> [--root DIR] [--persona NAME] [--standard NAME]...
//! peregrine-goldfish prompt  <draft.md> [--root DIR] [--persona NAME] [--standard NAME]...
//! ```
//!
//! `context` prints one `role<TAB>path<TAB>bytes` line per input, so a harness
//! (or a person) can see that the reviewer gets the draft and the source it
//! references and nothing else. `prompt` prints the assembled prompt to hand to
//! a fresh subagent.

use std::{path::PathBuf, process::ExitCode};

use peregrine_goldfish::{
	context::{ReviewerContext, find_root},
	persona,
};

const USAGE: &str = "usage: peregrine-goldfish personas\n       peregrine-goldfish <context|prompt> \
                     <draft> [--root DIR] [--persona NAME] [--standard NAME]...";

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().skip(1).collect();
	match args.first().map(String::as_str) {
		Some("personas") => {
			for p in persona::PERSONAS {
				println!("{}", p.shortname);
			}
			ExitCode::SUCCESS
		},
		Some(cmd @ ("context" | "prompt")) => {
			let Some(draft) = args.get(1) else {
				eprintln!("{USAGE}");
				return ExitCode::from(2);
			};
			let mut root: Option<PathBuf> = None;
			let mut persona_name = "design_critic".to_owned();
			let mut standards: Vec<String> = Vec::new();
			let mut i = 2;
			while i < args.len() {
				let value = args.get(i + 1).cloned();
				match (args[i].as_str(), value) {
					("--root", Some(v)) => root = Some(PathBuf::from(v)),
					("--persona", Some(v)) => persona_name = v,
					("--standard", Some(v)) => standards.push(v),
					_ => {
						eprintln!("{USAGE}");
						return ExitCode::from(2);
					},
				}
				i += 2;
			}
			let draft_path = PathBuf::from(draft);
			let root = root.unwrap_or_else(|| find_root(&draft_path));
			let rel = match draft_path.canonicalize().ok().and_then(|abs| {
				root
					.canonicalize()
					.ok()
					.and_then(|r| abs.strip_prefix(&r).ok().map(|p| p.to_path_buf()))
			}) {
				Some(p) => p.to_string_lossy().into_owned(),
				None => draft.clone(),
			};
			let Some(persona) = persona::persona(&persona_name) else {
				eprintln!("unknown persona {persona_name:?}; see `peregrine-goldfish personas`");
				return ExitCode::from(2);
			};
			let names: Vec<&str> = standards.iter().map(String::as_str).collect();
			match ReviewerContext::build(&root, &rel, persona, &names) {
				Ok(ctx) => {
					if cmd == "prompt" {
						print!("{}", ctx.prompt());
					} else {
						for input in ctx.inputs() {
							println!("{}\t{}\t{}", input.role.as_str(), input.path, input.text.len());
						}
					}
					ExitCode::SUCCESS
				},
				Err(e) => {
					eprintln!("{e}");
					ExitCode::from(1)
				},
			}
		},
		_ => {
			eprintln!("{USAGE}");
			ExitCode::from(2)
		},
	}
}
