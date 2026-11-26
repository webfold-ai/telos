// Binary entry point for the evidence dashboard.
//
// Usage:
//     evidence-dashboard <receipts_dir> [json|csv|html]
//
// Reads all cycle-*.json receipts from receipts_dir, builds a DashboardSnapshot,
// and prints it in the requested format.  Defaults to `html`.

use evidence_dashboard::{export_snapshot, load_receipts, ExportFormat};
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: evidence-dashboard <receipts_dir> [json|csv|html]");
        std::process::exit(1);
    }

    let receipts_path = &args[1];
    let format_str = args.get(2).map(|s| s.as_str()).unwrap_or("html");
    let format = ExportFormat::from_str(format_str)
        .unwrap_or_else(|| {
            eprintln!("Unknown format '{}', defaulting to html", format_str);
            ExportFormat::Html
        });

    let snapshot = load_receipts(receipts_path).unwrap_or_else(|e| {
        eprintln!("Failed to load receipts from '{}': {}", receipts_path, e);
        std::process::exit(1);
    });

    let output = export_snapshot(&snapshot, format).unwrap_or_else(|e| {
        eprintln!("Export failed: {}", e);
        std::process::exit(1);
    });

    println!("{}", output);
}
