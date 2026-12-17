//! `telos-hook policy` - the ONE command that applies an owner-floor policy table, reads the deployed policy
//! back, and (until the deployment units land) deploys one.
//!
//! Three things live here, and this file holds no policy:
//!
//! * `check` / `apply`: a thin CLI over [`telos_harness::policy_apply`] for the hand-placed tables (the
//!   bootstrap forms: read the reviewed table(s), validate the whole set with the hook's own parser, install
//!   atomically, record the before/after hashes and the diff). T9 retires them with the hand placement.
//! * `status`: what the hook reads right now through [`crate::policy_reader`] - the deployed, signed artefact
//!   (its digest, the receipt of its apply, the tables it carries), the compiled-in bootstrap tables, or a
//!   deployment that cannot be verified - the same read `gate` and `harness check` make at start.
//! * `deploy`: the test-harness deployer - write a deployment directory from a repository's `.caretaker/policy/`
//!   (what `caretakerctl policy sign` and `policy apply` wrote) with the latest applied receipt as the pointer,
//!   read back the way the hook reads it. It writes no keys: the trusted keys are the root-owned anchor
//!   (`/etc/telos-policy/keys`), which only the owner places. The contract is `docs/harness-policy/deployed-policy.md`;
//!   T7's unit writes the same directory, as root.

use std::path::PathBuf;

use telos_harness::policy_apply::{self, ApplyOptions, PolicyInput, PolicyKind};

use crate::policy_reader::{self, DEPLOY_DIR_ENV};

pub fn usage() -> &'static str {
    "telos-hook policy: the owner-floor policy tables, and the deployed policy the hook reads

Usage:
  telos-hook policy check --placement <file> [--remote-build <file>]
  telos-hook policy apply --placement <file> [--remote-build <file>]
                          [--record <file>] [--dry-run] [--allow-narrow]
                          [--allow-documentation]
  telos-hook policy status [--json]
  telos-hook policy deploy --from <repo> --to <dir>

  check   validate every table completely; one invalid row refuses the whole set
  apply   validate, then install into the host policy paths atomically, recording the
          before/after SHA-256 and the unified diff (printed, and written to --record)
  --dry-run              validate and report the hashes and diff, write nothing
  --allow-narrow         allow a table that drops a host or segment the live policy names
  --allow-documentation  allow the DOCUMENTATION placement policy (refused by default)
  status                 what the hook reads at start: deployed (digest, receipt, tables), bootstrap
                          (the compiled-in tables, the paths looked in), or closed (exit 2)
  deploy                 the test-harness deployment: copy a repository's .caretaker/policy/ into <dir>
                          with the latest applied receipt as the pointer, swapped in whole; it writes NO keys
                          (the trusted keys are the root-owned /etc/telos-policy/keys, placed by the owner);
                          the result is read back as the hook reads it, and a deployment the hook would
                          refuse is reported with its reason (exit 2) - the pointer stays, so the hook
                          names that cause too. Run as root: the hook requires the directory root-owned

The policy table is the source of truth; `apply` is the only writer of the hand-placed tables. The hook reads
the applied file, never the table. The deployed policy (`deploy`, then `status`) is the reviewed, signed
artefact caretaker applies: docs/harness-policy/deployed-policy.md."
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
        return Err(
            "give at least one table: --placement <file> or --remote-build <file>".to_string(),
        );
    }
    Ok(Parsed { inputs, options })
}

pub fn run(args: &[String]) -> std::process::ExitCode {
    match args.first().map(String::as_str) {
        Some("check") => check(&args[1..]),
        Some("apply") => apply(&args[1..]),
        Some("status") => status(&args[1..]),
        Some("deploy") => deploy(&args[1..]),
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

/// `telos-hook policy status [--json]`: the read every hook process makes at start, printed.
fn status(args: &[String]) -> std::process::ExitCode {
    let loaded = policy_reader::load();
    if args.iter().any(|a| a == "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&policy_reader::status_json(&loaded)).unwrap_or_default()
        );
    } else {
        println!("{}", policy_reader::status_line(&loaded));
        if loaded.closed().is_none() {
            let tables = telos_harness::policy_tables::tables();
            println!(
                "model policy in force: {}",
                telos_harness::owner_floor::pools_summary_of(&tables)
            );
            println!(
                "tables: {} loop phrases, {} rule texts, {} destructive classes{}{}",
                tables.loop_phrases.len(),
                tables.rules.len(),
                tables.destructive.len(),
                tables
                    .placement
                    .map(|p| format!(", placement from {:?}", p.0.source))
                    .unwrap_or_default(),
                tables
                    .remote_build
                    .map(|r| format!(
                        ", remote-build {} (note: {:?})",
                        if r.is_strict() { "strict" } else { "advisory" },
                        r.note()
                    ))
                    .unwrap_or_default(),
            );
        }
    }
    if loaded.closed().is_some() {
        std::process::ExitCode::from(2)
    } else {
        std::process::ExitCode::SUCCESS
    }
}

/// `telos-hook policy deploy --from <repo> --to <dir>`: the test-harness deployment (no keys: see [`policy_reader::deploy`]).
fn deploy(args: &[String]) -> std::process::ExitCode {
    let mut from: Option<PathBuf> = None;
    let mut to: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--from" | "--to" => {
                let Some(value) = args.get(i + 1).filter(|v| !v.starts_with("--")) else {
                    eprintln!("telos-hook policy deploy: {arg} needs a value\n{}", usage());
                    return std::process::ExitCode::from(2);
                };
                if arg == "--from" {
                    from = Some(PathBuf::from(value));
                } else {
                    to = Some(PathBuf::from(value));
                }
                i += 1;
            }
            other => {
                eprintln!(
                    "telos-hook policy deploy: unknown argument {other}\n{}",
                    usage()
                );
                return std::process::ExitCode::from(2);
            }
        }
        i += 1;
    }
    let (Some(from), Some(to)) = (from, to) else {
        eprintln!(
            "telos-hook policy deploy: --from <repo> and --to <dir> are required\n{}",
            usage()
        );
        return std::process::ExitCode::from(2);
    };
    match policy_reader::deploy(&from, &to) {
        Ok(policy_reader::DeployOutcome::Deployed(current)) => {
            println!(
                "deployed {} (receipt {}, applied {}, signed by {}) to {} and read it back as the hook does: deployed; the hook reads it at its next start ({} or the system path)",
                current.policy_digest, current.receipt_id, current.applied_at, current.signed_by, to.display(), DEPLOY_DIR_ENV
            );
            println!(
                "{}",
                serde_json::to_string_pretty(&current).unwrap_or_default()
            );
            std::process::ExitCode::SUCCESS
        }
        Ok(policy_reader::DeployOutcome::NothingApplied { repo }) => {
            eprintln!(
                "telos-hook policy deploy: nothing to deploy: {repo}'s evidence stream holds no applied record; run `caretakerctl policy sign` and `policy apply` there first"
            );
            std::process::ExitCode::from(2)
        }
        Ok(policy_reader::DeployOutcome::Refused(current, reason, detail)) => {
            eprintln!(
                "telos-hook policy deploy REFUSED: the deployment at {} ({} receipt {}) is written, and the hook refuses it: {reason}: {detail}",
                to.display(),
                current.policy_digest,
                current.receipt_id
            );
            std::process::ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("telos-hook policy deploy: {e}");
            std::process::ExitCode::from(2)
        }
    }
}
