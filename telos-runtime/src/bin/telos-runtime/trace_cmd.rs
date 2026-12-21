//! `telos-runtime trace` — loop visibility over the raw event log (W27 T2).
//!
//! ```text
//! telos-runtime trace coverage [--events FILE] [--json]
//! telos-runtime trace show     [--events FILE]
//! telos-runtime trace watch    [--events FILE] [--follow]
//! telos-runtime trace export   [--events FILE] --format <atif|atif-events> [--out FILE]
//!                              [--trace-id ID] [--span-id ID] [--parent-span-id ID]
//!                              [--agent-name NAME] [--agent-version VER]
//! ```
//!
//! `coverage` pairs every generic `outcome` `Started` with its `Finished` and
//! reports the fraction. A dropped `Finished` MUST appear as a named gap: an
//! unpaired row is never silently rounded up to 100% (`docs/DIAGNOSTICS.md` §4,
//! loop pairing).
//!
//! `show` renders a finished run for review: per-turn steps, tool calls and
//! their outcomes, errors, and totals. `watch` follows the same log live,
//! printing one line per event and waiting for the file to appear — so the
//! monitor can be started before the run. Both are readers: neither writes to
//! the log (`docs/ARCHITECTURE.md`: the surface is display-only).

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::{json, Value};
use telos_agent::atif_v2::{events_to_atif_consolidated, events_to_atif_events, AtifExportOptions};
use telos_agent::orchestrate::visibility::{coverage, CoverageGapReason, CoverageReport};
use telos_agent::types::{exit, AgentError};

/// Parse and dispatch `telos-runtime trace`. Returns a process exit code.
pub fn run(args: &[String]) -> i32 {
    match trace_run(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            exit::FAILURE
        }
    }
}

#[derive(Default)]
struct Options {
    command: String,
    events: Option<PathBuf>,
    json: bool,
    follow: bool,
    format: Option<String>,
    out: Option<PathBuf>,
    trace_id: Option<String>,
    span_id: Option<String>,
    parent_span_id: Option<String>,
    agent_name: Option<String>,
    agent_version: Option<String>,
}

fn next_flag_value<'a>(args: &'a [String], i: usize, flag: &str) -> Result<&'a str, String> {
    let Some(value) = args.get(i + 1) else {
        return Err(format!("missing value for {flag}"));
    };
    if value.starts_with("--") {
        return Err(format!("missing value for {flag}"));
    }
    Ok(value.as_str())
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut opts = Options {
        command: "coverage".into(),
        ..Default::default()
    };
    let mut i = 0;
    if let Some(first) = args.first() {
        if !first.starts_with('-') {
            opts.command = first.clone();
            i = 1;
        }
    }
    while i < args.len() {
        match args[i].as_str() {
            "--json" => {
                opts.json = true;
                i += 1;
            }
            "--follow" => {
                opts.follow = true;
                i += 1;
            }
            "--events" => {
                opts.events = Some(PathBuf::from(next_flag_value(args, i, "--events")?));
                i += 2;
            }
            "--format" => {
                opts.format = Some(next_flag_value(args, i, "--format")?.to_string());
                i += 2;
            }
            "--out" => {
                opts.out = Some(PathBuf::from(next_flag_value(args, i, "--out")?));
                i += 2;
            }
            "--trace-id" => {
                opts.trace_id = Some(next_flag_value(args, i, "--trace-id")?.to_string());
                i += 2;
            }
            "--span-id" => {
                opts.span_id = Some(next_flag_value(args, i, "--span-id")?.to_string());
                i += 2;
            }
            "--parent-span-id" => {
                opts.parent_span_id =
                    Some(next_flag_value(args, i, "--parent-span-id")?.to_string());
                i += 2;
            }
            "--agent-name" => {
                opts.agent_name = Some(next_flag_value(args, i, "--agent-name")?.to_string());
                i += 2;
            }
            "--agent-version" => {
                opts.agent_version = Some(next_flag_value(args, i, "--agent-version")?.to_string());
                i += 2;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let has_export_flags = opts.format.is_some()
        || opts.out.is_some()
        || opts.trace_id.is_some()
        || opts.span_id.is_some()
        || opts.parent_span_id.is_some()
        || opts.agent_name.is_some()
        || opts.agent_version.is_some();
    match opts.command.as_str() {
        "coverage" | "show" | "watch" => {
            if has_export_flags {
                return Err(format!(
                    "export flags are only valid with `trace export`, not `trace {}`",
                    opts.command
                ));
            }
            Ok(opts)
        }
        "export" => {
            if opts.json || opts.follow {
                return Err("--json and --follow are not valid with `trace export`".into());
            }
            match opts.format.as_deref() {
                Some("atif" | "atif-events") => {}
                Some(other) => {
                    return Err(format!(
                        "unknown --format {other:?} (expected atif or atif-events)"
                    ))
                }
                None => return Err("missing required --format (atif or atif-events)".into()),
            }
            if let Some(id) = &opts.trace_id {
                telos_agent::atif_v2::validate_trace_id(id).map_err(|e| e.to_string())?;
            }
            if let Some(id) = &opts.span_id {
                telos_agent::atif_v2::validate_span_id(id).map_err(|e| e.to_string())?;
            }
            if let Some(id) = &opts.parent_span_id {
                telos_agent::atif_v2::validate_span_id(id).map_err(|e| e.to_string())?;
            }
            if let Some(name) = &opts.agent_name {
                if name.trim().is_empty() {
                    return Err("--agent-name must not be empty".into());
                }
            }
            if let Some(version) = &opts.agent_version {
                if version.trim().is_empty() {
                    return Err("--agent-version must not be empty".into());
                }
            }
            Ok(opts)
        }
        other => Err(format!(
            "unknown trace subcommand {other:?} (coverage, show, watch, export)"
        )),
    }
}

fn trace_run(args: &[String]) -> Result<i32> {
    let opts = match parse(args) {
        Ok(o) => o,
        Err(message) => {
            eprintln!("telos-runtime: {message}");
            return Ok(exit::USAGE);
        }
    };
    let events_path = opts
        .events
        .clone()
        .unwrap_or_else(|| PathBuf::from("events.jsonl"));
    if opts.command == "watch" {
        // `watch` tolerates a log that does not exist yet: it is normally
        // started before the run it monitors.
        return watch(&events_path, opts.follow);
    }
    if !events_path.is_file() {
        eprintln!("telos-runtime: no event log at {}", events_path.display());
        return Ok(exit::USAGE);
    }
    if opts.command == "show" {
        return show(&events_path);
    }
    if opts.command == "export" {
        return export_trace(&events_path, &opts);
    }
    let replayed = telos_agent::eventlog::replay(&events_path)
        .with_context(|| format!("replay {}", events_path.display()))?;
    let report = coverage(&replayed.events);
    if opts.json {
        println!("{}", to_json(&report));
    } else {
        println!("{}", to_text(&report));
    }
    // A named gap is a failed check: non-zero exit so a caller cannot mistake a
    // silent 100% for a complete run.
    Ok(if report.is_complete() {
        exit::OK
    } else {
        exit::FAILURE
    })
}

fn to_json(report: &CoverageReport) -> String {
    let gaps: Vec<serde_json::Value> = report
        .gaps
        .iter()
        .map(|g| {
            json!({
                "subject": g.subject,
                "reason": match g.reason {
                    CoverageGapReason::MissingFinished => "missing_finished",
                    CoverageGapReason::UnmatchedFinished => "unmatched_finished",
                },
            })
        })
        .collect();
    // `coverage` is null when there is nothing to pair — unknown, not 100%.
    let coverage = report.coverage().map(serde_json::Value::from);
    json!({
        "coverage": coverage,
        "started": report.started,
        "finished": report.finished,
        "paired": report.paired,
        "gaps": gaps,
    })
    .to_string()
}

fn to_text(report: &CoverageReport) -> String {
    let coverage = match report.coverage() {
        Some(c) => format!("{:.1}%", c * 100.0),
        None => "unknown".to_string(),
    };
    let mut out = format!(
        "coverage: {coverage} ({}/{} started paired, {} finished)\n",
        report.paired, report.started, report.finished
    );
    for gap in &report.gaps {
        let reason = match gap.reason {
            CoverageGapReason::MissingFinished => "missing finished",
            CoverageGapReason::UnmatchedFinished => "unmatched finished",
        };
        out.push_str(&format!("  gap: {} [{reason}]\n", gap.subject));
    }
    out.trim_end().to_string()
}

// ── `show` / `watch`: read a run for review, or follow it live ───────────────

fn str_of(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn num_of(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

fn input_text(e: &Value) -> String {
    e.get("input")
        .and_then(|i| i.get("text"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

fn compact(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

fn unknown_u64(v: Option<u64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "unknown".into())
}

/// One compact line for the live monitor. `None` for events that are detail
/// rather than progress (clock anchors, prompt blocks, per-call `actual` rows),
/// so the monitor stays readable on a long run.
fn watch_line(e: &Value) -> Option<String> {
    let seq = num_of(e, "seq").unwrap_or(0);
    let turn = num_of(e, "turn").unwrap_or(0);
    let line = match e.get("type").and_then(Value::as_str)? {
        "session_started" => format!(
            "session {}  model={}  approval={}  toolset={}",
            str_of(e, "session_id"),
            str_of(e, "model"),
            str_of(e, "approval"),
            str_of(e, "toolset"),
        ),
        "provenance_logged" => format!("credential {}", str_of(e, "source")),
        "turn_started" => format!(
            "turn {turn}  input: {}",
            truncate(&one_line(&input_text(e)), 160)
        ),
        "request" => format!(
            "turn {turn}  request  {}  prompt_tokens={}",
            str_of(e, "model"),
            unknown_u64(num_of(e, "prompt_tokens")),
        ),
        "response" => format!(
            "turn {turn}  response  in={} out={} cache_read={}  finish={}",
            unknown_u64(num_of(e, "in_tokens")),
            unknown_u64(num_of(e, "out_tokens")),
            unknown_u64(num_of(e, "cache_read_tokens")),
            str_of(e, "finish_reason"),
        ),
        "assistant_message" => format!(
            "turn {turn}  say: {}",
            truncate(&one_line(&str_of(e, "content")), 200)
        ),
        "tool_call_requested" => format!(
            "turn {turn}  tool  {}({})",
            str_of(e, "name"),
            truncate(&compact(&e["args"]), 120),
        ),
        "tool_result_appended" => {
            let ok = e.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let detail = if ok {
                truncate(&one_line(&str_of(e, "output")), 120)
            } else {
                truncate(&one_line(&str_of(e, "error")), 200)
            };
            format!(
                "turn {turn}  → {}  {detail}",
                if ok { "ok" } else { "FAILED" }
            )
        }
        "error_raised" => format!(
            "turn {turn}  ERROR {}: {}",
            str_of(e, "code"),
            truncate(&one_line(&str_of(e, "message")), 300),
        ),
        "approval_denied" => format!(
            "turn {turn}  APPROVAL DENIED  {}",
            truncate(&compact(e), 160)
        ),
        "model_switch" => format!("turn {turn}  MODEL SWITCH  {}", truncate(&compact(e), 160)),
        "turn_finished" => format!("turn {turn}  finished  reason={}", str_of(e, "reason")),
        "session_finished" => format!(
            "session_finished  outcome={}  turns={}",
            str_of(e, "outcome"),
            unknown_u64(num_of(e, "turns")),
        ),
        _ => return None,
    };
    Some(format!("[{seq:>5}] {line}"))
}

/// Render a finished run for review: turns, per-step request/response, tool
/// calls and outcomes, errors, and totals.
fn render(events: &[Value]) -> String {
    let mut out = String::new();
    let mut turn_started_us: Option<u64> = None;
    let (mut tool_calls, mut tool_failures, mut errors) = (0u64, 0u64, 0u64);
    let (mut in_tok, mut out_tok, mut cache_read) = (0u64, 0u64, 0u64);
    let (mut in_known, mut out_known, mut cache_known) = (true, true, true);
    let mut outcome = String::from("unknown");

    for e in events {
        match e.get("type").and_then(Value::as_str).unwrap_or("") {
            "session_started" => out.push_str(&format!(
                "session {}  model={}  approval={}  toolset={}\n",
                str_of(e, "session_id"),
                str_of(e, "model"),
                str_of(e, "approval"),
                str_of(e, "toolset"),
            )),
            "provenance_logged" => out.push_str(&format!("credential {}\n", str_of(e, "source"))),
            "turn_started" => {
                turn_started_us = num_of(e, "mono_us");
                out.push_str(&format!(
                    "\nturn {}  input: {}\n",
                    num_of(e, "turn").unwrap_or(0),
                    truncate(&one_line(&input_text(e)), 160),
                ));
            }
            "request" => out.push_str(&format!(
                "  request    {}  prompt_tokens={}\n",
                str_of(e, "model"),
                unknown_u64(num_of(e, "prompt_tokens")),
            )),
            "response" => {
                let (i, o, c) = (
                    num_of(e, "in_tokens"),
                    num_of(e, "out_tokens"),
                    num_of(e, "cache_read_tokens"),
                );
                // Partial usage is kept field by field: a counter the provider
                // did not report is marked `unknown`, never summed as zero
                // (`docs/TRUST.md` #15).
                match i {
                    Some(v) => in_tok += v,
                    None => in_known = false,
                }
                match o {
                    Some(v) => out_tok += v,
                    None => out_known = false,
                }
                match c {
                    Some(v) => cache_read += v,
                    None => cache_known = false,
                }
                out.push_str(&format!(
                    "  response   in={} out={} cache_read={}  finish={}  source={}\n",
                    unknown_u64(i),
                    unknown_u64(o),
                    unknown_u64(c),
                    str_of(e, "finish_reason"),
                    str_of(e, "source"),
                ));
            }
            "assistant_message" => out.push_str(&format!(
                "  say        {}\n",
                truncate(&one_line(&str_of(e, "content")), 200)
            )),
            "tool_call_requested" => {
                tool_calls += 1;
                out.push_str(&format!(
                    "  tool       {}({})\n",
                    str_of(e, "name"),
                    truncate(&compact(&e["args"]), 120),
                ));
            }
            "tool_result_appended" => {
                let ok = e.get("ok").and_then(Value::as_bool).unwrap_or(false);
                if !ok {
                    tool_failures += 1;
                }
                let detail = if ok {
                    truncate(&one_line(&str_of(e, "output")), 120)
                } else {
                    truncate(&one_line(&str_of(e, "error")), 200)
                };
                out.push_str(&format!(
                    "             → {}  {detail}\n",
                    if ok { "ok" } else { "FAILED" }
                ));
            }
            "error_raised" => {
                errors += 1;
                out.push_str(&format!(
                    "  ERROR      {}: {}\n",
                    str_of(e, "code"),
                    truncate(&one_line(&str_of(e, "message")), 300),
                ));
            }
            "turn_finished" => {
                let dur = match (turn_started_us, num_of(e, "mono_us")) {
                    (Some(a), Some(b)) if b >= a => {
                        format!("  {:.3} s", (b - a) as f64 / 1_000_000.0)
                    }
                    _ => String::new(),
                };
                out.push_str(&format!(
                    "  finished   reason={}{dur}\n",
                    str_of(e, "reason")
                ));
            }
            "session_finished" => outcome = str_of(e, "outcome"),
            _ => {}
        }
    }
    out.push_str(&format!(
        "\ntotals  tool_calls={tool_calls}  tool_failures={tool_failures}  errors={errors}\n"
    ));
    let counter = |known: bool, v: u64| {
        if known {
            v.to_string()
        } else {
            "unknown".to_string()
        }
    };
    out.push_str(&format!(
        "tokens  in={} out={} cache_read={}\n",
        counter(in_known, in_tok),
        counter(out_known, out_tok),
        counter(cache_known, cache_read),
    ));
    out.push_str("cost    unknown (no rate table loaded for this run)\n");
    out.push_str(&format!("outcome {outcome}\n"));
    out
}

fn show(events_path: &Path) -> Result<i32> {
    let text = std::fs::read_to_string(events_path)
        .with_context(|| format!("read {}", events_path.display()))?;
    let events: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();
    print!("{}", render(&events));
    Ok(exit::OK)
}

/// Follow the log live. Tolerates a file that does not exist yet (start the
/// monitor first), and a torn trailing line (only complete `\n`-terminated
/// records are parsed). Stops when the run records `session_finished` unless
/// `--follow` keeps it waiting for another.
fn watch(events_path: &Path, follow: bool) -> Result<i32> {
    let mut offset: u64 = 0;
    let mut pending: Vec<u8> = Vec::new();
    let mut announced = false;
    let mut finished = false;
    loop {
        if !events_path.is_file() {
            std::thread::sleep(Duration::from_millis(120));
            continue;
        }
        if !announced {
            eprintln!("telos-runtime: watching {}", events_path.display());
            announced = true;
        }
        let mut file = std::fs::File::open(events_path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut chunk = Vec::new();
        file.read_to_end(&mut chunk)?;
        offset += chunk.len() as u64;
        pending.extend_from_slice(&chunk);
        while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(record) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if let Some(rendered) = watch_line(&record) {
                println!("{rendered}");
            }
            if record.get("type").and_then(Value::as_str) == Some("session_finished") {
                finished = true;
            }
        }
        if finished && !follow {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Ok(exit::OK)
}

fn write_atomic_0600(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "trace".to_string());
    let tmp = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = match opts.open(&tmp) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(&tmp);
            opts.open(&tmp)
                .with_context(|| format!("create temp {}", tmp.display()))?
        }
        Err(e) => return Err(e).with_context(|| format!("create temp {}", tmp.display())),
    };
    let write_res = (|| -> Result<()> {
        file.write_all(bytes)
            .with_context(|| format!("write {}", tmp.display()))?;
        file.sync_all()
            .with_context(|| format!("sync {}", tmp.display()))?;
        drop(file);
        std::fs::rename(&tmp, path)
            .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))
    })();
    if write_res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_res
}

fn export_trace(events_path: &Path, opts: &Options) -> Result<i32> {
    let replayed = telos_agent::eventlog::replay(events_path)
        .with_context(|| format!("replay {}", events_path.display()))?;
    let export_opts = AtifExportOptions {
        agent_name: opts.agent_name.clone(),
        agent_version: opts.agent_version.clone(),
        trace_id: opts.trace_id.clone(),
        span_id: opts.span_id.clone(),
        parent_span_id: opts.parent_span_id.clone(),
        redactor: None,
        chain_head: telos_agent::eventlog::read_chain(events_path),
        create_time: None,
    };
    let result = match opts.format.as_deref() {
        Some("atif") => events_to_atif_consolidated(&replayed.events, &export_opts),
        Some("atif-events") => events_to_atif_events(&replayed.events, &export_opts),
        _ => {
            eprintln!("telos-runtime: missing or unknown --format");
            return Ok(exit::USAGE);
        }
    };
    let rendered = match result {
        Ok(s) => s,
        Err(AgentError::Usage(msg)) => {
            eprintln!("telos-runtime: {msg}");
            return Ok(exit::USAGE);
        }
        Err(e) => return Err(anyhow::anyhow!("{e}")),
    };
    if let Some(out_path) = &opts.out {
        write_atomic_0600(out_path, rendered.as_bytes())?;
    } else {
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(rendered.as_bytes())
            .context("write ATIF output to stdout")?;
        stdout.flush().context("flush stdout")?;
    }
    Ok(exit::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_agent::orchestrate::visibility::coverage;

    fn outcome(subject: &str, phase: telos_agent::types::OutcomePhase, seq: u64) -> String {
        serde_json::json!({
            "v": 1,
            "seq": seq,
            "type": "outcome",
            "subject": subject,
            "phase": phase,
        })
        .to_string()
    }

    fn parse_events(lines: &[String]) -> Vec<telos_agent::types::Event> {
        lines
            .iter()
            .map(|l| serde_json::from_str(l).expect("event"))
            .collect()
    }

    #[test]
    fn a_clean_run_is_one_hundred_percent() {
        let events = parse_events(&[
            outcome("turn:s:0", telos_agent::types::OutcomePhase::Started, 0),
            outcome("turn:s:0", telos_agent::types::OutcomePhase::Finished, 1),
        ]);
        let report = coverage(&events);
        assert_eq!(report.coverage(), Some(1.0));
        assert!(report.is_complete());
        assert!(to_json(&report).contains("\"coverage\":1.0"));
    }

    #[test]
    fn a_seeded_gap_is_named_and_not_silent() {
        let events = parse_events(&[
            outcome("turn:s:0", telos_agent::types::OutcomePhase::Started, 0),
            outcome("turn:s:0", telos_agent::types::OutcomePhase::Finished, 1),
            outcome("turn:s:1", telos_agent::types::OutcomePhase::Started, 2),
        ]);
        let report = coverage(&events);
        assert_eq!(report.coverage(), Some(0.5));
        assert!(!report.is_complete());
        let json = to_json(&report);
        assert!(json.contains("\"subject\":\"turn:s:1\""), "{json}");
        assert!(json.contains("\"reason\":\"missing_finished\""), "{json}");
        assert!(to_text(&report).contains("gap: turn:s:1 [missing finished]"));
    }

    #[test]
    fn show_renders_steps_tools_and_totals() {
        let events: Vec<Value> = [
            json!({"seq":0,"type":"session_started","session_id":"s1","model":"deepseek/deepseek-chat","approval":"sovereign","toolset":"coding"}),
            json!({"seq":1,"type":"turn_started","turn":0,"mono_us":100,"input":{"kind":"user","text":"do it"}}),
            json!({"seq":2,"type":"request","turn":0,"model":"deepseek-chat","prompt_tokens":10}),
            json!({"seq":3,"type":"response","turn":0,"in_tokens":5,"out_tokens":2,"cache_read_tokens":7,"finish_reason":"tool_calls","source":"provider_reported"}),
            json!({"seq":4,"type":"tool_call_requested","turn":0,"name":"read","args":{"paths":["a.txt"]}}),
            json!({"seq":5,"type":"tool_result_appended","turn":0,"ok":true,"output":"hi\n"}),
            json!({"seq":6,"type":"tool_result_appended","turn":0,"ok":false,"error":"boom"}),
            json!({"seq":7,"type":"error_raised","turn":0,"code":"http_500","message":"nope"}),
            json!({"seq":8,"type":"turn_finished","turn":0,"mono_us":3_100_000,"reason":"complete"}),
            json!({"seq":9,"type":"session_finished","turns":1,"outcome":"complete"}),
        ]
        .into_iter()
        .collect();
        let text = render(&events);
        assert!(text.contains("session s1"), "{text}");
        assert!(text.contains("tool       read("), "{text}");
        assert!(text.contains("→ FAILED"), "{text}");
        assert!(text.contains("ERROR      http_500"), "{text}");
        assert!(
            text.contains("tool_calls=1  tool_failures=1  errors=1"),
            "{text}"
        );
        assert!(text.contains("tokens  in=5 out=2 cache_read=7"), "{text}");
        assert!(text.contains("outcome complete"), "{text}");
    }

    /// Unknown usage is never rendered as a zero (`docs/TRUST.md` #15): the
    /// counters the provider did report are kept, the rest are marked unknown.
    #[test]
    fn a_response_without_usage_is_unknown_not_zero() {
        let events = vec![json!({
            "seq":0,"type":"response","turn":0,"in_tokens":5,"out_tokens":2
        })];
        let text = render(&events);
        assert!(
            text.contains("tokens  in=5 out=2 cache_read=unknown"),
            "{text}"
        );
        assert!(!text.contains("cache_read=0"), "{text}");
    }

    #[test]
    fn watch_line_skips_detail_and_names_failures() {
        assert!(watch_line(&json!({"type":"prompt_block","seq":1})).is_none());
        let l = watch_line(&json!({
            "type":"tool_result_appended","seq":2,"turn":0,"ok":false,"error":"denied"
        }))
        .expect("a failure is progress");
        assert!(l.contains("FAILED"), "{l}");
    }

    fn svec(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parse_export_validates_format_and_otel_ids() {
        let ok = parse(&svec(&[
            "export",
            "--events",
            "events.jsonl",
            "--format",
            "atif",
            "--trace-id",
            "0123456789abcdef0123456789abcdef",
            "--span-id",
            "0123456789abcdef",
            "--agent-name",
            "telos",
        ]))
        .expect("valid export args");
        assert_eq!(ok.command, "export");
        assert_eq!(ok.format.as_deref(), Some("atif"));

        assert!(parse(&svec(&["export"])).is_err());
        assert!(parse(&svec(&["export", "--format", "bogus"])).is_err());
        assert!(parse(&svec(&[
            "export",
            "--format",
            "atif-events",
            "--trace-id",
            "not-hex"
        ]))
        .is_err());
        assert!(parse(&svec(&[
            "export",
            "--format",
            "atif",
            "--span-id",
            "0000000000000000"
        ]))
        .is_err());
        assert!(parse(&svec(&["export", "--format", "atif", "--json"])).is_err());
        assert!(parse(&svec(&["coverage", "--format", "atif"])).is_err());
        assert_eq!(
            parse(&svec(&["coverage", "--json"])).unwrap().command,
            "coverage"
        );
        assert_eq!(parse(&svec(&["show"])).unwrap().command, "show");
    }
}
