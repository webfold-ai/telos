//! CLI command runner and JSON/stdout reporting for archive comparison.

use std::path::PathBuf;

use anyhow::{bail, Context};
use serde_json::{json, Value};

use super::archive::{compare_archive, median, ArchiveReport};
use super::suite::load_suite;

/// `telos-runtime compare-suite --run DIR [--suite DIR] [--json]`.
pub fn run(args: &[String]) -> anyhow::Result<()> {
    let mut run = None;
    let mut suite_path = PathBuf::from("domains/evolve");
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--run" | "--suite" => {
                let flag = args[i].as_str();
                let value = args
                    .get(i + 1)
                    .with_context(|| format!("{flag} requires a value"))?
                    .clone();
                if flag == "--run" {
                    run = Some(PathBuf::from(value));
                } else {
                    suite_path = value.into();
                }
                i += 2;
            }
            "--json" => {
                as_json = true;
                i += 1;
            }
            other => bail!("unknown compare-suite option {other:?}"),
        }
    }
    let run = run.context("--run is required")?;
    let suite = load_suite(&suite_path)?;
    let report = compare_archive(&run, Some(&suite))?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&report_json(&report))?);
    } else {
        println!(
            "run {}  suite={}  k={}  S={}  missing={}  partial={}",
            report.run,
            report.suite.as_deref().unwrap_or("unknown"),
            report.k.map_or("unknown".into(), |v| v.to_string()),
            report.score.map_or("unknown".into(), |v| format!("{v:.4}")),
            report.missing.map_or("unknown".into(), |v| v.to_string()),
            report.partial
        );
        println!(
            "trials={} models={} tools={} errors={} terminal_mix={:?}",
            report.observed,
            if report.models.is_empty() {
                "unknown".into()
            } else {
                report.models.join(",")
            },
            report.tools,
            report.errors,
            report.terminal_mix
        );
        println!(
            "tokens in={} out={} cache_read={} usage_unknown={}",
            report.tokens_in, report.tokens_out, report.cache_read, report.usage_unknown
        );
        for issue in &report.issues {
            println!("issue: {issue}");
        }
    }
    if report.issues.iter().any(|i| {
        i.contains("disagrees")
            || i.contains("invalid reward")
            || i.contains("duplicate")
            || i.contains("unexpected result")
            || i.contains("mismatches directory")
            || i.contains("chain lost tail")
            || i.contains("chain diverged")
    }) {
        bail!("archive integrity validation failed");
    }
    Ok(())
}

fn report_json(report: &ArchiveReport) -> Value {
    json!({"schema":"intent.suite-comparison/2", "run":report.run, "suite":report.suite, "k":report.k, "S":report.score,
        "missing":report.missing,"n_expected":report.expected,"observed":report.observed,"rewards":report.rewards,
        "wall_ms":{"n":report.wall_ms.len(),"median":median(&report.wall_ms.iter().map(|v| *v as f64).collect::<Vec<_>>())},
        "per_task":report.per_task.iter().map(|(task, row)| (task.clone(), json!({"n":row.n,"mean_reward":row.mean_reward,"wall_ms_median":row.wall_ms_median,"tools_median":row.tools_median,"tokens_out":row.tokens_out}))).collect::<serde_json::Map<_,_>>(),
        "models":report.models,"errors":report.errors,"tools":report.tools,
        "tokens":{"in":report.tokens_in,"out":report.tokens_out,"cache_read":report.cache_read,"any_usage_unknown":report.usage_unknown},
        "terminal_mix":report.terminal_mix,"partial":report.partial,"selection_eligible":report.selection_eligible,"issues":report.issues})
}
