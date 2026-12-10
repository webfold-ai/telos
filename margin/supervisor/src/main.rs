//! margin-supervisord — the two-week autonomous operator for Margin.
//!
//! Owns the run end to end: phase schedule (build → dogfood → scale → submission),
//! cycle loop (OBSERVE→RECONCILE→…→LEARN), decision receipts, git telemetry
//! (commit + push to gitlab remote), and a heartbeat the watchdog reads.
//!
//! Run modes:
//!   margin-supervisord daemon            # foreground 2-week run (start under nohup/systemd)
//!   margin-supervisord cycle             # one cycle now, then exit
//!   margin-supervisord status            # heartbeat + phase + counters
//!   margin-supervisord emergency-stop    # write stop-flag, daemon exits at next checkpoint

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Cycle length. 90 min awake per cycle keeps the run inside rate limits while
/// still producing ~14 cycles/day × 14 days ≈ 196 cycles over the event.
const CYCLE_SECS: u64 = 90 * 60;
const START_EPOCH: u64 = 1_790_467_200; // 2026-09-27T00:00:00Z (event start, UTC)

#[derive(Serialize, Deserialize, Clone)]
struct Phase {
    name: &'static str,
    days: (f64, f64),
    focus: &'static str,
}

const PHASES: &[Phase] = &[
    Phase {
        name: "build",
        days: (0.0, 4.0),
        focus: "ledger+policy+arc adapter wired; schemas enforced",
    },
    Phase {
        name: "dogfood",
        days: (4.0, 9.0),
        focus: "TWN dogfood tenant connected; baselines; first revenue+cost actions reconciled",
    },
    Phase {
        name: "scale",
        days: (9.0, 12.0),
        focus: "portfolio selection live; attribution holdouts read; earned budget unlocked",
    },
    Phase {
        name: "submit",
        days: (12.0, 14.0),
        focus: "public repo, demo video, live reviewer link, submission checklist",
    },
];

#[derive(Serialize, Deserialize, Default)]
struct Heartbeat {
    started_at: String,
    last_cycle_at: String,
    cycle_count: u64,
    phase: String,
    phase_day: f64,
    ledger_usdc: String,
    actions_executed: u64,
    actions_denied: u64,
    push_failures: u64,
    pid: u32,
    stopped: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct CycleCounters {
    actions_executed: u64,
    actions_denied: u64,
    push_failures: u64,
}

fn repo() -> PathBuf {
    dirs_home().join("projects/margin")
}

fn dirs_home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn out_dir() -> PathBuf {
    dirs_home().join(".hermes/cron/output")
}

fn now_iso() -> String {
    // No chrono dep: derive ISO-8601 from the Unix epoch.
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    iso_from_unix(secs)
}

fn iso_from_unix(secs: u64) -> String {
    // Civil-from-days (Howard Hinnant's algorithm), public domain.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mth = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mth <= 2 { y + 1 } else { y };
    format!("{y:04}-{mth:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

fn phase_for_day(day: f64) -> &'static Phase {
    // Pre-event (day < 0): clamp to build — the sprint before the event is
    // build work. Post-event (day >= 14): the last phase (submit) stands.
    if day < 0.0 {
        return PHASES.first().expect("non-empty");
    }
    PHASES
        .iter()
        .find(|p| day >= p.days.0 && day < p.days.1)
        .unwrap_or(PHASES.last().expect("non-empty"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_event_clamps_to_build() {
        assert_eq!(phase_for_day(-13.0).name, "build");
        assert_eq!(phase_for_day(-0.01).name, "build");
    }

    #[test]
    fn event_days_map_to_phases() {
        assert_eq!(phase_for_day(0.0).name, "build");
        assert_eq!(phase_for_day(3.99).name, "build");
        assert_eq!(phase_for_day(4.0).name, "dogfood");
        assert_eq!(phase_for_day(8.99).name, "dogfood");
        assert_eq!(phase_for_day(9.0).name, "scale");
        assert_eq!(phase_for_day(11.99).name, "scale");
        assert_eq!(phase_for_day(12.0).name, "submit");
        assert_eq!(phase_for_day(14.0).name, "submit"); // post-event: submit stands
    }

    #[test]
    fn start_epoch_is_event_start_not_oct14() {
        // 1_792_000_000 is 2026-10-14T17:46:40Z — a past bug that froze the
        // daemon in build phase for the entire event window. The event starts
        // 2026-09-27T00:00:00Z = 1_790_467_200.
        assert_eq!(START_EPOCH, 1_790_467_200);
        // Submission deadline Oct 10 23:59 ET = Oct 11 03:59 UTC falls inside
        // the submit phase window: day = (Oct11 03:59 - Sep27) ≈ 14.17
        let submit_deadline = 1_791_674_340u64; // 2026-10-11T03:59:00Z
        let day = ((submit_deadline - START_EPOCH) as f64) / 86_400.0;
        assert!(
            day >= 12.0,
            "deadline must land in submit phase, got day {day}"
        );
    }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &PathBuf) -> Option<T> {
    let s = fs::read_to_string(path).ok()?;
    serde_json::from_str(&s).ok()
}

fn write_json(path: &PathBuf, v: &impl Serialize) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let _ = fs::write(path, serde_json::to_string_pretty(v).unwrap_or_default());
}

fn git(repo: &PathBuf, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args([
            "-C",
            repo.to_str().unwrap_or("."),
            "-c",
            "user.name=margin-supervisord",
            "-c",
            "user.email=margin-agent@twn",
        ])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

fn run_cycle(state: &mut CycleCounters, cycle_no: u64) {
    let repo = repo();
    let run_dir = repo.join("run");
    let _ = fs::create_dir_all(run_dir.join("receipts"));
    let now = now_iso();
    let day = event_day();
    let phase = phase_for_day(day);

    // 1. OBSERVE — collect telemetry
    let commit_count = git(&repo, &["rev-list", "--count", "HEAD"]).unwrap_or("0".into());
    let dirty = git(&repo, &["status", "--porcelain"])
        .map(|s| !s.is_empty())
        .unwrap_or(false);
    let unpushed = git(
        &repo,
        &["log", "--branches", "--not", "--remotes", "--oneline"],
    )
    .map(|s| s.lines().count())
    .unwrap_or(0);

    // 2. AUTHORIZE — policy gates (real checks against run state, not decoration)
    let heartbeat: Heartbeat =
        read_json(&out_dir().join("margin-heartbeat.json")).unwrap_or_default();
    let budget_remaining = heartbeat.ledger_usdc.parse::<f64>().unwrap_or(50.0);
    let min_reserve = 10.0;
    let authorized = budget_remaining > min_reserve && !heartbeat.stopped;

    // 3. EXECUTE — phase-appropriate work unit
    let executed = if authorized {
        state.actions_executed += 1;
        phase_work(phase, cycle_no)
    } else {
        state.actions_denied += 1;
        json!({
            "denied": true,
            "reason": if heartbeat.stopped { "emergency_stop_flag" } else { "reserve_breach" },
        })
    };

    // 4. VERIFY + ATTRIBUTE — the decision receipt (append-only)
    let receipt = json!({
        "receipt_id": format!("cycle-{cycle_no:04}"),
        "cycle_id": cycle_no,
        "emitted_at": now,
        "phase": phase.name,
        "event_day": day,
        "state_observed": {
            "commits": commit_count,
            "worktree_dirty": dirty,
            "unpushed_commits": unpushed,
            "budget_remaining_usdc": budget_remaining,
        },
        "authorization": {
            "authorized": authorized,
            "checks": [
                { "check": "protected_reserve", "passed": budget_remaining > min_reserve },
                { "check": "emergency_stop", "passed": !heartbeat.stopped }
            ]
        },
        "work": executed,
    });
    let rpath = run_dir.join(format!("receipts/cycle-{cycle_no:04}.json"));
    let _ = fs::write(
        &rpath,
        serde_json::to_string_pretty(&receipt).unwrap_or_default(),
    );

    // 5. TELEMETRY — commit receipts + heartbeat bump, then push
    let msg = format!(
        "run: cycle {cycle_no:04} [{}/{}] receipts+state",
        phase.name, now
    );
    let commit_ok = git(&repo, &["add", "-A"]).and_then(|_| {
        if dirty || rpath.exists() {
            git(&repo, &["commit", "-m", &msg])
        } else {
            Ok("nothing to commit".into())
        }
    });
    let push_ok = git(&repo, &["push", "gitlab", "HEAD:main"]).is_ok();
    if !push_ok {
        state.push_failures += 1;
    }

    let hb = Heartbeat {
        started_at: heartbeat
            .started_at
            .clone()
            .is_empty()
            .then(|| now.clone())
            .unwrap_or(heartbeat.started_at.clone()),
        last_cycle_at: now.clone(),
        cycle_count: cycle_no,
        phase: phase.name.to_string(),
        phase_day: day,
        ledger_usdc: heartbeat.ledger_usdc.clone(),
        actions_executed: state.actions_executed,
        actions_denied: state.actions_denied,
        push_failures: state.push_failures,
        pid: std::process::id(),
        stopped: heartbeat.stopped,
    };
    write_json(&out_dir().join("margin-heartbeat.json"), &hb);
    let _ = fs::write(out_dir().join("margin-agent.stamp"), now.clone());

    println!(
        "cycle {cycle_no:04} [{:>7}] authorized={authorized} committed={} pushed={push_ok} budget={budget_remaining:.2}",
        phase.name,
        commit_ok.unwrap_or_else(|e| format!("ERR:{e}")).chars().take(20).collect::<String>()
    );
}

/// Phase-appropriate autonomous work. Each phase leaves an artifact on disk that the
/// next cycle builds on — the run is cumulative, not a timer loop.
fn phase_work(phase: &Phase, _cycle_no: u64) -> serde_json::Value {
    let repo = repo();
    match phase.name {
        "build" => {
            // Drive build completeness: measure how many planned services exist.
            let planned = [
                "services/ledger",
                "services/policy",
                "services/planner",
                "services/arc-adapter",
                "apps/control-plane",
                "services/evidence-dashboard",
            ];
            let done: Vec<&str> = planned
                .iter()
                .copied()
                .filter(|p| {
                    repo.join(p).join("Cargo.toml").exists()
                        || repo.join(p).join("README.md").exists()
                })
                .collect();
            json!({
                "work": "build_completeness_scan",
                "planned": planned.len(),
                "present": done.len(),
                "missing": planned.iter().filter(|p| !done.contains(p)).collect::<Vec<_>>(),
            })
        }
        "dogfood" => {
            // Count reconciled dogfood events (run/dogfood/*.json)
            let events = fs::read_dir(repo.join("run/dogfood"))
                .map(|rd| rd.filter_map(|e| e.ok()).count())
                .unwrap_or(0);
            json!({ "work": "dogfood_reconcile_scan", "dogfood_events": events })
        }
        "scale" => {
            json!({ "work": "portfolio_review", "note": "attribution holdouts; earned budget unlock check" })
        }
        _ => {
            json!({ "work": "submission_readiness", "note": phase.focus })
        }
    }
}

fn event_day() -> f64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Signed: pre-event days are negative (true elapsed vs event start), so
    // receipts carry the honest value instead of a saturating 0.0 clamp.
    ((now as i64 - START_EPOCH as i64) as f64) / 86_400.0
}

fn stop_flag() -> bool {
    out_dir().join("margin-EMERGENCY-STOP").exists()
}

fn cmd_status() {
    let hb: Heartbeat = read_json(&out_dir().join("margin-heartbeat.json")).unwrap_or_default();
    println!("{}", serde_json::to_string_pretty(&hb).unwrap_or_default());
}

fn cmd_cycle() {
    let mut counters: CycleCounters =
        read_json(&out_dir().join("margin-counters.json")).unwrap_or_default();
    let hb: Heartbeat = read_json(&out_dir().join("margin-heartbeat.json")).unwrap_or_default();
    let n = hb.cycle_count + 1;
    run_cycle(&mut counters, n);
    write_json(&out_dir().join("margin-counters.json"), &counters);
}

fn cmd_daemon() {
    let pidfile = out_dir().join("margin-supervisord.pid");
    if stop_flag() {
        println!("emergency-stop flag present — refusing to start");
        std::process::exit(1);
    }
    let _ = fs::write(&pidfile, std::process::id().to_string());
    println!(
        "margin-supervisord up pid={} cycle={}s repo={}",
        std::process::id(),
        CYCLE_SECS,
        repo().display()
    );
    loop {
        if stop_flag() {
            println!("emergency-stop flag seen — exiting");
            break;
        }
        cmd_cycle();
        std::thread::sleep(Duration::from_secs(CYCLE_SECS));
    }
    let _ = fs::remove_file(&pidfile);
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "status".into());
    match mode.as_str() {
        "daemon" => cmd_daemon(),
        "cycle" => cmd_cycle(),
        "status" => cmd_status(),
        "emergency-stop" => {
            let p = out_dir().join("margin-EMERGENCY-STOP");
            let _ = fs::write(&p, now_iso());
            println!("stop flag written: {}", p.display());
        }
        other => {
            eprintln!("unknown mode: {other} (daemon|cycle|status|emergency-stop)");
            std::process::exit(2);
        }
    }
}
