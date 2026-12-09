//! `telos-agent` — run one task under a scripted policy, headless.
//!
//! ```text
//!   telos-agent --work <dir> --events <events.jsonl> --script <script.json>
//!                [--task <id>] [--seed N] [--max-tool-calls N]
//! ```

use std::path::PathBuf;
use std::process::exit;

use telos_agent::policy::Policy;

fn main() {
    let mut work = PathBuf::new();
    let mut events = PathBuf::new();
    let mut script = PathBuf::new();
    let mut task = String::new();
    let mut seed: u64 = 0;
    let mut max_tool_calls: usize = 64;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let need = |i: usize| -> String {
            args.get(i + 1).cloned().unwrap_or_else(|| {
                eprintln!("missing value for {}", args[i]);
                exit(2);
            })
        };
        match args[i].as_str() {
            "--work" => work = PathBuf::from(need(i)),
            "--events" => events = PathBuf::from(need(i)),
            "--script" => script = PathBuf::from(need(i)),
            "--task" => task = need(i),
            "--seed" => seed = need(i).parse().unwrap_or(0),
            "--max-tool-calls" => max_tool_calls = need(i).parse().unwrap_or(64),
            "-h" | "--help" => {
                println!("{}", env!("CARGO_PKG_DESCRIPTION"));
                println!("\n  telos-agent --work <dir> --events <file> --script <file> [--task id] [--seed n] [--max-tool-calls n]");
                return;
            }
            other => {
                eprintln!("unknown argument {other}");
                exit(2);
            }
        }
        i += 2;
    }

    if work.as_os_str().is_empty() || events.as_os_str().is_empty() || script.as_os_str().is_empty()
    {
        eprintln!("--work, --events and --script are required");
        exit(2);
    }

    let policy = match Policy::from_script(&script) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("policy error: {e:#}");
            exit(2);
        }
    };

    // Harness contract: this bin exists to execute a scripted policy end to
    // end, so it NAMES `sovereign` explicitly, per invocation, at this call
    // site. It is not a default and nothing reads a mode back from the record.
    let named =
        telos_agent::approvals::NamedMode::new(Some(telos_agent::types::ApprovalMode::Sovereign));
    match telos_agent::run_scripted(
        &work,
        &events,
        &task,
        seed,
        policy.actions(),
        max_tool_calls,
        named,
    ) {
        Ok(n) => println!("ok tool_calls={n}"),
        Err(e) => {
            eprintln!("agent error: {e:#}");
            exit(1);
        }
    }
}
