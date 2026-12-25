//! `syndesi harness` CLI — thin wrapper over the `peregrine_agent_harness` library
//! (`src/lib.rs`). All real logic lives in the lib now; this file is only
//! argv parsing and exit-code plumbing, unchanged in behavior from before
//! the split. See `lib.rs`'s module doc for why this split exists.

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use peregrine_agent_harness::{cmd_generate, cmd_phase, cmd_state, cmd_verify, usage};

fn main() -> ExitCode {
    let argv: Vec<String> = env::args().skip(1).collect();

    // --repo, extracted first so it can appear anywhere.
    let mut repo: Option<PathBuf> = None;
    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        if argv[i] == "--repo" {
            if i + 1 >= argv.len() {
                eprintln!("--repo needs a path");
                return ExitCode::from(2);
            }
            repo = Some(PathBuf::from(&argv[i + 1]));
            i += 2;
        } else {
            rest.push(argv[i].clone());
            i += 1;
        }
    }
    let repo = repo.unwrap_or_else(|| env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if rest.first().map(|s| s.as_str()) != Some("harness") {
        eprintln!("{}", usage());
        return ExitCode::from(2);
    }

    let result: Result<i32, String> = match rest.get(1).map(|s| s.as_str()) {
        Some("generate") => cmd_generate(&repo, &rest[2..].join(" ")).map(|_| 0),
        Some("state") => cmd_state(&repo),
        Some("verify") => cmd_verify(&repo),
        Some("phase") => match rest.get(2) {
            Some(label) => cmd_phase(&repo, label).map(|_| 0),
            None => Err("phase needs a label".to_string()),
        },
        Some(other) => Err(format!(
            "unknown subcommand `harness {}`\n\n{}",
            other,
            usage()
        )),
        None => Err(usage()),
    };

    match result {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("{}", e);
            ExitCode::from(2)
        }
    }
}
