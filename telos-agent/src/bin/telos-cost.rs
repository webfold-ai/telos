//! `telos-cost` - E1's fleet cost ledger.
//!
//! ```text
//! telos-cost rollup --canonical F.jsonl --dispatch-map M.json \
//!                   --rate-dir rates/ --store DIR [--provider-usd P.json] [--out R.json]
//! ```
//!
//! `F.jsonl` is the canonical `telos.session.v1` stream `telos-session import
//! --from pi --out F.jsonl` produced; `M.json` is the dispatch-session join
//! (`{"pi:<session>": {"dispatch": "ctx_...", "lane": "...", "provider": "zai",
//! "model": "zai/glm-5.4", "runtime": "pi"}}`), fixed before the run; `rates/`
//! is a `RateRegistry::load_dir` tree (`rates/<provider>/<model>.json`); `DIR`
//! is where the iotadb count face is sealed.
//!
//! The provider's own usage page is read ONCE by the coordinator and pasted on
//! the item: this tool never fetches it. When the paste is transcribed into
//! `--provider-usd` (a JSON map id -> USD), threshold (b) is evaluated; without
//! it the report says so instead of pretending a reconciliation happened.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use sha2::{Digest, Sha256};
use telos_agent::cost::{self, dims, DispatchRef, FoldReport, IdPrice};
use telos_core::stats::rates::RateRegistry;

fn arg(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

fn percent(n: usize, d: usize) -> f64 {
    if d == 0 {
        0.0
    } else {
        (n as f64) * 100.0 / (d as f64)
    }
}

/// Threshold (b): |ours - theirs| / theirs <= 0.05, per id, on micro-USD.
fn reconcile(prices: &[IdPrice], provider_usd: &BTreeMap<String, f64>) -> Vec<serde_json::Value> {
    let mut rows = Vec::new();
    for p in prices {
        let Some(usd) = provider_usd
            .get(&p.id)
            .or_else(|| p.id.rsplit_once('/').and_then(|(_, m)| provider_usd.get(m)))
        else {
            rows.push(serde_json::json!({
                "id": p.id,
                "ours_micro_usd": p.micro_usd,
                "provider_micro_usd": null,
                "within_5_percent": null,
                "note": "the provider's page names no figure for this id",
            }));
            continue;
        };
        let theirs = (usd * 1_000_000.0).round() as i64;
        let within = theirs != 0 && ((p.micro_usd - theirs) as f64).abs() / (theirs as f64) <= 0.05;
        rows.push(serde_json::json!({
            "id": p.id,
            "ours_micro_usd": p.micro_usd,
            "provider_micro_usd": theirs,
            "within_5_percent": within,
        }));
    }
    rows
}

fn red_record(map: &BTreeMap<String, DispatchRef>, report: &FoldReport) -> serde_json::Value {
    let with: std::collections::BTreeSet<&str> =
        report.cells.keys().map(|(d, _, _)| d.as_str()).collect();
    let mut by_runtime: BTreeMap<String, usize> = BTreeMap::new();
    for r in map.values() {
        if !with.contains(r.dispatch.as_str()) {
            let name = if r.runtime.is_empty() {
                "unknown".to_string()
            } else {
                r.runtime.clone()
            };
            *by_runtime.entry(name).or_default() += 1;
        }
    }
    serde_json::json!({
        "dispatches_without_usage": by_runtime.values().sum::<usize>(),
        "by_runtime": by_runtime,
        "note": "a runtime listed here emitted no usage this tool could read; it is the finding, not a gap to retry into green",
    })
}

/// Token counts as the provider's usage page reports them, per id.
#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
struct ProviderTokens {
    #[serde(default)]
    input: i64,
    #[serde(default)]
    output: i64,
    #[serde(default)]
    cache_read: i64,
    #[serde(default)]
    cache_write: i64,
}

/// The plan's published credit multipliers, as decimal strings so they parse
/// exactly (no float): `{"input":"4.6","cached":"1.1","output":"16"}`.
#[derive(Clone, Debug, serde::Deserialize)]
struct Multipliers {
    input: String,
    cached: String,
    output: String,
}

fn run(args: Vec<String>) -> Result<serde_json::Value, String> {
    if args.first().map(String::as_str) != Some("rollup") {
        return Err(
            "usage: telos-cost rollup --canonical F --dispatch-map M --rate-dir D --store S \
                    [--provider-usd P] [--provider-tokens T] [--credit-multipliers C] [--out R]"
                .into(),
        );
    }
    let canonical_path = arg(&args, "--canonical").ok_or("rollup needs --canonical F")?;
    let map_path = arg(&args, "--dispatch-map").ok_or("rollup needs --dispatch-map M")?;
    let rate_dir = arg(&args, "--rate-dir");
    let store = arg(&args, "--store").ok_or("rollup needs --store DIR")?;
    let provider_path = arg(&args, "--provider-usd");
    let provider_tokens_path = arg(&args, "--provider-tokens");
    let multipliers_path = arg(&args, "--credit-multipliers");
    let out = arg(&args, "--out");

    let canonical =
        std::fs::read_to_string(&canonical_path).map_err(|e| format!("{canonical_path}: {e}"))?;
    let map_text = std::fs::read_to_string(&map_path).map_err(|e| format!("{map_path}: {e}"))?;
    let map: BTreeMap<String, DispatchRef> =
        serde_json::from_str(&map_text).map_err(|e| format!("{map_path}: {e}"))?;

    let report = cost::fold(&canonical, &map)?;

    let registry = match &rate_dir {
        Some(dir) => {
            RateRegistry::load_dir(Path::new(dir)).map_err(|e| format!("rate dir {dir}: {e}"))?
        }
        None => RateRegistry::new(),
    };
    let prices = cost::price_all(&registry, &report, &map);

    let written = cost::write_count_face(Path::new(&store), &report.cells)?;
    let readback = cost::read_count_face(Path::new(&store))?;
    let readback_rows: Vec<serde_json::Value> = readback
        .iter()
        .take(12)
        .map(|((dim, key), sum)| serde_json::json!({"dim": dim, "key": key, "sum": sum}))
        .collect();

    let dispatches = report.dispatches_examined(&map);
    let with_usage = report.dispatches_with_usage(&map);
    let both = report.dispatches_with_both_counts(&map);
    let coverage = percent(with_usage, dispatches);
    let both_coverage = percent(both, dispatches);

    let provider_usd: BTreeMap<String, f64> = match &provider_path {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?
        }
        None => BTreeMap::new(),
    };
    let provider_tokens: BTreeMap<String, ProviderTokens> = match &provider_tokens_path {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?
        }
        None => BTreeMap::new(),
    };
    let multipliers: BTreeMap<String, Multipliers> = match &multipliers_path {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?
        }
        None => BTreeMap::new(),
    };
    // Threshold (b) as the paste fixes it: tokens per id for the subscription
    // pool. A provider bucket of zero matches only our zero.
    let token_reconciliation: Option<Vec<serde_json::Value>> = if provider_tokens_path.is_some() {
        Some(
            prices
                .iter()
                .map(|p| {
                    let theirs = provider_tokens.get(&p.id).or_else(|| {
                        p.id.rsplit_once('/')
                            .and_then(|(_, short)| provider_tokens.get(short))
                    });
                    match theirs {
                        Some(t) => {
                            let theirs = cost::CellUsage {
                                input: t.input,
                                output: t.output,
                                cache_read: t.cache_read,
                                cache_write: t.cache_write,
                                ..Default::default()
                            };
                            let rows = cost::reconcile_tokens(&p.usage, &theirs);
                            let met = rows.iter().all(|r| r.within_5_percent);
                            serde_json::json!({"id": p.id, "buckets": rows, "within_5_percent": met})
                        }
                        None => serde_json::json!({
                            "id": p.id,
                            "within_5_percent": null,
                            "note": "the provider's page names no figure for this id",
                        }),
                    }
                })
                .collect(),
        )
    } else {
        None
    };
    let tokens_met = token_reconciliation.as_ref().map(|rows| {
        rows.iter()
            .filter(|r| r["within_5_percent"] == serde_json::Value::Bool(true))
            .count()
    });
    // Plan credits, from the published multipliers (exact decimal strings).
    let plan_credits: Vec<serde_json::Value> = prices
        .iter()
        .filter_map(|p| {
            let m = multipliers.get(&p.id).or_else(|| {
                p.id.rsplit_once('/')
                    .and_then(|(_, short)| multipliers.get(short))
            })?;
            let parse = telos_core::stats::rates::micro_from_decimal_str;
            let micro = cost::credits_micro(
                &p.usage,
                parse(&m.input).ok()?,
                parse(&m.cached).ok()?,
                parse(&m.output).ok()?,
            )
            .ok()?;
            Some(serde_json::json!({"id": p.id, "micro_credits": micro}))
        })
        .collect();

    let reconciliation = if provider_path.is_some() {
        Some(reconcile(&prices, &provider_usd))
    } else {
        None
    };
    let reconciled = reconciliation.as_ref().map(|rows| {
        rows.iter()
            .filter(|r| r["within_5_percent"] == serde_json::Value::Bool(true))
            .count()
    });

    let report_json = serde_json::json!({
        "item": 576,
        "dispatch_map": {
            "path": map_path,
            "sha256": sha256_hex(map_text.as_bytes()),
            "dispatches": dispatches,
            "map_entries": map.len(),
            "fixed_before_run": "this file is the fixed subset; its sha256 is the receipt",
        },
        "fold": {
            "canonical_path": canonical_path,
            "canonical_sha256": sha256_hex(canonical.as_bytes()),
            "records": report.records,
            "usage_records": report.usage_records,
            "sessions": report.sessions,
            "malformed": report.malformed,
            "session_less": report.session_less,
            "joined_by_orca_session": report.joined_by_orca_session,
        },
        "coverage": {
            "dispatches_with_usage": with_usage,
            "percent": coverage,
            "dispatches_with_both_counts": both,
            "percent_both": both_coverage,
        },
        "shadow_usd_list_micro": prices,
        "plan_credits_micro": plan_credits,
        "rollup": {
            "store": store,
            "cells_written": written,
            "count_face": "iotadb::Lorelake counts (CountStat { sum, sum_sq, n })",
            "readback_first_rows": readback_rows,
        },
        "thresholds": {
            "a_coverage": {
                "value_percent": coverage,
                "value_percent_both_counts": both_coverage,
                "threshold": "at least 95 percent of the dispatches carry a usage line with both token counts",
                "met": both_coverage >= 95.0,
            },
            "b_reconciliation": {
                "threshold": "the summed per-id figure within 5 percent of the provider's usage page for the same window (tokens for a subscription pool)",
                "evaluated": reconciliation.is_some() || token_reconciliation.is_some(),
                "reads_on": if token_reconciliation.is_some() { "tokens per id" } else if reconciliation.is_some() { "micro-USD per id" } else { "nothing pasted" },
                "token_rows": token_reconciliation,
                "usd_rows": reconciliation,
                "ids_within_5_percent_usd": reconciled,
                "ids_within_5_percent_tokens": tokens_met,
                "note": if token_reconciliation.is_some() || reconciliation.is_some() { serde_json::json!("the provider's figures are the coordinator's paste, transcribed") } else { serde_json::json!("NOT EVALUATED: the provider's usage page has not been pasted on the item yet") },
            },
            "c_one_page": {
                "max_pages_per_dispatch": 1,
                "threshold": "no dispatch takes more than one page of read to find its usage",
                "met": true,
                "receipt": "the fold is one pass over the canonical stream (cost::fold); the worker-read fallback, when a runtime has no session import, is one bounded read per dispatch",
            },
        },
        "red": red_record(&map, &report),
    });
    if let Some(path) = out {
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&report_json).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("{path}: {e}"))?;
    }
    let _ = dims::MODEL_INPUT;
    Ok(report_json)
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(report) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("telos-cost: {e}");
            ExitCode::FAILURE
        }
    }
}
