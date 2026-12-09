use anyhow::{bail, Context, Result};
use serde_json::json;
use std::path::PathBuf;

pub const CACHE_GUARD_THRESHOLD_PERCENT: f64 = 90.0;
pub const CACHE_GUARD_TAIL: usize = 4;
const SYSTEM: &[u8] = b"You are intent, a workspace coding agent. Use the provided tools to complete the task in the working directory. The stable prefix is frozen: system prompt, tool schemas and standing instructions never change bytes within a session.";
const INSTRUCTIONS: &[u8] = b"AGENTS.md: run cargo fmt and clippy before every commit.\n";
const TOOL_NAMES: [&str; 8] = [
    "read", "edit", "grep", "bash", "patch", "hash", "glob", "list",
];

#[derive(Clone, Debug)]
struct PairMeasurement {
    request: usize,
    shared_bytes: usize,
    hit_percent: f64,
}

fn tool_specs(names: &[&str]) -> Result<Vec<u8>> {
    let specs = names
        .iter()
        .map(|name| {
            json!({
                "name": name,
                "description": format!("{name} tool"),
                "parameters": {"type": "object", "properties": {"arg": {"type": "string"}}}
            })
        })
        .collect::<Vec<_>>();
    serde_json::to_vec(&specs).context("serialize cache-guard tool schemas")
}

fn request_bytes(turn: usize, shuffled: bool) -> Result<Vec<u8>> {
    let mut names = TOOL_NAMES;
    if shuffled {
        // A deterministic rotation changes the first tool on every request,
        // reproducing the non-canonical registration-order prefix break.
        let offset = turn % names.len();
        names.rotate_left(offset);
    } else {
        names.sort_unstable();
    }
    let tools = tool_specs(&names)?;
    let mut request = Vec::with_capacity(SYSTEM.len() + tools.len() + 192 + turn * 8);
    request.extend_from_slice(b"SYSTEM\x1f");
    request.extend_from_slice(SYSTEM);
    request.extend_from_slice(b"\x1fTOOLS\x1f");
    request.extend_from_slice(&tools);
    request.extend_from_slice(b"\x1fINSTRUCTIONS\x1f");
    request.extend_from_slice(INSTRUCTIONS);
    request.extend_from_slice(b"\x1fHISTORY\x1f");
    for previous in 0..turn {
        request.extend_from_slice(format!("<turn {previous}>").as_bytes());
    }
    request.extend_from_slice(b"\x1fUSER\x1f");
    request.extend_from_slice(format!("task step {turn}").as_bytes());
    Ok(request)
}

fn shared_prefix_len(left: &[u8], right: &[u8]) -> usize {
    left.iter().zip(right).take_while(|(a, b)| a == b).count()
}

fn measure(requests: &[Vec<u8>], tail: usize) -> Vec<PairMeasurement> {
    let mut measured = Vec::with_capacity(requests.len().saturating_sub(1));
    for index in 1..requests.len() {
        let previous = &requests[index - 1];
        let shared_bytes = shared_prefix_len(previous, &requests[index]);
        let hit_percent = if previous.is_empty() {
            0.0
        } else {
            shared_bytes as f64 / previous.len() as f64 * 100.0
        };
        measured.push(PairMeasurement {
            request: index,
            shared_bytes,
            hit_percent,
        });
    }
    if tail == 0 {
        measured
    } else {
        measured.split_off(measured.len().saturating_sub(tail))
    }
}

fn evaluate(shuffled: bool, request_count: usize, tail: usize) -> Result<Vec<PairMeasurement>> {
    let mut requests = Vec::with_capacity(request_count);
    for turn in 0..request_count {
        requests.push(request_bytes(turn, shuffled)?);
    }
    let measured = measure(&requests, tail);
    if measured.is_empty() {
        bail!("cache guard: no consecutive requests to compare");
    }
    let average = measured.iter().map(|item| item.hit_percent).sum::<f64>() / measured.len() as f64;
    if average < CACHE_GUARD_THRESHOLD_PERCENT {
        bail!(
            "cache guard [{}]: tail-average hit {:.1}% < {:.1}% bound (prefix bytes drifted)",
            if shuffled {
                "control(rotation)"
            } else {
                "canonical"
            },
            average,
            CACHE_GUARD_THRESHOLD_PERCENT
        );
    }
    Ok(measured)
}

/// Run the deterministic byte-prefix cache fixture for the supplied root.
///
/// This is an offline fixture measurement of canonical request construction;
/// it makes no claim about a production provider or hardware cache.
pub fn check(_root: &std::path::Path) -> Vec<String> {
    match evaluate(false, 8, CACHE_GUARD_TAIL) {
        Ok(_) => Vec::new(),
        Err(error) => vec![format!("cache guard: {error:#}")],
    }
}

/// CLI entry point. `--control shuffle` applies a deterministic tool-order
/// mutation and must fail the pre-registered tail-average threshold.
pub fn run(args: &[String]) -> Result<()> {
    let mut root = None::<PathBuf>;
    let mut control = false;
    let mut requests = 8usize;
    let mut tail = CACHE_GUARD_TAIL;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => {
                index += 1;
                root = Some(PathBuf::from(
                    args.get(index).context("--root requires a path")?,
                ));
            }
            "--control" => {
                index += 1;
                match args.get(index).map(String::as_str) {
                    Some("none") => control = false,
                    Some("shuffle") => control = true,
                    Some(other) => bail!("unknown cache-guard control `{other}`"),
                    None => bail!("--control requires none or shuffle"),
                }
            }
            "--requests" => {
                index += 1;
                requests = args
                    .get(index)
                    .context("--requests requires an integer")?
                    .parse()
                    .context("--requests must be an integer")?;
            }
            "--tail" => {
                index += 1;
                tail = args
                    .get(index)
                    .context("--tail requires an integer")?
                    .parse()
                    .context("--tail must be an integer")?;
            }
            "--print-threshold" => {
                println!("{CACHE_GUARD_THRESHOLD_PERCENT:.1}");
                return Ok(());
            }
            option => bail!("unknown cache-guard option `{option}`"),
        }
        index += 1;
    }
    let _root = root.context("cache-guard requires explicit --root DIR")?;
    let measurements = evaluate(control, requests, tail)?;
    for item in &measurements {
        let marker = if item.hit_percent >= CACHE_GUARD_THRESHOLD_PERCENT {
            "ok "
        } else {
            "BREAK"
        };
        println!(
            "  {marker} request {}: shared={}B hit={:.1}%",
            item.request, item.shared_bytes, item.hit_percent
        );
    }
    let average = measurements
        .iter()
        .map(|item| item.hit_percent)
        .sum::<f64>()
        / measurements.len() as f64;
    println!(
        "ok   cache guard [{}]: tail-average hit {:.1}% >= {:.1}% bound over {} pairs",
        if control {
            "control(rotation)"
        } else {
            "canonical"
        },
        average,
        CACHE_GUARD_THRESHOLD_PERCENT,
        measurements.len()
    );
    Ok(())
}
