//! `telos-hook policy` - the ONE command that applies an owner-floor policy table.
//!
//! It is a thin CLI over [`telos_harness::policy_apply`]: read the reviewed table(s), validate the
//! whole set with the hook's own parser, install atomically, and record the before/after hashes and
//! the diff. No JSON is typed into a live path; the table is a file and the command is the only
//! writer.

use std::path::PathBuf;

use telos_harness::policy_apply::{self, ApplyOptions, PolicyInput, PolicyKind};

pub fn usage() -> &'static str {
    "telos-hook policy: apply an owner-floor policy table atomically

Usage:
  telos-hook policy check --placement <file> [--remote-build <file>]
  telos-hook policy apply --placement <file> [--remote-build <file>]
                          [--record <file>] [--dry-run] [--allow-narrow]
                          [--allow-documentation]

  check   validate every table completely; one invalid row refuses the whole set
  apply   validate, then install into the host policy paths atomically, recording the
          before/after SHA-256 and the unified diff (printed, and written to --record)
  --dry-run              validate and report the hashes and diff, write nothing
  --allow-narrow         allow a table that drops a host or segment the live policy names
  --allow-documentation  allow the DOCUMENTATION placement policy (refused by default)

The policy table is the source of truth; this command is the only writer. The hook reads the
applied file, never the table."
}

struct Parsed {
    inputs: Vec<PolicyInput>,
    options: ApplyOptions,
}

fn parse(args: &[String], apply: bool) -> Result<Parsed, String> {
    let mut inputs = Vec::new();
    let mut options = ApplyOptions::default();
    let mut placement: Option<PathBuf> = None;
    let mut remote: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let value = |i: &mut usize| -> Result<PathBuf, String> {
            *i += 1;
            args.get(*i)
                .map(PathBuf::from)
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg {
            "--placement" => placement = Some(value(&mut i)?),
            "--remote-build" => remote = Some(value(&mut i)?),
            "--record" if apply => options.record = Some(value(&mut i)?),
            "--dry-run" if apply => options.dry_run = true,
            "--allow-narrow" if apply => options.allow_narrow = true,
            "--allow-documentation" if apply => options.allow_documentation = true,
            other => return Err(format!("unknown argument {other}")),
        }
        i += 1;
    }
    if let Some(p) = placement {
        inputs.push(PolicyInput::to_host(PolicyKind::Placement, p));
    }
    if let Some(r) = remote {
        inputs.push(PolicyInput::to_host(PolicyKind::RemoteBuild, r));
    }
    if inputs.is_empty() {
        return Err("give at least one table: --placement <file> or --remote-build <file>".to_string());
    }
    Ok(Parsed { inputs, options })
}

pub fn run(args: &[String]) -> std::process::ExitCode {
    match args.first().map(String::as_str) {
        Some("check") => check(&args[1..]),
        Some("apply") => apply(&args[1..]),
        _ => {
            eprintln!("{}", usage());
            std::process::ExitCode::from(2)
        }
    }
}

fn check(args: &[String]) -> std::process::ExitCode {
    let parsed = match parse(args, false) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("telos-hook policy check: {e}\n{}", usage());
            return std::process::ExitCode::from(2);
        }
    };
    let mut bad = Vec::new();
    for input in &parsed.inputs {
        match std::fs::read_to_string(&input.source) {
            Ok(text) => match policy_apply::validate(input.kind, &text) {
                Ok(()) => println!("{}: valid ({} bytes)", input.source.display(), text.len()),
                Err(e) => bad.push(format!("{}: {e}", input.source.display())),
            },
            Err(e) => bad.push(format!("{}: cannot be read: {e}", input.source.display())),
        }
    }
    if bad.is_empty() {
        std::process::ExitCode::SUCCESS
    } else {
        eprintln!("the table set is refused as a whole:\n{}", bad.join("\n"));
        std::process::ExitCode::from(2)
    }
}

fn apply(args: &[String]) -> std::process::ExitCode {
    let parsed = match parse(args, true) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("telos-hook policy apply: {e}\n{}", usage());
            return std::process::ExitCode::from(2);
        }
    };
    match policy_apply::apply(&parsed.inputs, &parsed.options) {
        Ok(receipt) => {
            print!("{}", receipt.render());
            if parsed.options.record.is_none() {
                println!("{}", receipt.to_json());
            }
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("telos-hook policy apply: {e}");
            std::process::ExitCode::from(2)
        }
    }
}
