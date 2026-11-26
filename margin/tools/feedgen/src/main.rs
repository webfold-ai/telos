//! margin-feedgen bin — CLI entry.
//!
//! Usage: margin-feedgen [--seed N] [--days N] [--out DIR]
//! Defaults: seed 20260914, days 7, out run/ab-test/feed.

use std::path::PathBuf;

fn main() {
    let mut seed: u64 = 20_260_914;
    let mut days: u32 = 7;
    let mut out = PathBuf::from("run/ab-test/feed");

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seed" => {
                seed = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| die("--seed requires a u64"));
            }
            "--days" => {
                days = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| die("--days requires a u32 >= 1"));
            }
            "--out" => {
                out = PathBuf::from(args.next().unwrap_or_else(|| die("--out requires a path")));
            }
            other => die(&format!("unknown argument: {}", other)),
        }
    }

    println!(
        "generating feed: seed={} days={} out={}",
        seed,
        days,
        out.display()
    );
    let feed = margin_feedgen::generate(seed, days);
    let n_events: usize = feed.days.iter().map(|d| d.events.len()).sum();
    margin_feedgen::write_feed(&feed, &out)
        .unwrap_or_else(|e| die(&format!("write failed: {}", e)));
    println!(
        "wrote {} day files, {} events, {} ground-truth jobs → {}",
        feed.days.len(),
        n_events,
        feed.ground_truth.jobs.len(),
        out.display()
    );
}

fn die(msg: &str) -> ! {
    eprintln!("margin-feedgen: {}", msg);
    std::process::exit(2);
}
