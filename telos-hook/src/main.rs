use std::io::Write;
use std::path::Path;

use telos_hook::harness;

/// The trailer's field names. One place, so the hook and any reader agree.
pub const SESSION_FIELD: &str = "Session-Id";
pub const AGENT_FIELD: &str = "Agent";

/// The session that produced this commit, as (id, runtime name).
///
/// The lookup is a parameter so the rule is testable without racing the process environment.
pub fn session_from(env: impl Fn(&str) -> Option<String>) -> Option<(String, &'static str)> {
    const SOURCES: &[(&str, &str)] = &[
        ("TELOS_SESSION_ID", "telos"),
        ("PI_SESSION_ID", "pi"),
        ("CLAUDE_SESSION_ID", "claude-code"),
        ("CODEX_SESSION_ID", "codex"),
    ];
    for (var, runtime) in SOURCES {
        if let Some(id) = env(var) {
            let id = id.trim();
            if !id.is_empty() {
                return Some((id.to_string(), runtime));
            }
        }
    }
    None
}

/// The message with the trailer appended, or unchanged when it already names this session.
///
/// Trailing whitespace is normalised to exactly one blank line before the trailer, so a message that
/// ends in newlines does not grow a wider gap each time it is amended.
pub fn with_trailer(message: &str, session_id: &str, runtime: &str) -> String {
    let session_id = session_id.trim();
    if session_id.is_empty() {
        // No session id is not a trailer with an empty value; it is no trailer.
        return message.to_string();
    }
    let body = message.trim_end();
    if body.is_empty() {
        // An empty message is refused by git itself; do not invent one.
        return message.to_string();
    }
    let already = body
        .lines()
        .any(|line| line.trim() == format!("{SESSION_FIELD}: {session_id}"));
    if already {
        return message.to_string();
    }
    format!("{body}\n\n{SESSION_FIELD}: {session_id}\n{AGENT_FIELD}: {runtime}\n")
}

/// Apply the trailer to the file in place. Errors are returned, never printed, so the caller decides
/// the policy (which is: warn and exit 0).
fn apply_to_file(path: &Path, session_id: &str, runtime: &str) -> std::io::Result<bool> {
    let original = std::fs::read_to_string(path)?;
    let updated = with_trailer(&original, session_id, runtime);
    if updated == original {
        return Ok(false);
    }
    // Write beside the file and rename, so a failed write cannot truncate a commit message.
    let tmp = path.with_extension("telos-hook-tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(updated.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

/// What a session has spent and how much room is left, in the units the model actually spends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContextState {
    /// Tokens the harness reports in the prompt right now, when it reported them.
    pub used_tokens: Option<u64>,
    /// The model's context window.
    pub window_tokens: u64,
    /// Tool calls made so far this session, and the input tokens they have cost in total.
    ///
    /// Together these are the model's own strike rate, which is the only honest way to turn "tokens
    /// left" into "work left": a session that averages 2.5k tokens a call has four times the room of
    /// one averaging 10k.
    pub tool_calls: u64,
    pub spent_tokens: u64,
    /// Compactions this session has already survived. Each one is proof the session continues.
    pub compactions: u64,
}

/// The line the agent reads, rendered in Rust so every runtime gets the same words.
///
/// The defect this exists for, measured 2026-11-26: with the harness's default compaction reserve,
/// pi drives a session to 98.4% of the window before compacting, and after a compaction the agent
/// still believed it had "one or two tool calls" left - so it stopped working, cut scope, and
/// reported conclusions it had not measured. Telling it a percentage is not enough. It has to be
/// told the room in the unit it spends (tool calls), and told plainly that running out is not a
/// state this session can reach.
pub fn render_context_line(state: &ContextState) -> String {
    let mut out = String::new();
    match state.used_tokens {
        Some(used) if used > 0 => {
            let used = used.min(state.window_tokens);
            let room = state.window_tokens - used;
            let pct = 100.0 * used as f64 / state.window_tokens as f64;
            out.push_str(&format!(
                "CONTEXT (measured now): {used} of {} tokens used ({pct:.1}%). {room} tokens of room left.\n",
                state.window_tokens
            ));
            if let Some(per_call) = state.spent_tokens.checked_div(state.tool_calls) {
                let per_call = per_call.max(1);
                let calls_left = room / per_call;
                out.push_str(&format!(
                    "That is about {calls_left} more tool calls at this session's own rate of {per_call} tokens per call ({} calls so far).\n",
                    state.tool_calls
                ));
            }
        }
        _ => {
            out.push_str(&format!(
                "CONTEXT (measured now): the harness has not reported a token count yet, so treat the window as {} tokens of room.\n",
                state.window_tokens
            ));
        }
    }
    out.push_str(
        "Compaction is automatic: when the window fills, older history is summarised and the session CONTINUES with the summary. You cannot run out of context mid-task, and you are never one or two calls from being cut off - so \"the goal does not fit in this window\" is not a true statement about your situation. Do not shorten the work, cut scope, or report a conclusion you have not measured in order to finish sooner; if the task needs more room, the session gets more room.\n",
    );
    if state.compactions > 0 {
        out.push_str(&format!(
            "Compactions survived so far: {} - each one is the session continuing, not ending.\n",
            state.compactions
        ));
    }
    out
}

/// The fraction of the window at which a compaction is due.
///
/// The defect this replaces, measured 2026-11-26: pi's JS rule was
/// `tokens > window - reserveTokens` with a 16,384 reserve on a 1,000,000-token window, i.e. a
/// compaction at **98.4%** - so an agent spent its life at the edge and said, correctly, "context is
/// essentially exhausted, one or two tool calls left". The threshold was never a policy, it was a
/// leftover constant. This is the policy version: compact at 70% of the window, which leaves 30% of
/// running room and means no agent ever sees the wall.
///
/// telos owns the ladder itself (`telos-agent/src/prompt/compaction.rs`: the cheapest-first ladder,
/// the circuit breaker, the boundary hash chain). That module deliberately does not choose
/// thresholds - "the caller supplies tokens_before/target from a pinned instrument" - so the
/// threshold lives here, once, instead of in a coding agent's JavaScript.
pub const COMPACT_AT_FRACTION: f64 = 0.70;

/// [`COMPACT_AT_FRACTION`] in per-mille, the unit the shared formula takes.
const COMPACT_AT_PERMILLE: u32 = 700;

/// The headroom a compaction must leave, at minimum, in absolute tokens.
///
/// A fraction alone starves small windows: 30% of a 32k window is 9,600 tokens, which is two turns.
pub const MIN_HEADROOM_TOKENS: u64 = 32_000;

/// Whether a compaction is due, and the tokens at which it becomes due.
pub fn compaction_due(used_tokens: u64, window_tokens: u64) -> (bool, u64) {
    let threshold = compaction_threshold_for(window_tokens);
    (used_tokens >= threshold, threshold)
}

/// The token count at which a compaction is due in a window of `window_tokens`: the host policy here (70% of the
/// window, at least [`MIN_HEADROOM_TOKENS`] left, never more headroom than half the window) as one
/// [`telos_window::Policy`] through the one formula.
pub fn compaction_threshold_for(window_tokens: u64) -> u64 {
    let window = window_tokens.max(1);
    // Never demand more headroom than the window can give.
    let headroom = MIN_HEADROOM_TOKENS.min(window / 2);
    telos_window::Policy::new(COMPACT_AT_PERMILLE, 0, headroom).threshold(window)
}

/// The operating rules, as one block.
///
/// These were prose inside the Pi extension, which meant the same words could drift from what
/// Claude Code and Codex were told - and they were the last logic left in TypeScript after the
/// context line moved here. The text lives in Rust now and the extension pastes back stdout.
pub const RULES: &str = r#"
== PEREGRINE/TELOS HARNESS: OPERATING RULES (enforced at every tool call by peregrine-governance) ==
1. GOAL: your work is bound to ONE Operately task (space, goal, milestone). Read its definition
   of done once, then work the steps against it. New information never changes the goal unless
   the owner or your coordinator says so: note it, finish the step, re-plan against the same DoD.
2. LOOP: PLAN against the DoD -> EXECUTE one step -> VERIFY that step -> REPLAN, or DONE.
   VERIFY means checking the step you just executed against what it was supposed to prove.
   It does not mean re-running a check whose input has not changed: if the artifact is
   unchanged since you verified it, that result stands. Cite it. Do not recompute it and
   do not report it again as new.
3. DONE means worker_done carrying: the PR/MR URL or commit sha, the Operately task id,
   and the evidence this work actually needs — a test count for code, a rendered artefact
   and its measured properties for a document, a number for a measurement. The DoD decides
   which. Do not carry a checklist into a task that does not ask for it, and do not invent
   a number to fill a slot.
4. FINISHED OR BLOCKED: report it and stop. A completed task with nothing changed since the
   last report is reported as "state: unchanged since <sha>", carrying the evidence already
   recorded. That is a result, not idleness. Do not pull another task, and do not re-run
   checks to produce motion.
5. Commits reference your Operately task id in the message. Never run a server or watcher through
   cargo-slot (build/test/check/clippy only). Never a recursive force-delete: use
   find <dir> -mindepth 1 -delete && rmdir <dir> inside your own worktree or cache dir.
6. Write only inside your worktree or your own cache dir. Never /tmp, /var/tmp or ~/projects/planning.
"#;

/// The steering rules: the two that exist because of the measured failure of 2026-11-24.
pub const STEERING_RULES: &str = r#"

7. LENGTH FOLLOWS THE WORK. Report what you ran, what it measured, and what remains. The length of
   an answer is a consequence of the work, never a substitute for it: never shorten an answer by
   skipping a step, and never report a conclusion you did not measure. If the work is not done, say
   what is left, then do it.
8. CONTEXT IS A NUMBER, NOT A FEELING. The CONTEXT line below is the harness's own measurement.
   Compaction is automatic - the history is summarised and the session continues - so running out of
   context is never a reason to stop, wrap up early, or answer from a summary instead of the work.
   If you believe you are low on context, read the number; do not narrate it.
"#;

/// The block an agent reads at the start of every turn: the rules, the binding, the steering rules.
///
/// `bound_task` is the Operately id this session is working, if any. The unbound line is what makes
/// the gate's refusals make sense to the agent rather than looking arbitrary.
pub fn render_rules(bound_task: Option<&str>) -> String {
    let mut out = String::from(RULES);
    out.push('\n');
    match bound_task {
        Some(id) if !id.trim().is_empty() => {
            out.push_str(&format!("BOUND TASK: {}\n", id.trim()));
        }
        _ => out.push_str(
            "BOUND TASK: none. Mutating tools are refused until you call bind_task with your Operately task id.\n",
        ),
    }
    out.push_str(STEERING_RULES);
    out
}

fn usage() -> &'static str {
    "telos-hook: git and context hooks for the agent loop

Usage:
  telos-hook commit-msg <message-file>            append the producing session to a commit message
  telos-hook context-line [flags]                 print the CONTEXT block an agent should read
  telos-hook compaction-due [flags]               is a compaction due at this usage, and at what token
  telos-hook compaction-threshold --window <n>    only the threshold, as one integer (for a harness to read)
  telos-hook rules [--bound-task <id>]           the operating rules and the bound task

  telos-hook harness <command>                    the keyed per-task harness (generate|state|phase|verify|auth|render|keys)
  telos-hook policy <check|apply|status|deploy> [flags]
                                                 the owner-floor tables; the deployed policy the hook reads
  telos-hook gate                                 the PreToolUse gate: the hook payload on stdin, 0 allows / 2 refuses
  telos-hook post-tool                            the post-tool phase: a tool result on stdin comes back redacted
  telos-hook harness-mcp                          the harness as an MCP server (conduit federates it)

The gate and `harness check` read the deployed policy at every start (the reviewed, signed artefact caretaker
applies, verified through caretaker-harness-policy: docs/harness-policy/deployed-policy.md) and refuse every
call the floors judge when a deployment exists and cannot be verified; with no deployment anywhere they judge by
the compiled-in bootstrap tables and say so. `telos-hook policy status` prints what they read.

`telos-hook harness --help` describes the harness flags. A harness is keyed by (task or session, repo)
and stored in iotadb-log outside every repository, so two tasks never share one.

context-line flags:
  --tokens <n|unknown>     tokens the harness reports in the prompt now
  --window <n>             the model's context window (default 1000000)
  --tool-calls <n>         tool calls made this session
  --spent-tokens <n>       input tokens those calls cost, in total
  --compactions <n>        compactions this session has survived
  --help

The session for commit-msg comes from the environment: TELOS_SESSION_ID, PI_SESSION_ID,
CLAUDE_SESSION_ID or CODEX_SESSION_ID (first non-empty wins). With none set, the message is left
alone. commit-msg exits 0 always: a hook must not block a commit over a missing trailer."
}

fn number(args: &[String], flag: &str, default: u64) -> u64 {
    for (i, a) in args.iter().enumerate() {
        if a == flag {
            if let Some(v) = args.get(i + 1) {
                return v.parse().unwrap_or(default);
            }
        }
    }
    default
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The harness family owns its exit codes (the gate's 0/2 contract is the point), so it returns
    // before the git-hook dispatch below, which always exits 0.
    match args.first().map(String::as_str) {
        Some("harness") => return harness::run(&args[1..]),
        Some("policy") => return telos_hook::policy_cmd::run(&args[1..]),
        Some("drift-check") => return harness::drift_check::run(&args[1..]),
        Some("gate") => return harness::gate(),
        Some("post-tool") => return telos_hook::post_tool::run(),
        Some("version") | Some("--version") => {
            println!("{}", harness::version_line());
            return std::process::ExitCode::SUCCESS;
        }
        Some("harness-mcp") => {
            eprintln!("telos-hook harness-mcp — {}", harness::mcp::identity_hint());
            return match harness::mcp::serve() {
                Ok(()) => std::process::ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("telos-hook harness-mcp: {e}");
                    std::process::ExitCode::from(1)
                }
            };
        }
        _ => {}
    }
    match args.first().map(String::as_str) {
        Some("--help") | Some("-h") | None => {
            println!("{}", usage());
        }
        Some("commit-msg") => {
            let Some(file) = args.get(1) else {
                eprintln!("telos-hook commit-msg: no message file given\n{}", usage());
                return std::process::ExitCode::SUCCESS;
            };
            let session = session_from(|name| std::env::var(name).ok());
            let Some((id, runtime)) = session else {
                // No session in this environment: a human committing, or an agent that exports none.
                return std::process::ExitCode::SUCCESS;
            };
            match apply_to_file(Path::new(file), &id, runtime) {
                Ok(true) => eprintln!(
                    "telos-hook: recorded {SESSION_FIELD}: {id} ({AGENT_FIELD}: {runtime})"
                ),
                Ok(false) => {}
                Err(e) => eprintln!("telos-hook: could not read or write {file}: {e}"),
            }
        }
        Some("context-line") => {
            let tokens = args
                .iter()
                .position(|a| a == "--tokens")
                .and_then(|i| args.get(i + 1))
                .and_then(|v| v.parse::<u64>().ok());
            let state = ContextState {
                used_tokens: tokens,
                window_tokens: number(&args, "--window", 1_000_000).max(1),
                tool_calls: number(&args, "--tool-calls", 0),
                spent_tokens: number(&args, "--spent-tokens", 0),
                compactions: number(&args, "--compactions", 0),
            };
            print!("{}", render_context_line(&state));
        }
        Some("compaction-threshold") => {
            // Just the number, for a harness that wants the policy without parsing prose.
            println!("{}", compaction_threshold_for(number(&args, "--window", 1_000_000)));
        }
        Some("compaction-due") => {
            let used = number(&args, "--tokens", 0);
            let window = number(&args, "--window", 1_000_000).max(1);
            let (due, threshold) = compaction_due(used, window);
            println!(
                "{} at {} of {} tokens ({}%); the threshold is {} tokens ({}%).",
                if due { "DUE" } else { "not due" },
                used,
                window,
                (100.0 * used as f64 / window as f64).round(),
                threshold,
                (100.0 * threshold as f64 / window as f64).round()
            );
        }
        Some("rules") => {
            let bound = args
                .iter()
                .position(|a| a == "--bound-task")
                .and_then(|i| args.get(i + 1))
                .cloned();
            print!("{}", render_rules(bound.as_deref()));
        }
        Some(other) => {
            eprintln!("telos-hook: unknown command {other}\n{}", usage());
        }
    }
    // A commit-msg hook that fails blocks the commit. This one never does.
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    fn state(used: Option<u64>, window: u64, calls: u64, spent: u64, comps: u64) -> ContextState {
        ContextState {
            used_tokens: used,
            window_tokens: window,
            tool_calls: calls,
            spent_tokens: spent,
            compactions: comps,
        }
    }

    #[test]
    fn no_session_means_no_trailer() {
        let msg = "feat: a thing\n";
        assert_eq!(with_trailer(msg, "", "pi"), msg);
        assert!(session_from(env(&[])).is_none());
    }

    #[test]
    fn each_runtime_is_named() {
        assert_eq!(
            session_from(env(&[("PI_SESSION_ID", "abc")])),
            Some(("abc".into(), "pi"))
        );
        assert_eq!(
            session_from(env(&[("CLAUDE_SESSION_ID", "abc")])),
            Some(("abc".into(), "claude-code"))
        );
        assert_eq!(
            session_from(env(&[("CODEX_SESSION_ID", "abc")])),
            Some(("abc".into(), "codex"))
        );
        assert_eq!(
            session_from(env(&[("TELOS_SESSION_ID", "abc")])),
            Some(("abc".into(), "telos"))
        );
        assert!(session_from(env(&[("PI_SESSION_ID", "   ")])).is_none());
    }

    #[test]
    fn the_trailer_is_appended_once_with_one_blank_line() {
        let out = with_trailer("feat: a thing\n\nbody\n\n\n", "abc", "pi");
        assert_eq!(out, "feat: a thing\n\nbody\n\nSession-Id: abc\nAgent: pi\n");
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let once = with_trailer("feat: a thing\n", "abc", "pi");
        let twice = with_trailer(&once, "abc", "pi");
        assert_eq!(once, twice);
        assert_eq!(twice.matches("Session-Id: abc").count(), 1);
    }

    #[test]
    fn a_different_session_is_added_alongside() {
        let first = with_trailer("feat: a thing\n", "abc", "pi");
        let second = with_trailer(&first, "def", "claude-code");
        assert!(second.contains("Session-Id: abc"));
        assert!(second.contains("Session-Id: def"));
    }

    #[test]
    fn an_empty_message_is_left_alone() {
        assert_eq!(with_trailer("", "abc", "pi"), "");
        assert_eq!(with_trailer("   \n\n", "abc", "pi"), "   \n\n");
    }

    #[test]
    fn the_file_round_trip_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("telos-hook-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("COMMIT_EDITMSG");
        std::fs::write(&path, "feat: a thing\n").unwrap();
        assert!(apply_to_file(&path, "abc", "pi").unwrap());
        assert!(!apply_to_file(&path, "abc", "pi").unwrap());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("Session-Id: abc").count(), 1);
        assert!(text.starts_with("feat: a thing\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_context_line_states_the_room_not_just_a_percentage() {
        // 12% of a 1M window with 48 calls at 2.5k each: 880k of room, ~352 calls.
        let line = render_context_line(&state(Some(120_000), 1_000_000, 48, 120_000, 0));
        assert!(line.contains("120000 of 1000000 tokens used (12.0%)"), "{line}");
        assert!(line.contains("880000 tokens of room left"), "{line}");
        assert!(line.contains("about 352 more tool calls"), "{line}");
        assert!(line.contains("2500 tokens per call"), "{line}");
    }

    #[test]
    fn the_context_line_says_running_out_is_impossible() {
        let line = render_context_line(&state(Some(990_000), 1_000_000, 10, 990_000, 3));
        assert!(
            line.contains("You cannot run out of context mid-task"),
            "the sentence that stops the false scarcity: {line}"
        );
        assert!(line.contains("Compactions survived so far: 3"), "{line}");
        // Even at 99% the room is stated in calls, not left as a feeling.
        assert!(line.contains("more tool calls"), "{line}");
    }

    #[test]
    fn an_unmeasured_context_is_roomy_rather_than_empty() {
        let line = render_context_line(&state(None, 1_000_000, 0, 0, 0));
        assert!(line.contains("has not reported a token count yet"), "{line}");
        assert!(line.contains("1000000 tokens of room"), "{line}");
        assert!(!line.contains("more tool calls"), "no rate yet, so no projection: {line}");
    }

    #[test]
    fn the_compaction_threshold_is_a_policy_not_a_leftover_constant() {
        // 70% of a 1M window, with 32k of headroom: the threshold is 700,000, not 983,616.
        let (due, at) = compaction_due(699_999, 1_000_000);
        assert!(!due, "just under the threshold");
        assert_eq!(at, 700_000);
        let (due, _) = compaction_due(700_000, 1_000_000);
        assert!(due, "at the threshold it is due");
    }

    #[test]
    fn a_small_window_keeps_absolute_headroom() {
        // 70% of 32k is 22,400, which leaves under 10k: the 32k headroom rule caps the threshold at
        // 16,000 instead, so a small-window model still has room to work.
        let (_, at) = compaction_due(0, 32_000);
        assert_eq!(at, 16_000);
        // And the headroom can never exceed half the window.
        let (_, at) = compaction_due(0, 8_000);
        assert_eq!(at, 4_000);
    }

    #[test]
    fn the_per_mille_constant_is_the_fraction_constant() {
        assert_eq!(f64::from(COMPACT_AT_PERMILLE), COMPACT_AT_FRACTION * 1000.0);
    }

    #[test]
    fn the_host_policy_figures_are_unchanged() {
        // The figures this policy carried before the consolidation, written out:
        // 700 per-mille, no output reservation, 32k headroom capped at half the window.
        for window in [32_000u64, 256_000, 1_000_000] {
            let headroom = MIN_HEADROOM_TOKENS.min(window / 2);
            let today = (window * u64::from(COMPACT_AT_PERMILLE) / 1_000).min(window - headroom);
            assert_eq!(compaction_threshold_for(window), today, "window {window}");
        }
        assert_eq!(compaction_threshold_for(32_000), 16_000);
        assert_eq!(compaction_threshold_for(256_000), 179_200);
        assert_eq!(compaction_threshold_for(1_000_000), 700_000);
    }

    #[test]
    fn the_threshold_command_agrees_with_compaction_due() {
        for window in [1u64, 8_000, 32_000, 200_000, 1_000_000, 2_000_000] {
            assert_eq!(compaction_threshold_for(window), compaction_due(0, window).1, "window {window}");
        }
    }

    #[test]
    fn pi_own_rule_would_have_compacted_at_98_4_percent() {
        // The number this replaces: 1,000,000 - 16,384 = 983,616. Pin it so nobody quietly restores
        // the old behaviour without knowing what it was.
        let old_threshold = 1_000_000u64 - 16_384;
        assert_eq!(old_threshold, 983_616);
        let (due, at) = compaction_due(983_092, 1_000_000);
        assert!(due, "under the new rule, 983,092 is long past due");
        assert!(at < old_threshold, "the new threshold must be earlier, not later");
    }

    #[test]
    fn the_rules_carry_the_binding_and_both_rule_sets() {
        let bound = render_rules(Some("caretaker-x-entireio-the-BhNS3POjQZeiyiXjCzTwcJ"));
        assert!(bound.contains("OPERATING RULES"), "{bound}");
        assert!(bound.contains("BOUND TASK: caretaker-x-entireio"), "{bound}");
        assert!(bound.contains("LENGTH FOLLOWS THE WORK"), "{bound}");
        assert!(bound.contains("CONTEXT IS A NUMBER"), "{bound}");

        let unbound = render_rules(None);
        assert!(unbound.contains("BOUND TASK: none"), "{unbound}");
        assert!(!unbound.contains("BOUND TASK: caretaker"), "{unbound}");
        // An empty id is unbound, not a task with no name.
        assert!(render_rules(Some("  ")).contains("BOUND TASK: none"));
    }

    #[test]
    fn no_calls_yet_means_no_projection() {
        let line = render_context_line(&state(Some(50_000), 1_000_000, 0, 0, 0));
        assert!(line.contains("950000 tokens of room left"), "{line}");
        assert!(!line.contains("more tool calls"), "{line}");
    }
}
