//! `intent stats` — the typed `stats.db` surface (W20 T3).
//!
//! ```text
//! intent stats [rebuild|cost|cache|prompt|breaks] [--events FILE] [--db FILE]
//!              [--rates DIR] [--json]
//! ```
//!
//! Every number printed here is recomputed from the raw JSONL: the command
//! rebuilds `stats.db` from `--events` and then reads typed SQL columns. A
//! response with no `rate_version` is *refused* (cost `null`, counted), never
//! approximated (`docs/DIAGNOSTICS.md` §2.5).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use telos_agent::types::exit;
use telos_core::eval::{median, percentile};
use telos_core::stats::prefix::Composition;
use telos_core::stats::rates::RateRegistry;
use telos_core::stats::raw::{parse_jsonl, PromptBlockRow, RawEvent};
use telos_core::stats::sqlite::{rebuild, StatsStore};
use serde_json::{json, Value};

/// Parse and dispatch `intent stats`. Returns a process exit code.
pub fn run(args: &[String]) -> i32 {
    match stats_run(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("intent: {e:#}");
            exit::FAILURE
        }
    }
}

#[derive(Default)]
struct Options {
    command: String,
    events: Option<PathBuf>,
    db: Option<PathBuf>,
    rates: Option<PathBuf>,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut opts = Options {
        command: "rebuild".into(),
        ..Default::default()
    };
    let mut i = 0;
    // A leading non-flag is the subcommand.
    if let Some(first) = args.first() {
        if !first.starts_with('-') {
            opts.command = first.clone();
            i = 1;
        }
    }
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--json" => {
                opts.json = true;
                i += 1;
            }
            "--events" | "--db" | "--rates" => {
                let Some(value) = args.get(i + 1) else {
                    return Err(format!("missing value for {arg}"));
                };
                if value.starts_with("--") {
                    return Err(format!("missing value for {arg}"));
                }
                match arg {
                    "--events" => opts.events = Some(PathBuf::from(value)),
                    "--db" => opts.db = Some(PathBuf::from(value)),
                    _ => opts.rates = Some(PathBuf::from(value)),
                }
                i += 2;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    match opts.command.as_str() {
        "rebuild" | "cost" | "cache" | "prompt" | "breaks" => Ok(opts),
        other => Err(format!(
            "unknown stats subcommand {other:?} (rebuild|cost|cache|prompt|breaks)"
        )),
    }
}

fn stats_run(args: &[String]) -> Result<i32> {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("intent: {message}");
            return Ok(exit::USAGE);
        }
    };
    let events_path = opts
        .events
        .clone()
        .unwrap_or_else(|| PathBuf::from("events.jsonl"));
    if !events_path.is_file() {
        eprintln!("intent: no event log at {}", events_path.display());
        return Ok(exit::USAGE);
    }
    let db_path = opts.db.clone().unwrap_or_else(|| {
        events_path
            .parent()
            .unwrap_or(Path::new("."))
            .join("stats.db")
    });
    let rates = match &opts.rates {
        Some(dir) if dir.is_dir() => RateRegistry::load_dir(dir)
            .with_context(|| format!("load rate tables from {}", dir.display()))?,
        _ => RateRegistry::new(),
    };

    let text = std::fs::read_to_string(&events_path)
        .with_context(|| format!("read {}", events_path.display()))?;
    let events: Vec<RawEvent> = parse_jsonl(&text).context("parse raw events")?;

    let store =
        StatsStore::open(&db_path).with_context(|| format!("open {}", db_path.display()))?;
    let report = rebuild(&store, &events, &rates).context("rebuild stats.db")?;

    let value = build_report(&opts, &events, &store, &report)?;
    if opts.json {
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        print_human(&opts.command, &value);
    }
    Ok(exit::OK)
}

/// Format micro-USD at the display edge only.
fn usd(micro: i64) -> String {
    let sign = if micro < 0 { "-" } else { "" };
    let abs = micro.unsigned_abs();
    format!("{sign}{}.{:06}", abs / 1_000_000, abs % 1_000_000)
}

/// An absent statistic prints as `unknown`, never `0` — the same edge the
/// partial `hit_rate` takes at the print site (`docs/TRUST.md` #15).
fn stat(value: &Value) -> String {
    value
        .as_i64()
        .map(|v| v.to_string())
        .unwrap_or_else(|| "unknown".into())
}

/// The one composition walk: every `prompt_block` row in a log, grouped into
/// ordered compositions. `intent stats prompt` and `intent prompt inspect`
///  both read this, so there is no second grouping to drift.
pub(crate) fn compositions(events: &[RawEvent]) -> Vec<Composition> {
    let block_rows: Vec<PromptBlockRow> = events
        .iter()
        .filter_map(PromptBlockRow::from_event)
        .collect();
    telos_core::stats::prefix::compositions_from_rows(&block_rows)
}

fn build_report(
    opts: &Options,
    events: &[RawEvent],
    store: &StatsStore,
    report: &telos_core::stats::sqlite::RebuildReport,
) -> Result<Value> {
    let conn = store.connection();

    // Responses → cost (refusal counted, never approximated).
    let models = telos_core::stats::sqlite::request_models(events);
    let mut per_response = Vec::new();
    let mut total_cost: i64 = 0;
    // The priced costs the quantile will see. A refusal (cost NULL) is not in
    // this sample and is counted in `n_refused`, so the two counters partition
    // the rows: `n + n_refused == raw_rows.responses`.
    let mut cost_samples: Vec<u64> = Vec::new();
    let mut refused = 0usize;
    let mut refused_missing_version = 0usize;
    let mut refused_unknown_model = 0usize;
    {
        let mut stmt = conn.prepare(
            "SELECT session, turn, attempt, in_tokens, out_tokens, reasoning_tokens, \
             cache_read, cache_write, cost_micro_usd, rate_version, source, cost_disagrees \
             FROM responses ORDER BY session, turn, attempt",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let cost: Option<i64> = row.get(8)?;
            let session: String = row.get(0)?;
            let turn: i64 = row.get(1)?;
            let attempt: i64 = row.get(2)?;
            let rate_version: Option<String> = row.get(9)?;
            let disagrees: i64 = row.get::<_, Option<i64>>(11)?.unwrap_or(0);
            // A refusal names *why*: a missing rate version is not the same as a
            // known version with an unknown model (`docs/DIAGNOSTICS.md` §0.3).
            let refusal = if cost.is_some() {
                None
            } else if rate_version.is_none() {
                refused_missing_version += 1;
                Some("missing_rate_version")
            } else {
                refused_unknown_model += 1;
                Some("unknown_model")
            };
            if let Some(c) = cost {
                total_cost += c;
                // A negative micro-USD is not a price. It cannot enter a `u64`
                // quantile, so it leaves the sample rather than wrapping; its
                // row still carries the negative in `per_response`.
                if let Ok(sample) = u64::try_from(c) {
                    cost_samples.push(sample);
                }
            } else {
                refused += 1;
            }
            let model = models
                .get(&(session.clone(), turn.max(0) as u64, attempt.max(0) as u64))
                .cloned();
            per_response.push(json!({
                "session": session,
                "turn": turn,
                "attempt": attempt,
                "model": model,
                "in_tokens": row.get::<_, Option<i64>>(3)?,
                "out_tokens": row.get::<_, Option<i64>>(4)?,
                "reasoning_tokens": row.get::<_, Option<i64>>(5)?,
                "cache_read": row.get::<_, Option<i64>>(6)?,
                "cache_write": row.get::<_, Option<i64>>(7)?,
                "cost_micro_usd": cost,
                "cost_usd": cost.map(usd),
                "rate_version": rate_version,
                "source": row.get::<_, Option<String>>(10)?,
                "refused": refusal,
                "disagrees_with_recomputation": disagrees != 0,
            }));
        }
    }

    // Cost distribution over the priced rows only. `total_micro_usd` divides by
    // a refusal count it never names, so one expensive row is invisible in it;
    // these quantiles are over the sample that exists. `n` and `n_refused` are
    // mandatory beside every statistic: a refusal changes `n` and with it every
    // quantile, so a reader who cannot see them cannot tell a refusal from a
    // cheap run (`docs/TRUST.md` #15). An empty sample is `null` per statistic
    // and `n: 0` — never zero, never omitted.
    let priced = cost_samples.len();
    let priced_sum: u128 = cost_samples.iter().map(|&c| c as u128).sum();
    let mean = (priced > 0).then(|| (priced_sum / priced as u128) as u64);

    // Cache totals per session + derived breaks.
    let mut cache_read_total: i64 = 0;
    let mut cache_write_total: i64 = 0;
    let mut miss_total: i64 = 0;
    let mut token_total: i64 = 0;
    let mut unknown_blocks: i64 = 0;
    {
        let mut stmt = conn.prepare(
            "SELECT SUM(CASE WHEN cache_status='read' THEN tokens ELSE 0 END), \
                    SUM(CASE WHEN cache_status='write' THEN tokens ELSE 0 END), \
                    SUM(CASE WHEN cache_status='miss' THEN tokens ELSE 0 END), \
                    SUM(tokens), SUM(CASE WHEN tokens IS NULL THEN 1 ELSE 0 END) FROM blocks",
        )?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            cache_read_total = row.get::<_, Option<i64>>(0)?.unwrap_or(0);
            cache_write_total = row.get::<_, Option<i64>>(1)?.unwrap_or(0);
            miss_total = row.get::<_, Option<i64>>(2)?.unwrap_or(0);
            token_total = row.get::<_, Option<i64>>(3)?.unwrap_or(0);
            unknown_blocks = row.get::<_, Option<i64>>(4)?.unwrap_or(0);
        }
    }
    // Unknown blocks are absent from `SUM(tokens)`, so the aggregate rate is
    // *partial*; it MUST be labelled as such (§0.3 provenance).
    let hit_rate = if token_total > 0 {
        Some(cache_read_total as f64 / token_total as f64)
    } else {
        None
    };
    let hit_rate_partial = unknown_blocks > 0;

    let mut breaks = Vec::new();
    let mut breaks_refused_unknown_tokens = 0usize;
    let mut breaks_refused_rate_version = 0usize;
    {
        let mut stmt = conn.prepare(
            "SELECT session, turn, attempt, cause, shared_prefix_len, changed_suffix_tokens, \
             cost_micro_usd, rate_version FROM breaks ORDER BY session, turn, attempt",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let cost: Option<i64> = row.get(6)?;
            let changed: Option<i64> = row.get(5)?;
            let refused = if cost.is_some() {
                None
            } else if changed.is_none() {
                breaks_refused_unknown_tokens += 1;
                Some("unknown_tokens")
            } else {
                breaks_refused_rate_version += 1;
                Some("unknown_rate_version")
            };
            breaks.push(json!({
                "session": row.get::<_, String>(0)?,
                "turn": row.get::<_, i64>(1)?,
                "attempt": row.get::<_, i64>(2)?,
                "cause": row.get::<_, String>(3)?,
                "shared_prefix_len": row.get::<_, i64>(4)?,
                "changed_suffix_tokens": changed,
                "cost_micro_usd": cost,
                "cost_usd": cost.map(usd),
                "rate_version": row.get::<_, Option<String>>(7)?,
                // A refused break carries no priced counterfactual label.
                "provenance": cost.map(|_| "counterfactual"),
                "refused": refused,
            }));
        }
    }

    // Per-block composition, straight from the block rows (recomputable).
    let compositions: Vec<Value> = compositions(events).iter().map(composition_json).collect();

    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for e in events {
        *counts.entry(e.kind.clone()).or_default() += 1;
    }

    Ok(json!({
        "command": opts.command,
        "events": events.len(),
        "event_counts": counts,
        "raw_rows": {
            "sessions": report.sessions,
            "requests": report.requests,
            "blocks": report.blocks,
            "responses": report.responses,
            "tools": report.tools,
            "compactions": report.compactions,
            "breaks": report.breaks,
            "breaks_refused": report.breaks_refused,
        },
        "cost": {
            "total_micro_usd": total_cost,
            "total_usd": usd(total_cost),
            "distribution_micro_usd": {
                "n": priced,
                "n_refused": refused,
                "p50": median(&cost_samples),
                "p90": percentile(&cost_samples, 90, 100),
                "max": cost_samples.iter().copied().max(),
                "mean": mean,
                "mean_label": "floor(sum / n) over priced responses; an average that hides the tail, NOT the cost gate",
            },
            "refused_missing_rate_version": refused_missing_version,
            "refused_unknown_model": refused_unknown_model,
            "refused_total": refused,
            "disagreements_with_recomputation": report.cost_disagreements,
            "unverified_cost_fields_ignored": report.unverified_cost_ignored,
            "per_response": per_response,
        },
        "cache": {
            "cache_read_tokens": cache_read_total,
            "cache_write_tokens": cache_write_total,
            "miss_tokens": miss_total,
            "total_tokens": token_total,
            "unknown_blocks": unknown_blocks,
            "hit_rate": hit_rate,
            "hit_rate_partial": hit_rate_partial,
            "breaks": breaks,
            "breaks_refused_unknown_tokens": breaks_refused_unknown_tokens,
            "breaks_refused_rate_version": breaks_refused_rate_version,
        },
        "composition": compositions,
    }))
}

fn composition_json(comp: &Composition) -> Value {
    json!({
        "session": comp.session,
        "turn": comp.turn,
        "attempt": comp.attempt,
        "blocks": comp.blocks,
        "sum_tokens": comp.sum_tokens(),
        "has_missing": comp.has_missing(),
        "provenance": comp.provenance().as_str(),
        "cache_hit_rate": comp.cache_hit_rate(),
    })
}

fn print_human(command: &str, value: &Value) {
    match command {
        "cost" => {
            let cost = &value["cost"];
            println!(
                "cost: {} USD (micro {}) refused={} (missing_rate_version={} unknown_model={})",
                cost["total_usd"],
                cost["total_micro_usd"],
                cost["refused_total"],
                cost["refused_missing_rate_version"],
                cost["refused_unknown_model"]
            );
            let d = &cost["distribution_micro_usd"];
            println!(
                "  distribution: n={} n_refused={} p50={} p90={} max={} mean={} ({})",
                d["n"],
                d["n_refused"],
                stat(&d["p50"]),
                stat(&d["p90"]),
                stat(&d["max"]),
                stat(&d["mean"]),
                d["mean_label"]
                    .as_str()
                    .unwrap_or("mean is not the cost gate"),
            );
        }
        "cache" => {
            let cache = &value["cache"];
            println!(
                "cache: read={} write={} miss={} hit_rate={}{}",
                cache["cache_read_tokens"],
                cache["cache_write_tokens"],
                cache["miss_tokens"],
                cache["hit_rate"]
                    .as_f64()
                    .map(|h| format!("{h:.3}"))
                    .unwrap_or_else(|| "unknown".into()),
                if cache["hit_rate_partial"].as_bool().unwrap_or(false) {
                    " (partial; unknown blocks excluded)"
                } else {
                    ""
                }
            );
            if let Some(breaks) = cache["breaks"].as_array() {
                for b in breaks {
                    println!(
                        "  break turn {}: {} suffix={} cost={} USD ({})",
                        b["turn"],
                        b["cause"],
                        b["changed_suffix_tokens"],
                        b["cost_usd"].as_str().unwrap_or("refused"),
                        b["provenance"]
                            .as_str()
                            .unwrap_or_else(|| b["refused"].as_str().unwrap_or("refused"))
                    );
                }
            }
        }
        "prompt" => {
            if let Some(comps) = value["composition"].as_array() {
                for c in comps {
                    println!(
                        "turn {} blocks={} sum={} provenance={}",
                        c["turn"],
                        c["blocks"].as_array().map(Vec::len).unwrap_or(0),
                        c["sum_tokens"],
                        c["provenance"]
                    );
                }
            }
        }
        "breaks" => {
            if let Some(breaks) = value["cache"]["breaks"].as_array() {
                for b in breaks {
                    println!(
                        "break {} turn {}: {} cost={} USD",
                        b["session"],
                        b["turn"],
                        b["cause"],
                        b["cost_usd"].as_str().unwrap_or("refused")
                    );
                }
            }
        }
        _ => {
            println!(
                "rebuild: sessions={} requests={} blocks={} responses={} tools={} \
                 compactions={} breaks={} cost_refused={}",
                value["raw_rows"]["sessions"],
                value["raw_rows"]["requests"],
                value["raw_rows"]["blocks"],
                value["raw_rows"]["responses"],
                value["raw_rows"]["tools"],
                value["raw_rows"]["compactions"],
                value["raw_rows"]["breaks"],
                value["cost"]["refused_total"],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usd_formatting_is_display_only() {
        assert_eq!(usd(420_000), "0.420000");
        assert_eq!(usd(1), "0.000001");
        assert_eq!(usd(-2_500_000), "-2.500000");
    }

    #[test]
    fn parse_rejects_unknown_subcommand_and_dangling_flags() {
        assert!(parse(&["nonsense".to_string()]).is_err());
        assert!(parse(&["cost".to_string(), "--events".to_string()]).is_err());
        let o = parse(&["cache".to_string(), "--json".to_string()]).unwrap();
        assert_eq!(o.command, "cache");
        assert!(o.json);
    }

    fn switch_fixture() -> Vec<RawEvent> {
        parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"s2","model":"deepseek-chat","provider":"deepseek"}
{"v":1,"seq":1,"type":"request","session":"s2","turn":1,"attempt":1}
{"v":1,"seq":2,"type":"prompt_block","session":"s2","turn":1,"attempt":1,"index":0,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist1"}
{"v":1,"seq":3,"type":"response","session":"s2","turn":1,"attempt":1,"in_tokens":300,"out_tokens":50,"cache_read_tokens":0,"cache_write_tokens":1000,"rate_version":"ds-v1"}
{"v":1,"seq":4,"type":"model_switch","session":"s2","turn":2,"new":"deepseek-reasoner"}
{"v":1,"seq":5,"type":"request","session":"s2","turn":2,"attempt":1}
{"v":1,"seq":6,"type":"prompt_block","session":"s2","turn":2,"attempt":1,"index":0,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist1","model":"deepseek-reasoner"}
{"v":1,"seq":7,"type":"response","session":"s2","turn":2,"attempt":1,"in_tokens":300,"out_tokens":50,"cache_read_tokens":0,"cache_write_tokens":1000,"rate_version":"ds-v1","model":"deepseek-reasoner"}
"#,
        )
        .unwrap()
    }

    #[test]
    fn responses_carry_their_own_model_and_a_precise_refusal_label() {
        let events = switch_fixture();
        let store = StatsStore::open_in_memory().unwrap();
        let mut reg = RateRegistry::new();
        reg.insert(
            "deepseek",
            "deepseek-chat",
            telos_core::stats::rates::RateTable {
                version: "ds-v1".into(),
                currency: "USD".into(),
                input: 140_000,
                output: 280_000,
                reasoning: 280_000,
                cache_read: 14_000,
                cache_write: 140_000,
                tiers: vec![],
                effective_from: "2026-09-01".into(),
            },
        )
        .expect("the fixture table carries no negative price");
        let report = rebuild(&store, &events, &reg).unwrap();
        let opts = Options {
            command: "cost".into(),
            ..Default::default()
        };
        let value = build_report(&opts, &events, &store, &report).unwrap();
        let per = value["cost"]["per_response"].as_array().unwrap();
        assert_eq!(per[0]["model"], "deepseek-chat");
        assert_eq!(per[1]["model"], "deepseek-reasoner");
        assert_eq!(per[0]["cost_micro_usd"], 196);
        assert_eq!(per[1]["cost_micro_usd"], serde_json::Value::Null);
        assert_eq!(per[1]["refused"], "unknown_model");
        assert_eq!(value["cost"]["refused_unknown_model"], 1);
        assert_eq!(value["cost"]["refused_missing_rate_version"], 0);
    }

    #[test]
    fn partial_hit_rate_and_refused_break_are_labelled() {
        let events = parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"h","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"prompt_block","session":"h","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":2,"type":"prompt_block","session":"h","turn":1,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"write","block_id":"tools1"}
{"v":1,"seq":3,"type":"prompt_block","session":"h","turn":1,"attempt":1,"index":2,"kind":"history","bytes":10,"cache_status":"read","block_id":"h1"}
{"v":1,"seq":4,"type":"prompt_block","session":"h","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"read","block_id":"sys1"}
{"v":1,"seq":5,"type":"prompt_block","session":"h","turn":2,"attempt":1,"index":1,"kind":"tools","tokens":300,"bytes":30,"cache_status":"write","block_id":"tools2"}
{"v":1,"seq":6,"type":"prompt_block","session":"h","turn":2,"attempt":1,"index":2,"kind":"history","bytes":10,"cache_status":"write","block_id":"h2"}
"#,
        )
        .unwrap();
        let store = StatsStore::open_in_memory().unwrap();
        let report = rebuild(&store, &events, &RateRegistry::new()).unwrap();
        let opts = Options {
            command: "cache".into(),
            ..Default::default()
        };
        let value = build_report(&opts, &events, &store, &report).unwrap();
        assert_eq!(value["cache"]["unknown_blocks"], 2);
        assert_eq!(value["cache"]["hit_rate_partial"], true);
        assert_eq!(
            value["composition"][0]["cache_hit_rate"],
            serde_json::Value::Null,
            "a partial composition returns null, not a fabricated rate"
        );
        let b = &value["cache"]["breaks"][0];
        assert_eq!(b["refused"], "unknown_tokens");
        assert_eq!(b["changed_suffix_tokens"], serde_json::Value::Null);
        assert_eq!(b["cost_micro_usd"], serde_json::Value::Null);
        assert_eq!(
            b["provenance"],
            serde_json::Value::Null,
            "a refused break is not labelled counterfactual"
        );
    }

    /// One micro-USD per token, so a token count *is* the cost and the fixture
    /// states its own expected costs instead of a recomputed constant.
    fn unit_rate_registry() -> RateRegistry {
        let mut reg = RateRegistry::new();
        reg.insert(
            "p",
            "known",
            telos_core::stats::rates::RateTable {
                version: "v1".into(),
                currency: "USD".into(),
                input: 1_000_000,
                output: 1_000_000,
                reasoning: 1_000_000,
                cache_read: 1_000_000,
                cache_write: 1_000_000,
                tiers: vec![],
                effective_from: "2026-09-01".into(),
            },
        )
        .expect("the fixture table carries no negative price");
        reg
    }

    /// The quantile runs on the priced rows only, so a refusal moves `n` and
    /// every quantile with it: 1/1/1/10 priced plus one refused row gives
    /// p50 = 1, p90 = 10, mean = 3, and the total alone cannot show that. With
    /// no priced response every statistic is absent, not zero.
    #[test]
    fn the_cost_distribution_reports_tail_rows_and_an_absent_sample_refuses() {
        let priced_and_refused = parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"d","model":"known","provider":"p"}
{"v":1,"seq":1,"type":"request","session":"d","turn":1,"attempt":1}
{"v":1,"seq":2,"type":"response","session":"d","turn":1,"attempt":1,"in_tokens":1,"rate_version":"v1"}
{"v":1,"seq":3,"type":"request","session":"d","turn":2,"attempt":1}
{"v":1,"seq":4,"type":"response","session":"d","turn":2,"attempt":1,"in_tokens":1,"rate_version":"v1"}
{"v":1,"seq":5,"type":"request","session":"d","turn":3,"attempt":1}
{"v":1,"seq":6,"type":"response","session":"d","turn":3,"attempt":1,"in_tokens":1,"rate_version":"v1"}
{"v":1,"seq":7,"type":"request","session":"d","turn":4,"attempt":1}
{"v":1,"seq":8,"type":"response","session":"d","turn":4,"attempt":1,"in_tokens":10,"rate_version":"v1"}
{"v":1,"seq":9,"type":"request","session":"d","turn":5,"attempt":1,"model":"unknown"}
{"v":1,"seq":10,"type":"response","session":"d","turn":5,"attempt":1,"in_tokens":99,"rate_version":"v1","model":"unknown"}
"#,
        )
        .unwrap();
        let opts = Options {
            command: "cost".into(),
            ..Default::default()
        };
        let reg = unit_rate_registry();
        let store = StatsStore::open_in_memory().unwrap();
        let report = rebuild(&store, &priced_and_refused, &reg).unwrap();
        let value = build_report(&opts, &priced_and_refused, &store, &report).unwrap();
        let d = &value["cost"]["distribution_micro_usd"];
        assert_eq!(d["n"], 4, "the quantile saw the priced rows only");
        assert_eq!(d["n_refused"], 1, "the refusal is counted, never dropped");
        assert_eq!(
            d["n"].as_u64().unwrap() + d["n_refused"].as_u64().unwrap(),
            report.responses as u64,
            "n and n_refused partition the response rows"
        );
        assert_eq!(d["p50"], 1);
        assert_eq!(d["p90"], 10, "the tail row is visible, not averaged away");
        assert_eq!(d["max"], 10);
        assert_eq!(d["mean"], 3, "floor((1 + 1 + 1 + 10) / 4)");
        assert_ne!(
            d["mean"], d["p50"],
            "the mean must not read as the typical row"
        );

        // No priced response at all: every statistic is absent.
        let refused_only = parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"r","model":"unknown","provider":"p"}
{"v":1,"seq":1,"type":"request","session":"r","turn":1,"attempt":1}
{"v":1,"seq":2,"type":"response","session":"r","turn":1,"attempt":1,"in_tokens":99,"rate_version":"v1"}
"#,
        )
        .unwrap();
        let store = StatsStore::open_in_memory().unwrap();
        let report = rebuild(&store, &refused_only, &reg).unwrap();
        let value = build_report(&opts, &refused_only, &store, &report).unwrap();
        let d = &value["cost"]["distribution_micro_usd"];
        assert_eq!(d["n"], 0);
        assert_eq!(d["n_refused"], 1);
        for key in ["p50", "p90", "max", "mean"] {
            assert_eq!(
                d[key],
                serde_json::Value::Null,
                "an empty sample leaves {key} absent, never 0 and never omitted"
            );
        }
        assert_eq!(stat(&d["p50"]), "unknown");
    }
}
