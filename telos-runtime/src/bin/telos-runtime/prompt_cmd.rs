//! `telos-runtime prompt inspect` — the assembled prompt, block by block.
//!
//! ```text
//! telos-runtime prompt inspect --events FILE [--work DIR] [--turn N | --all]
//!                      [--check] [--json]
//! ```
//!
//! `telos-runtime stats prompt` prints composition sums; this prints the blocks
//! themselves: index, kind, bytes, token count with its provenance, cache
//! status, the record's own content hash (`block_id`) and `prefix_hash`, and the
//! source the bytes came from.
//!
//! Two hashes, kept apart:
//!
//! - `record.block_id` — what the log holds, i.e. what the provider was sent.
//! - `source.live_block_id` — the same hash recomputed now from the live source,
//!   through the same function the emitter used
//!   ([`telos_core::cache::block_id`], `sha256(kind || 0x1f || bytes)`).
//!
//! The live side is resolved through the same `pub` entry points the loop calls:
//! [`telos_agent::prompt::instructions::discover_instructions`] (the `AGENTS.md`
//! precedence order in `host.rs:776`), [`telos_agent::host::default_tool_specs`]
//! and `MemoryStore::project` + [`telos_agent::memory::memory_block_bytes`]
//! (`host.rs:826`). A source that resolves now but does not match the record
//! means the source moved after the session, and `--check` exits non-zero on
//! that. A block with no file source (`history`, `tool_result`) reports
//! `source: null` rather than a guess.
//!
//! Two limits, named so a reader does not read more into a match:
//!
//! - A `system` block of zero bytes means the session ran with no system prompt,
//!   so the loop pushed no system message at all
//!   (`telos-agent/src/model_loop.rs:427`): the projection emits the
//!   block either way. Such a block is printed with `empty: true`.
//! - The live `tools` hash covers the native registry only. A session that bound
//!   MCP servers carries a longer array, so a mismatch there may be a
//!   declaration rather than an edit; the note on that row says so.
//!
//! Composition grouping is the one walk `telos-runtime stats prompt` uses
//! ([`stats_cmd::compositions`]); there is no second grouping here.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use telos_agent::memory::memory_block_bytes;
use telos_agent::types::{exit, Toolset};
use telos_core::cache::{block_id as cache_block_id, BlockKind as CacheKind};
use telos_core::stats::prefix::{Block, BlockKind, Composition};
use serde_json::{json, Value};

/// Parse and dispatch `telos-runtime prompt`. Returns a process exit code.
pub fn run(args: &[String]) -> i32 {
    match prompt_run(args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("telos-runtime: {e:#}");
            exit::FAILURE
        }
    }
}

#[derive(Default)]
struct Options {
    events: Option<PathBuf>,
    work: Option<PathBuf>,
    turn: Option<u64>,
    all: bool,
    check: bool,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut opts = Options::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--all" => opts.all = true,
            "--check" => opts.check = true,
            "--json" => opts.json = true,
            "--events" | "--work" | "--turn" => {
                let Some(value) = args.get(i + 1) else {
                    return Err(format!("missing value for {arg}"));
                };
                if value.starts_with("--") {
                    return Err(format!("missing value for {arg}"));
                }
                match arg {
                    "--events" => opts.events = Some(PathBuf::from(value)),
                    "--work" => opts.work = Some(PathBuf::from(value)),
                    _ => {
                        opts.turn =
                            Some(value.parse::<u64>().map_err(|_| {
                                format!("--turn wants a turn number, got {value:?}")
                            })?)
                    }
                }
                i += 2;
                continue;
            }
            other if other.starts_with('-') => return Err(format!("unknown argument {other}")),
            other => return Err(format!("unexpected argument {other:?}")),
        }
        i += 1;
    }
    if opts.all && opts.turn.is_some() {
        return Err("--all and --turn are exclusive".into());
    }
    Ok(opts)
}

/// One live source: where its bytes come from and the hash they hash to now.
struct Source {
    /// The assembly site, named as the loop names it.
    origin: &'static str,
    /// The file the bytes were read from, when there is one.
    path: Option<String>,
    /// `sha256(kind || 0x1f || bytes)` over the live bytes.
    block_id: String,
    bytes: u64,
    /// A limit on what a match proves, printed on the row.
    note: Option<String>,
}

/// The four stable-first blocks the loop assembles (`projection.rs:106-140`).
struct Live {
    system: Option<Source>,
    tools: Option<Source>,
    instructions: Option<Source>,
    memory: Option<Source>,
}

fn source(origin: &'static str, path: Option<PathBuf>, kind: CacheKind, bytes: &[u8]) -> Source {
    Source {
        origin,
        path: path.map(|p| p.display().to_string()),
        block_id: cache_block_id(kind, bytes),
        bytes: bytes.len() as u64,
        note: None,
    }
}

/// Resolve every stable-first source from the live tree, through the same entry
/// points `SessionHost` uses. A source that cannot be resolved stays `None` and
/// the row reports the record's own numbers with no live comparison.
fn resolve(work: &Path, toolset: Option<Toolset>) -> Live {
    let home = std::env::var_os("HOME").map(PathBuf::from);

    let system = {
        // The live source is the ASSEMBLER, not a copy of its text: a copy here
        // would compare the record against bytes the model no longer receives.
        let live_prompt = telos_agent::prompt::system_prompt(work);
        let stable = telos_agent::prompt::StablePrefix::new(
            &live_prompt,
            &[] as &[telos_agent::types::ToolSpec],
        );
        let mut s = source(
            "run_config.system_prompt (crates/intent-cli/src/drive.rs)",
            None,
            CacheKind::System,
            stable.system_prompt().as_bytes(),
        );
        s.note = Some(
            "this crate's default prompt; a session on another route (the TUI sets None) \
             does not send it"
                .into(),
        );
        Some(s)
    };

    let tools = toolset.map(|set| {
        let specs = telos_agent::host::default_tool_specs(set);
        let stable = telos_agent::prompt::StablePrefix::new("", &specs);
        let mut s = source(
            "toolset registry (telos_agent::host::default_tool_specs)",
            None,
            CacheKind::Tools,
            stable.tools_canonical_bytes(),
        );
        s.note = Some(
            "native registry only; a session that bound MCP servers sent a longer array".into(),
        );
        s
    });

    let instructions =
        telos_agent::prompt::instructions::discover_instructions(work, home.as_deref()).map(
            |(path, bytes)| {
                source(
                    "discover_instructions (telos-agent/src/prompt/instructions.rs)",
                    Some(path),
                    CacheKind::Instructions,
                    &bytes,
                )
            },
        );

    let memory = {
        let store = telos_core::memory::MemoryStore::project(work);
        let path = store.path().to_path_buf();
        match store.load() {
            // `host.rs:826`: an unreadable store is unknown, and an empty one is
            // no block at all, so neither becomes a zero-byte memory block.
            Ok(records) if !records.is_empty() => {
                let bytes = memory_block_bytes(&records);
                Some(source(
                    "memory store (telos_core::memory::MemoryStore::project)",
                    Some(path),
                    CacheKind::Memory,
                    &bytes,
                ))
            }
            _ => None,
        }
    };

    Live {
        system,
        tools,
        instructions,
        memory,
    }
}

impl Live {
    fn for_kind(&self, kind: BlockKind) -> Option<&Source> {
        match kind {
            BlockKind::System => self.system.as_ref(),
            BlockKind::Tools => self.tools.as_ref(),
            BlockKind::Instructions => self.instructions.as_ref(),
            BlockKind::Memory => self.memory.as_ref(),
            _ => None,
        }
    }
}

/// The `session_started` toolset, so the tools block is resolved against the
/// profile the session actually ran. `None` when the log names none: an unknown
/// toolset is not resolved as `coding`.
fn log_toolset(events: &[telos_core::stats::raw::RawEvent]) -> Option<Toolset> {
    events
        .iter()
        .find(|e| e.kind == "session_started")
        .and_then(|e| e.value.get("toolset").and_then(Value::as_str))
        .and_then(|name| match name {
            "coding" => Some(Toolset::Coding),
            "companion" => Some(Toolset::Companion),
            _ => None,
        })
}

fn source_json(record: &Block, live: Option<&Source>) -> Value {
    match live {
        None => json!(null),
        Some(s) => {
            let mut out = json!({
                "origin": s.origin,
                "path": s.path,
                "live_block_id": s.block_id,
                "live_bytes": s.bytes,
                "matches_record": s.block_id == record.block_id,
            });
            if let Some(note) = &s.note {
                out["note"] = json!(note);
            }
            out
        }
    }
}

fn block_json(block: &Block, live: Option<&Source>) -> Value {
    let resolved = live.is_some();
    let matches = live.map(|s| s.block_id == block.block_id);
    json!({
        "index": block.index,
        "kind": block.kind.as_str(),
        "bytes": block.bytes,
        "tokens": block.tokens,
        "tokens_source": block.tokens_source.as_str(),
        "cache_status": block.cache_status.as_str(),
        "record_block_id": block.block_id,
        "prefix_hash": block.prefix_hash,
        // A block the record holds but cannot compare: no file source, or a
        // source that is not resolvable now.
        "source_resolved": resolved,
        "empty": block.bytes == 0,
        "source": source_json(block, live),
        "matches": matches,
    })
}

fn composition_json(comp: &Composition, live: &Live) -> Value {
    let blocks: Vec<Value> = comp
        .blocks
        .iter()
        .map(|b| block_json(b, live.for_kind(b.kind)))
        .collect();
    let compared: Vec<&Value> = blocks
        .iter()
        .filter(|b| b["matches"].is_boolean())
        .collect();
    let mismatches = compared
        .iter()
        .filter(|b| b["matches"] == json!(false))
        .count();
    json!({
        "session": comp.session,
        "turn": comp.turn,
        "attempt": comp.attempt,
        "request_hash": telos_core::stats::prefix::prefix_hash_at(&comp.block_ids(), comp.blocks.len().saturating_sub(1)),
        "blocks": blocks,
        "blocks_compared_to_live_sources": compared.len(),
        "mismatches": mismatches,
        "sum_tokens": comp.sum_tokens(),
        "has_missing_tokens": comp.has_missing(),
        "provenance": comp.provenance().as_str(),
    })
}

fn print_human(report: &Value) {
    let head = &report["report"];
    println!(
        "prompt: {} events={} work={} toolset={}",
        report["command"],
        head["events"],
        head["work"],
        head["toolset"].as_str().unwrap_or("unrecorded")
    );
    for comp in head["compositions"].as_array().into_iter().flatten() {
        println!(
            "\nturn {} attempt {} session {} blocks={} compared={} mismatches={} tokens={} ({})",
            comp["turn"],
            comp["attempt"],
            comp["session"],
            comp["blocks"].as_array().map(Vec::len).unwrap_or(0),
            comp["blocks_compared_to_live_sources"],
            comp["mismatches"],
            comp["sum_tokens"],
            comp["provenance"]
        );
        for b in comp["blocks"].as_array().into_iter().flatten() {
            let source = &b["source"];
            let origin = if source.is_null() {
                "(no file source)".to_string()
            } else {
                match source["path"].as_str() {
                    Some(path) => format!("{} [{path}]", source["origin"].as_str().unwrap_or("")),
                    None => source["origin"].as_str().unwrap_or("").to_string(),
                }
            };
            let verdict = match b["matches"].as_bool() {
                Some(true) => "live=match".to_string(),
                Some(false) => format!(
                    "live=DIFFERS record={} live={}",
                    short(&b["record_block_id"]),
                    short(&source["live_block_id"])
                ),
                None => "live=unresolved".to_string(),
            };
            println!(
                "  [{:>2}] {:<12} bytes={:<6} tokens={:<5} {} {:<10} {verdict}\n        source: {origin}",
                b["index"],
                b["kind"].as_str().unwrap_or(""),
                b["bytes"],
                b["tokens"],
                b["tokens_source"].as_str().unwrap_or(""),
                b["cache_status"].as_str().unwrap_or(""),
            );
            if b["empty"] == json!(true) {
                println!("        empty: the record holds 0 bytes for this block");
            }
            if let Some(note) = source["note"].as_str() {
                println!("        note: {note}");
            }
        }
    }
    if let Some(note) = report["notes"].as_array() {
        for n in note {
            println!("\nnote: {n}");
        }
    }
}

/// The first and last 12 hex digits, so a diff over two reports is readable.
fn short(v: &Value) -> String {
    v.as_str()
        .map(|s| {
            if s.len() > 24 {
                format!("{}..{}", &s[..12], &s[s.len() - 6..])
            } else {
                s.to_string()
            }
        })
        .unwrap_or_else(|| "?".into())
}

fn prompt_run(args: &[String]) -> Result<i32> {
    let mut args = args;
    match args.first().map(String::as_str) {
        Some("inspect") => {}
        Some(other) => {
            eprintln!("telos-runtime prompt: unknown subcommand {other:?} (inspect)");
            return Ok(exit::USAGE);
        }
        None => {
            eprintln!("telos-runtime prompt inspect --events FILE [--work DIR] [--turn N | --all] [--check] [--json]");
            return Ok(exit::USAGE);
        }
    }
    args = &args[1..];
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
    if !events_path.is_file() {
        eprintln!("telos-runtime: no event log at {}", events_path.display());
        return Ok(exit::USAGE);
    }
    let text = std::fs::read_to_string(&events_path)
        .with_context(|| format!("read {}", events_path.display()))?;
    let events = telos_core::stats::raw::parse_jsonl(&text).context("parse raw events")?;

    // The one composition walk, shared with `telos-runtime stats prompt`.
    let all = crate::stats_cmd::compositions(&events);
    if all.is_empty() {
        eprintln!(
            "telos-runtime: no prompt_block rows in {}: no request was recorded as sent",
            events_path.display()
        );
        return Ok(exit::FAILURE);
    }
    let selected: Vec<Composition> = match (opts.all, opts.turn) {
        (true, _) => all.clone(),
        (false, Some(turn)) => {
            let kept: Vec<Composition> = all.iter().filter(|c| c.turn == turn).cloned().collect();
            if kept.is_empty() {
                eprintln!("telos-runtime: no composition for turn {turn}");
                return Ok(exit::USAGE);
            }
            kept
        }
        (false, None) => vec![all.last().cloned().expect("non-empty")],
    };

    let work = opts.work.clone().unwrap_or_else(|| PathBuf::from("."));
    let toolset = log_toolset(&events);
    let live = resolve(&work, toolset);
    let compositions: Vec<Value> = selected
        .iter()
        .map(|c| composition_json(c, &live))
        .collect();
    let mismatches: usize = compositions
        .iter()
        .map(|c| c["mismatches"].as_u64().unwrap_or(0) as usize)
        .sum();

    let report = json!({
        "command": "prompt inspect",
        "report": {
            "events": events.len(),
            "work": work.display().to_string(),
            "toolset": toolset.map(|t| format!("{t:?}")),
            "selected": match (opts.all, opts.turn) {
                (true, _) => "all".to_string(),
                (false, Some(t)) => format!("turn {t}"),
                (false, None) => "last".to_string(),
            },
            "compositions": compositions,
        },
        "notes": [
            "record_block_id is the log's own content hash; live_block_id is the same hash \
             recomputed now from the source on disk. A DIFFERS line means the source moved \
             after the session, not that the record is wrong.",
            "An empty block is one the record holds with 0 bytes: the loop pushes a system \
             message only when config.system_prompt is Some (telos-agent/src/model_loop.rs:427).",
            "A history or tool_result block has no file source; its hash is the record's only identity.",
        ],
        "mismatches": mismatches,
    });

    if opts.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_human(&report);
    }
    if opts.check && mismatches > 0 {
        eprintln!("telos-runtime: {mismatches} block(s) differ from their live source");
        return Ok(exit::FAILURE);
    }
    Ok(exit::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_core::stats::raw::RawEvent;

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(label: &str) -> TempDir {
        let id = std::process::id();
        let p = std::env::temp_dir().join(format!("intent-prompt-{label}-{id}"));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("create tempdir");
        TempDir(p)
    }

    /// A log whose instructions block is the exact bytes of `work/AGENTS.md`,
    /// hashed the way the emitter hashes them.
    fn log_with_instructions(agents: &[u8]) -> Vec<RawEvent> {
        let id = cache_block_id(CacheKind::Instructions, agents);
        let text = format!(
            r#"{{"v":1,"seq":0,"type":"session_started","session":"s","model":"mock/recorded","toolset":"coding"}}
{{"v":1,"seq":1,"type":"request","session":"s","turn":0,"attempt":1}}
{{"v":1,"seq":2,"type":"prompt_block","session":"s","turn":0,"attempt":1,"index":0,"kind":"system","tokens":0,"bytes":0,"source":"estimated","cache_status":"write","block_id":"{sys}"}}
{{"v":1,"seq":3,"type":"prompt_block","session":"s","turn":0,"attempt":1,"index":1,"kind":"instructions","tokens":40,"bytes":{bytes},"source":"estimated","cache_status":"write","block_id":"{id}"}}
{{"v":1,"seq":4,"type":"prompt_block","session":"s","turn":0,"attempt":1,"index":2,"kind":"history","tokens":7,"bytes":12,"source":"estimated","cache_status":"write","block_id":"hist"}}
"#,
            sys = cache_block_id(CacheKind::System, b""),
            bytes = agents.len(),
            id = id,
        );
        telos_core::stats::raw::parse_jsonl(&text).expect("fixture parses")
    }

    #[test]
    fn every_block_reports_its_source_and_hashes() {
        let temp = temp_dir("sources");
        let work = temp.0.join("work");
        std::fs::create_dir_all(&work).expect("work");
        std::fs::write(work.join("AGENTS.md"), b"work agents").expect("write");
        let events = log_with_instructions(b"work agents");
        let comps = crate::stats_cmd::compositions(&events);
        assert_eq!(comps.len(), 1);
        let live = resolve(&work, Some(Toolset::Coding));
        let json = composition_json(&comps[0], &live);

        assert_eq!(json["blocks"].as_array().map(Vec::len), Some(3));
        let blocks = json["blocks"].as_array().expect("blocks");
        // The system block is empty in the record and this crate's default
        // prompt is not what the session sent, so the row must say so.
        assert_eq!(blocks[0]["empty"], json!(true));
        assert_eq!(blocks[0]["matches"], json!(false));
        // The instructions block resolves to the file and matches its hash.
        assert_eq!(
            blocks[1]["source"]["path"],
            json!(work.join("AGENTS.md").display().to_string())
        );
        assert_eq!(
            blocks[1]["source"]["live_block_id"],
            blocks[1]["record_block_id"]
        );
        assert_eq!(blocks[1]["matches"], json!(true));
        // A history block has no file source and is not compared.
        assert_eq!(blocks[2]["source"], Value::Null);
        assert_eq!(blocks[2]["matches"], Value::Null);
        assert_eq!(json["blocks_compared_to_live_sources"], 2);
        assert_eq!(json["mismatches"], 1);
    }

    /// The control: move the source after the session and the comparison reddens.
    #[test]
    fn a_changed_source_file_reddens_the_comparison() {
        let temp = temp_dir("changed");
        let work = temp.0.join("work");
        std::fs::create_dir_all(&work).expect("work");
        let path = work.join("AGENTS.md");
        std::fs::write(&path, b"work agents").expect("write");
        let events = log_with_instructions(b"work agents");
        let comps = crate::stats_cmd::compositions(&events);

        let green = resolve(&work, Some(Toolset::Coding));
        let before = composition_json(&comps[0], &green);
        assert_eq!(before["blocks"][1]["matches"], json!(true));
        // The fixture's system block is empty and this crate's default prompt is
        // not what it sent, so one mismatch is already on the board.
        let base = before["mismatches"].as_u64().expect("counted");
        assert_eq!(base, 1);

        std::fs::write(&path, b"work agents, edited").expect("rewrite");
        let red = resolve(&work, Some(Toolset::Coding));
        let after = composition_json(&comps[0], &red);
        assert_eq!(after["blocks"][1]["matches"], json!(false));
        assert_eq!(
            after["mismatches"].as_u64().expect("counted"),
            base + 1,
            "moving the source adds exactly its own mismatch"
        );
        assert_ne!(
            after["blocks"][1]["source"]["live_block_id"],
            after["blocks"][1]["record_block_id"]
        );
    }

    #[test]
    fn removing_the_source_leaves_the_comparison_unresolved() {
        let temp = temp_dir("removed");
        let work = temp.0.join("work");
        std::fs::create_dir_all(&work).expect("work");
        std::fs::write(work.join("AGENTS.md"), b"work agents").expect("write");
        let events = log_with_instructions(b"work agents");
        let comps = crate::stats_cmd::compositions(&events);
        std::fs::remove_file(work.join("AGENTS.md")).expect("remove");

        let live = resolve(&work, Some(Toolset::Coding));
        assert!(live.instructions.is_none(), "no file, no live source");
        let json = composition_json(&comps[0], &live);
        assert_eq!(json["blocks"][1]["source"], Value::Null);
        assert_eq!(json["blocks"][1]["source_resolved"], json!(false));
        assert_eq!(
            json["blocks"][1]["record_block_id"],
            cache_block_id(CacheKind::Instructions, b"work agents"),
            "the record's own hash is still printed"
        );
    }

    #[test]
    fn toolset_is_read_from_the_log_and_an_unknown_one_is_not_resolved() {
        let events = log_with_instructions(b"x");
        assert_eq!(log_toolset(&events), Some(Toolset::Coding));
        let unnamed: Vec<RawEvent> = telos_core::stats::raw::parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"s","model":"mock/recorded","toolset":"future"}
"#,
        )
        .expect("parses");
        assert_eq!(log_toolset(&unnamed), None, "unknown ≠ coding");
    }

    #[test]
    fn parse_rejects_unknown_flags_and_exclusive_selectors() {
        assert!(parse(&["--mdoe".to_string()]).is_err());
        assert!(parse(&["--events".to_string()]).is_err());
        assert!(parse(&["--turn".to_string()]).is_err());
        assert!(parse(&["--turn".to_string(), "zero".to_string()]).is_err());
        assert!(parse(&["extra".to_string()]).is_err());
        assert!(parse(&["--all".to_string(), "--turn".to_string(), "2".to_string()]).is_err());
        let o = parse(&[
            "--all".to_string(),
            "--json".to_string(),
            "--check".to_string(),
        ])
        .unwrap();
        assert!(o.all && o.json && o.check);
        // A value flag consumes its value and no more: the flag after it is
        // still read.
        let o = parse(&[
            "--work".to_string(),
            "/tmp".to_string(),
            "--json".to_string(),
            "--turn".to_string(),
            "7".to_string(),
        ])
        .unwrap();
        assert_eq!(o.work, Some(PathBuf::from("/tmp")));
        assert_eq!(o.turn, Some(7));
        assert!(o.json);
        assert!(!o.all);
    }
}
