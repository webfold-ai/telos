//! `margin-research` binary — CLI entry point for the research agent.

use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(author, version, about = "Margin Research Agent — one-shot scenario runner")]
struct Args {
    /// Run all 6 scenarios (default: just the named one).
    #[arg(long)]
    all: bool,

    /// Scenario to run: operately | syndesi | webfold | kleis | qwen | ab-trace
    #[arg(value_name = "SCENARIO")]
    scenario: Option<String>,

    /// Output directory for scenario results.
    #[arg(long, default_value = "/tmp/margin-research")]
    output: PathBuf,

    /// Path to A/B results JSON (env: AB_RESULTS_PATH).
    #[arg(long)]
    ab_results: Option<PathBuf>,
}

fn main() {
    // Initialise logging
    if std::env::var("RUST_LOG").is_err() {
        std::env::set_var("RUST_LOG", "info");
    }
    env_logger::init();

    let args = Args::parse();

    // Apply AB_RESULTS_PATH if set via CLI
    if let Some(p) = &args.ab_results {
        std::env::set_var("AB_RESULTS_PATH", p.to_string_lossy().as_ref());
    }

    let output_dir = &args.output;
    std::fs::create_dir_all(output_dir).expect("failed to create output directory");

    let results: Vec<(String, Result<margin_research_agent::ScenarioResult, _>)> = if args.all {
        println!("Running all 6 research scenarios → {}", output_dir.display());
        margin_research_agent::run_all(output_dir.clone())
    } else {
        let name = args.scenario.expect("--scenario SCENARIO required when --all not set");
        println!("Running scenario '{}' → {}", name, output_dir.display());
        vec![(name.clone(), margin_research_agent::run_one(&name, output_dir.clone()))]
    };

    let mut all_ok = true;
    for (name, result) in results {
        match result {
            Ok(r) => {
                if r.blocked {
                    println!("  [BLOCKED] {}: {}", name, r.blocked_reason.as_deref().unwrap_or("?"));
                } else {
                    println!("  [OK] {} → {}", name, r.outfile);
                }
                println!("          summary: {}", r.summary);
            }
            Err(e) => {
                eprintln!("  [ERROR] {}: {}", name, e);
                all_ok = false;
            }
        }
    }

    if all_ok {
        println!("\nAll scenarios completed.");
    } else {
        std::process::exit(1);
    }
}
