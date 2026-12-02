//! Tooling CLI surface: `telos-runtime check`, `telos-runtime controls`, `telos-runtime guard`,
//! `telos-runtime proof` and `telos-runtime suite`.
//!
//! The `check`/`controls` handlers were moved verbatim out of `main.rs` (a pure
//! relocation: the parsing, routing, emitted stdout/stderr and exit codes are
//! unchanged). They are the tooling half of the CLI: `check` routes the composite
//! static gate suite in [`super::gates`], and `controls` routes the catalogue
//! reader in [`super::controls`] plus the bounded group runner in
//! [`super::controls_group`].
//!
//! `guard`, `proof` and `suite` are the native Rust routes for the three tooling
//! targets that still ran Python: [`super::cache_guard`],
//! [`super::proof_register`] and [`crate::evaluation::run_suite`]. They follow
//! the same convention as `check`: [`validate_flags`] + [`fail_usage`] first, a
//! usage error exits `2`, and any failed check is a nonzero exit with an
//! attributable per-check line.

use std::path::PathBuf;
use std::time::Duration;

use crate::{fail_usage, opt, validate_flags};
use telos_agent::types::exit;

/// `telos-runtime check` — the read-only Rust checker path over the repository.
///
/// The composite static gate suite in `tooling::gates` runs every check,
/// including the proof-register and cache-guard ports as the named
/// `proof_register` and `cache_guard` gates. Each failure is named by its gate;
/// any failure is a nonzero exit (`exit::FAILURE`). Nothing is written to the
/// tree. `gates::run` requires an explicit root, so one is always passed.
/// `--controls` runs the red-control proof of each static gate instead of the
/// positive suite (the Rust replacement for `python3 scripts/gates.py --controls`).
pub(crate) fn check_cmd(args: &[String]) -> i32 {
    if let Err(message) = validate_flags(args, &["--root"], &["--controls"]) {
        fail_usage(&message);
    }
    let mut forwarded: Vec<String> = args.to_vec();
    if opt(args, "--root").is_none() {
        forwarded.push("--root".into());
        forwarded.push(".".into());
    }
    match super::gates::run(&forwarded) {
        Ok(()) => exit::OK,
        Err(error) => {
            eprintln!("telos-runtime: check: {error:#}");
            exit::FAILURE
        }
    }
}

/// `telos-runtime controls` — the Rust control-runner surface over
/// `crates/intent-cli/src/tooling/control_catalog.json`: list the executable /
/// unsupported catalogue coverage, or run one control's baseline/mutation/
/// restore triple in a throwaway copy. Read-only with respect to the working
/// tree; a non-passing verdict is reported by `tooling::controls::run`.
///
/// `--group <name>` / `--all` select the GROUP surface instead: one bounded
/// `tooling::controls_group::run_group` over every recipe in the group (the
/// whole catalogue for `all`), with per-recipe receipts and one shared deadline.
pub(crate) fn controls_cmd(args: &[String]) -> i32 {
    const VALUE_FLAGS: &[&str] = &["--root", "--catalog", "--control", "--budget-seconds"];
    if args.iter().any(|arg| arg == "--group" || arg == "--all") {
        return controls_group_cmd(args);
    }
    if let Err(message) = validate_flags(args, VALUE_FLAGS, &[]) {
        fail_usage(&message);
    }
    // The whole-invocation ceiling is enforced at the CLI boundary too, so an
    // unbounded `--budget-seconds` is a usage error (2) even without a group.
    if let Some(raw) = opt(args, "--budget-seconds") {
        if let Err(message) = parse_controls_budget(&raw) {
            fail_usage(&message);
        }
    }
    match super::controls::run(args) {
        Ok(()) => exit::OK,
        Err(error) => {
            eprintln!("telos-runtime: controls: {error:#}");
            exit::FAILURE
        }
    }
}

/// Parse and bound `--budget-seconds`: `0`, or a value above the accepted
/// whole-invocation ceiling ([`super::controls::MAX_BUDGET_SECS`], 540), is
/// refused as unbounded rather than silently clamped.
fn parse_controls_budget(raw: &str) -> Result<Duration, String> {
    let seconds: u64 = raw
        .parse()
        .map_err(|_| format!("--budget-seconds must be an integer, got {raw:?}"))?;
    if seconds == 0 || seconds > super::controls::MAX_BUDGET_SECS {
        return Err(format!(
            "--budget-seconds must be between 1 and {}; an unbounded budget is refused",
            super::controls::MAX_BUDGET_SECS
        ));
    }
    Ok(Duration::from_secs(seconds))
}

/// `telos-runtime controls --group <name>` / `--all` — run one catalogue group through
/// `tooling::controls_group::run_group` under a single bounded group deadline.
/// `--root` defaults to `.`; `--budget-seconds` defaults to the accepted
/// ceiling (540).
///
/// The report is printed with its measured coverage, then `GroupReport::verify`
/// is the arbiter: an incomplete group (short coverage, a truncated budget, a
/// duplicate/out-of-group receipt, or a mismatched receipt identity) is refused
/// with its attributable reason and a nonzero exit. An incomplete group is
/// never success.
fn controls_group_cmd(args: &[String]) -> i32 {
    let mut group: Option<String> = None;
    let mut all = false;
    let mut root: Option<String> = None;
    let mut budget = Duration::from_secs(super::controls::MAX_BUDGET_SECS);
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--all" => {
                all = true;
                index += 1;
            }
            flag @ ("--group" | "--root" | "--budget-seconds") => {
                let Some(value) = args.get(index + 1) else {
                    fail_usage(&format!("missing value for {flag}"));
                };
                if value.starts_with("--") {
                    fail_usage(&format!("missing value for {flag}"));
                }
                match flag {
                    "--group" => group = Some(value.clone()),
                    "--root" => root = Some(value.clone()),
                    _ => match parse_controls_budget(value) {
                        Ok(parsed) => budget = parsed,
                        Err(message) => fail_usage(&message),
                    },
                }
                index += 2;
            }
            other => fail_usage(&format!("unknown argument {other}")),
        }
    }
    if all && group.is_some() {
        fail_usage("--all and --group are mutually exclusive");
    }
    let group_or_all = match (all, group) {
        (true, _) => "all".to_owned(),
        (false, Some(name)) => name,
        (false, None) => fail_usage("controls group mode requires --group <name> or --all"),
    };
    let root = PathBuf::from(root.unwrap_or_else(|| ".".into()));
    let catalog_path = root.join(super::controls_group::CATALOG_REL);
    let catalog = match super::controls::Catalog::load(&catalog_path) {
        Ok(catalog) => catalog,
        Err(error) => {
            eprintln!("telos-runtime: controls: {error:#}");
            return exit::FAILURE;
        }
    };
    let config = super::controls::RunnerConfig {
        budget,
        ..super::controls::RunnerConfig::default()
    };
    let report = match super::controls_group::run_group(&catalog, &group_or_all, &root, &config) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("telos-runtime: controls: {error:#}");
            return exit::FAILURE;
        }
    };
    let (receipts, expected) = report.coverage();
    // Coverage/integrity and acceptance are two DISTINCT statements.
    // `verify()` only says every recipe in the group produced a receipt of the
    // same identity; acceptance additionally requires that every one is `Pass`.
    // A Refused / Inconclusive / Fail recipe is accounted coverage — it stays in
    // the denominator — and it makes the run NOT accepted.
    let integrity = report.verify();
    let non_pass: Vec<&super::controls_group::RecipeReceipt> = report
        .receipts
        .iter()
        .filter(|receipt| receipt.verdict != super::controls::Verdict::Pass)
        .collect();
    let accepted = integrity.is_ok() && report.complete && non_pass.is_empty();
    println!(
        "controls group `{}`: elapsed={:.2}s budget={:.2}s coverage={}/{} complete={}",
        report.group,
        report.elapsed.as_secs_f64(),
        report.budget.as_secs_f64(),
        receipts,
        expected,
        report.complete
    );
    println!(
        "controls group `{}`: coverage-integrity={} acceptance={} (non-pass={}/{})",
        report.group,
        if integrity.is_ok() { "ok" } else { "FAILED" },
        if accepted { "ok" } else { "NOT ACCEPTED" },
        non_pass.len(),
        expected
    );
    println!(
        "  completed={} refused={} inconclusive={}",
        report.completed(),
        report.refused(),
        report.inconclusive()
    );
    for receipt in &report.receipts {
        let note = receipt
            .refusal
            .clone()
            .unwrap_or_else(|| format!("{:?}", receipt.verdict));
        println!(
            "  {:>34} {:?} tests={} {:.2}s  {}",
            receipt.name,
            receipt.verdict,
            receipt.tests_run(),
            receipt.elapsed().as_secs_f64(),
            note
        );
    }
    if let Err(error) = &integrity {
        eprintln!(
            "telos-runtime: controls: group `{}` coverage integrity failed: {error:#}",
            report.group
        );
    }
    if let Some(reason) = &report.incomplete_reason {
        eprintln!("telos-runtime: controls: incomplete: {reason}");
    }
    for receipt in &non_pass {
        eprintln!(
            "telos-runtime: controls: group `{}` recipe `{}` {:?}: {}",
            report.group,
            receipt.name,
            receipt.verdict,
            receipt_reason(receipt)
        );
    }
    if accepted {
        exit::OK
    } else {
        exit::FAILURE
    }
}

/// The attributable reason a receipt is not a `Pass`: its named refusal, or a
/// compact record of each stage's verdict when the overall verdict is `Fail`.
fn receipt_reason(receipt: &super::controls_group::RecipeReceipt) -> String {
    if let Some(refusal) = &receipt.refusal {
        return refusal.clone();
    }
    let mut stages = Vec::new();
    for (name, stage) in [
        ("baseline", &receipt.baseline),
        ("mutation", &receipt.mutation),
        ("restore", &receipt.restore),
    ] {
        stages.push(format!("{name}={:?}", stage.verdict));
    }
    format!("stages {}", stages.join(", "))
}

/// `telos-runtime guard` — the native Rust route for the W20-T5 cache guard.
///
/// Replaces the `python3 scripts/cache_guard.py` consumer. The deterministic
/// byte-prefix fixture in [`super::cache_guard`] measures the tail-average
/// shared-prefix hit rate against the pre-registered bound; `--control shuffle`
/// is the red control. As with `check`, a missing `--root` defaults to `.`.
pub(crate) fn guard_cmd(args: &[String]) -> i32 {
    if let Err(message) = validate_flags(
        args,
        &["--root", "--control", "--requests", "--tail"],
        &["--print-threshold"],
    ) {
        fail_usage(&message);
    }
    let mut forwarded: Vec<String> = args.to_vec();
    if opt(args, "--root").is_none() {
        forwarded.push("--root".into());
        forwarded.push(".".into());
    }
    match super::cache_guard::run(&forwarded) {
        Ok(()) => exit::OK,
        Err(error) => {
            eprintln!("telos-runtime: guard: {error:#}");
            exit::FAILURE
        }
    }
}

/// `telos-runtime proof` — the native Rust route for the proof-register gate.
///
/// Replaces the `python3 scripts/proof-register.py` consumer.
/// [`super::proof_register::check`] re-checks every `[[core]]` row against its
/// Rust source, its proof-repo commit and its frozen artifact, naming each
/// failing row. Any problem is a nonzero exit; the failure surface carries the
/// SAME named diagnostic as the Python script (`FAIL proof_register`) followed
/// by one indented line per attributable problem, so a catalogue recipe that
/// used to accept through `python3 scripts/proof-register.py` keeps its exact
/// named diagnostic on the native route.
pub(crate) fn proof_cmd(args: &[String]) -> i32 {
    if let Err(message) = validate_flags(args, &["--root"], &[]) {
        fail_usage(&message);
    }
    let root = PathBuf::from(opt(args, "--root").unwrap_or_else(|| ".".into()));
    let problems = super::proof_register::check(&root);
    if problems.is_empty() {
        println!("proof: register ok ({})", root.display());
        return exit::OK;
    }
    println!("FAIL proof_register");
    for problem in &problems {
        println!("     {problem}");
    }
    println!("\nproof register: {} problem(s)", problems.len());
    exit::FAILURE
}

/// `telos-runtime suite` — the native Rust route for the frozen-suite gate.
///
/// Replaces the `python3 scripts/suite-freeze.py` consumer.
/// [`crate::evaluation::run_suite`] freezes/validates the suite membership
/// (`--check`, the default) and, with `--solvable`, proves every task still has
/// a passing reference and a sub-1.0 seed. A usage error exits `2`; any refusal
/// is a nonzero exit with the attributable reason.
///
/// `main.rs` dispatches `telos-runtime suite` here through the top-level `suite` arm,
/// so this is the single route for the subcommand.
pub(crate) fn suite_cmd(args: &[String]) -> i32 {
    if let Err(message) = validate_flags(
        args,
        &["--suite", "--split"],
        &["--write", "--check", "--solvable"],
    ) {
        fail_usage(&message);
    }
    match crate::evaluation::run_suite(args) {
        Ok(()) => exit::OK,
        Err(error) => {
            eprintln!("telos-runtime: suite: {error:#}");
            exit::FAILURE
        }
    }
}
