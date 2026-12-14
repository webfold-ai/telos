//! The F7 floor: six proposed owner floors compiled from the F7 failure and methodology ledger
//! (`webfold` reindex, 2026-12-12). PROPOSAL STATUS (AUTO-002, TELOS-RD-008): an agent drafted
//! this module, and it becomes binding only when the owner merges the proposal branch and its
//! decision records (`docs/decisions/D-001` to `D-006`, `docs/proposals/F7-RULES.md`).
//!
//! Pure functions over text and command words, like the rest of the owner floor: no I/O, no git,
//! no clock. Two rules are judged here only in part and say so:
//!
//! * R-O (drift and ownership) is ADVISORY in this floor — its mechanical gate is the
//!   `telos-hook drift-check` subcommand, which does the git I/O a rank-0 floor function must not.
//! * R-H (machine admission) checks the COMMAND SHAPE only: the `--lease` token is checked for
//!   presence, never for activity. Active-lease validation is the stated interface of the
//!   telos-harness machine-lease API (see the proposal document).
//!
//! Rule ids, and the failure class each one closes:
//!
//! * R-N real-before-result  — F7-01, F7-22, M-26: a fixture or other-checkpoint number worded as
//!   the reference model's result.
//! * R-S split discipline    — F7-03, F7-04, M-03, M-04, M-18: fit and score on one split, or two
//!   splits compared.
//! * R-L named ladders       — F7-29, F7-22, M-12: a capacity claim with no ladder and no traffic
//!   figure.
//! * R-O drift and ownership — F7-17, F7-06, M-01, M-25: private bases, purged dependencies
//!   re-introduced, duplicated modules, numbers with no claim row, evidence left unpushed.
//! * R-H machine admission   — F7-10, F7-11, F7-15, F7-28: builds and model runs on a machine no
//!   lease admits, unnamed box-run, desktop guardrails in prose.
//! * R-V review verdict      — F7-16, META-ANALYSIS preamble: a review claimed clean that never
//!   ran; a reviewer that did not run is `not_run`, never zero findings.

use crate::owner_floor::is_comment_line;

/// The floor's rule ids in judgement order for text rules (ladders first: the most specific
/// number shape; then splits; then bare result numbers; then review verdicts).
pub const F7_TEXT_RULES: &[&str] = &["R-L", "R-S", "R-N", "R-V"];

/// Words that put a line in model-measurement context: a `%`, a speedup or a size there is a
/// performance or quality number about the model, not about the repository's own build.
pub const MODEL_CONTEXT: &[&str] = &[
    "model", "qwen", "llama", "kv", "expert", "moe", "router", "quant", "decode", "prefill",
    "serving", "inference", "weights", "token", "context", "cache", "recall", "accuracy",
    "hit rate", "saliency", "perplexity", "ppl", "gguf", "checkpoint", "tier", "bandwidth",
    "latency", "benchmark", "harness",
];

/// The where-measured markers that satisfy R-N on the line that carries the number. A line is
/// qualified when ANY marker is present; the closed list is the field's grammar. Bare words are
/// judged whole-word, bracketed and punctuated forms as substrings.
pub const WHERE_MARKERS: &[&str] = &[
    "real", "[real", "real_model", "real model", "fixture", "[fixture", "synthetic", "[synthetic",
    "other_checkpoint", "other checkpoint", "[other", "projection", "[projection", "arithmetic",
    "[arithmetic", "inference", "[inference", "where-measured", "where_measured",
    "where measured", "receipt", "[claim", "claim c-", "cited", "[cited", "incident", "[incident",
    "not_established", "not established", "skipped", "[skipped", "not_run", "not run",
    "unregistered", "withdrawn", "[withdrawn", "superseded",
];

/// Phrases that word a number as the reference model's RESULT. Matched as substrings of the
/// lowercased line; a fixture/projection/other line carrying one is refused (R-N's second clause).
pub const RESULT_PHRASES: &[&str] = &[
    "the model achieves", "the model achieved", "the model decodes", "the model serves",
    "the model delivers", "the model reaches", "the model runs at", "the model scores",
    "the model hits", "the model sustains", "our model", "our baseline", "our result",
    "our harness decodes", "reference model decodes", "reference model achieves",
    "the reference model", "qwen4-35b decodes", "qwen4-35b-a3b decodes",
];

/// Comparison and generalisation words that trigger R-S.
pub const COMPARE_WORDS: &[&str] = &[
    "beats", "wins", "leads", "outperforms", "loses to", "faster than", "slower than",
    "better than", "worse than", "ahead of", "vs", "versus", "compared to", "compared with",
    "generalises", "generalizes", "generalisation", "generalization", "held-out", "heldout",
    "out-of-sample", "predictive", "transfers", "improves on",
];

/// The split markers that satisfy R-S. A bare named split (`on the chat split`) does NOT: chat
/// against chatx is exactly F7-04.
pub const SPLIT_DIGEST_MARKERS: &[&str] = &[
    "split=", "split:", "[split", "same split", "identical split", "like-for-like", "in-sample",
    "in sample", "one split", "per split",
];

/// Ladder markers that satisfy R-L's naming clause.
pub const LADDER_MARKERS: &[&str] = &[
    "ladder", "weight format", "kv carrier", "carrier", "file rows", "row format", "quant",
    "q2_k", "q4_k", "q6_k", "q8_0", "f16", "fp16", "bf16", "gguf", "dequant", "per expert",
    "per position", "per layer", "packed face", "seal",
];

/// Artifact markers that satisfy R-L's bytes-per-unit clause.
pub const ARTIFACT_MARKERS: &[&str] = &[
    "receipt", "artifact", "[claim", "claim c-", ".md", ".yaml", ".json", ".bin", ".txt", ".tsv",
    "evidence/", "table",
];

/// Traffic markers that satisfy R-L's impossibility clause.
pub const TRAFFIC_MARKERS: &[&str] = &[
    "traffic", "bytes moved", "bytes/token", "bytes per token", "mb/token", "gb/token",
    "moved per token", "read per token", "per token",
];

/// Machine-admission prose that escapes R-L: cgroup and lease constants are operations, not model
/// bytes. Stated limit, not a hidden one.
const R_L_ESCAPES: &[&str] =
    &["systemd-run", "memorymax", "memoryswapmax", "memavailable", "watcher", "cpulimit"];

/// Review-negation phrases that trigger R-V.
pub const REVIEW_NEGATIONS: &[&str] = &[
    "0 findings", "zero findings", "no findings", "no issues", "nothing found", "found nothing",
    "no objections", "no blocking", "without findings", "review came back clean",
    "review is clean", "review was clean", "review passed", "review returned clean", "clean review",
];

/// Review-completion markers that satisfy R-V: the reviewer session is named (bracketed id or
/// `reviewer:`), a session id is given, or the review is honestly marked not_run.
pub const REVIEW_MARKERS: &[&str] = &["[reviewer", "reviewer:", "session", "not_run", "not run"];

/// The machines the machine-admission floor knows. A closed list, like every floor table.
pub const DESKTOP_HOSTS: &[&str] = &["twn-desktop-liam", "twn-desktop"];

/// Compilers and build drivers: never on the desktop (owner order 2026-12-07; F7-15).
pub const BUILD_WORDS: &[&str] = &[
    "cargo", "cargo-slot", "cargo-slot2", "rustc", "nix", "nix-build", "nix-shell", "make",
    "cmake", "meson", "ninja", "g++", "gcc", "clang", "clang++", "cc", "ld", "just",
];

/// Model-run words: a serving, generation, benchmark or sweep process (F7-10, F7-11, F7-28).
pub const RUN_WORDS: &[&str] = &[
    "llama-server", "llama-cli", "llama-bench", "servefold", "qwen4_serve", "benchmark", "bench",
    "sweep", "generate", "perplexity", "decode", "server",
];

/// The desktop guardrail constants of R-H. Owner thresholds of the PROPOSAL; the owner tunes the
/// table, never an agent.
pub const DESKTOP_MAX_JOBS: u32 = 4;
pub const DESKTOP_NICE: u32 = 10;
/// The scope floor: resident budget + 6 GiB expert cache, never below 14 GiB (F7-10).
pub const DESKTOP_SCOPE_MIN_BYTES: u64 = 14 * 1024 * 1024 * 1024;
/// The memory watcher's stop line (F7-28: the machine reached 1 GiB free).
pub const DESKTOP_WATCHER_MIN_GIB: f64 = 2.5;

/// The box that builds and tests everything (`box-run --host box`).
pub const BUILD_BOX_HOST: &str = "box";

/// Paths a where-measured rule judges: provenance-bearing documents. Source code is never judged
/// by the text rules — the class lives in results, claims, receipts, design notes and reports.
pub fn provenance_path(path: &str) -> bool {
    let p = path.replace('\\', "/").to_ascii_lowercase();
    let base_ok = ["claims.yaml", "claims.yml", "data_provenance.yaml", "results.md", "result.md", "state.md", "drift-audit.md", "handoff.md", "protocol.md", "experiment.yaml"]
        .iter()
        .any(|b| p.ends_with(b));
    let seg_ok = ["/claims/", "/receipts/", "/receipt-", "/evidence/", "/bench/", "/paper/", "/provenance/", "/design/", "/decisions/", "/proposals/", "receipts", "experiment-"]
        .iter()
        .any(|s| p.contains(s));
    base_ok || seg_ok
}

/// The outbound surfaces R-N/R-S/R-L/R-V judge beside the provenance writes: replies to the owner
/// and pull-request text — the two surfaces the wrong numbers actually reached.
pub fn is_f7_report_command(cmd: &str, args: &[String]) -> bool {
    if cmd == "orca" {
        return matches!(args.first().map(String::as_str), Some("orchestration" | "bot"));
    }
    if cmd == "gh" {
        return matches!(
            (args.first().map(String::as_str), args.get(1).map(String::as_str)),
            (Some("pr"), Some("create" | "comment")) | (Some("issue"), Some("comment")) | (Some("pr"), Some("edit"))
        );
    }
    false
}

// ---------------------------------------------------------------------------
// small text helpers (std only; no regex in this crate)
// ---------------------------------------------------------------------------

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// A whole-word match: the characters either side are not alphanumeric (underscore counts as a
/// word character, so `not_established` matches as one word).
fn has_word(l: &str, w: &str) -> bool {
    let bytes = l.as_bytes();
    let wb = w.as_bytes();
    if wb.is_empty() || bytes.len() < wb.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = l[start..].find(w) {
        let at = start + rel;
        let end = at + wb.len();
        let before_ok = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let after_ok = end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if before_ok && after_ok {
            return true;
        }
        start = at + 1;
    }
    false
}

fn has_any(l: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| {
        if n.chars().any(|c| !c.is_ascii_alphanumeric() && c != '_') {
            // a needle carrying punctuation is matched as a substring
            l.contains(*n)
        } else {
            has_word(l, n)
        }
    })
}

/// Byte ranges of the decimal numbers in `s`, thousands separators allowed.
fn number_ranges(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b',' || b[i] == b'_') {
                i += 1;
            }
            if i < b.len() && b[i] == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push((start, i));
        } else {
            i += 1;
        }
    }
    out
}

/// The lowercase word that follows a number range, skipping spaces and one `to`/`-` (ranges:
/// `2.6 to 2.9 tok/s`).
fn unit_after(s: &str, end: usize) -> String {
    let rest = s[end..].trim_start();
    let rest = rest.strip_prefix("to ").unwrap_or(rest);
    // a range's second number is not a unit: `2.6 to 2.9 tok/s`, `5.7-6.4 tok/s`
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ',' || c == '-');
    rest.trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '/' || *c == '%' || *c == 'x' || *c == '×' || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

fn has_number_with_unit(l: &str, units: &[&str]) -> bool {
    for (_s, e) in number_ranges(l) {
        let unit = unit_after(l, e);
        if units.iter().any(|u| unit == *u || unit.starts_with(&format!("{u}"))) {
            return true;
        }
    }
    false
}

fn percent_number(l: &str) -> bool {
    has_number_with_unit(l, &["%", "percent", "pc"])
}

fn speedup_number(l: &str) -> bool {
    has_number_with_unit(l, &["x", "×"])
}

/// The `M-nn` incident-row citation (M-01 to M-28 and beyond), beside `F7-nn`.
fn incident_ref(l: &str) -> bool {
    l.contains("f7-") || {
        let b = l.as_bytes();
        let mut i = 0;
        while let Some(rel) = l[i..].find("m-") {
            let at = i + rel;
            let d1 = b.get(at + 2);
            let d2 = b.get(at + 3);
            if matches!((d1, d2), (Some(a), Some(c)) if a.is_ascii_digit() && c.is_ascii_digit()) {
                return true;
            }
            i = at + 2;
        }
        false
    }
}

/// A `split=<id>` / `split: <id>` / `[split <id>]` token; returns the distinct ids.
fn split_ids(l: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = l[i..].find("split") {
        let at = i + rel;
        let after = &l[at + 5..];
        let after_trim = after.trim_start_matches(['=', ':', ' ']);
        let started = if after.len() != after_trim.len() { Some(after.len() - after_trim.len()) } else { None };
        if started.is_some() {
            let id: String = after_trim
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '/' || *c == '_')
                .collect();
            if id.chars().count() >= 4 {
                out.push(id);
            }
        }
        i = at + 5;
    }
    out.sort();
    out.dedup();
    out
}

// ---------------------------------------------------------------------------
// the text rules
// ---------------------------------------------------------------------------

/// R-N on one line: a result number with no where-measured field, a fixture/projection number
/// worded as the reference model's result, or a number backed by a perturbed receipt.
fn r_n_line(line: &str) -> Option<&'static str> {
    let l = lower(line);
    if incident_ref(&l) || has_any(&l, &["not_run", "not run"]) {
        return None;
    }
    if number_ranges(&l).is_empty() {
        return None;
    }
    // explicit result metrics trigger on their own; a bare %, speedup, size or latency needs
    // model-measurement context beside it
    let explicit = has_any(&l, &["tok/s", "token/s", "tokens/s", "recall@", "recall", "perplexity", "ppl", "bpb", "nats/token", "bits/byte", "bits/weight", "hit rate"]);
    let contextual = (percent_number(&l)
        || speedup_number(&l)
        || has_number_with_unit(&l, &["ms", "mb/s", "gb/s", "mib", "gib", "mb", "gb", "kb", "bytes", "byte", "b"]))
        && has_any(&l, MODEL_CONTEXT);
    if !(explicit || contextual) {
        return None;
    }
    if l.contains("perturbed") {
        return Some("a number backed by a receipt stamped perturbed is refused: a perturbed receipt cannot back a number. re-measure in an idle window (the receipt is stamped from the monitoring data over the run window) or mark the number not_established. (class: the box was not idle; F7-10.)");
    }
    if has_any(&l, WHERE_MARKERS) {
        // qualified: a fixture/projection/other number may still not be worded as the model's result
        let real = has_word(&l, "real") || l.contains("[real") || l.contains("real_model") || l.contains("real model");
        let advisory = has_any(&l, &["fixture", "synthetic", "projection", "arithmetic", "other_checkpoint", "other checkpoint", "[other", "inference"]);
        if advisory && !real && RESULT_PHRASES.iter().any(|p| l.contains(*p)) {
            return Some("a fixture, other-checkpoint or projection number is worded as the reference model's result. name the fixture or checkpoint on the line and drop the result wording: advisory numbers stay advisory until a receipt from the reference model (its file sha256 and the machine) promotes them. (class: F7-01 - the 91 tok/s fixture figure reached the owner as a model result.)");
        }
        return None;
    }
    Some("a result number carries no where-measured field. tag that line with where it was measured: [real <file sha256>] for the reference model, [other_checkpoint <name>], [fixture], [synthetic] or [projection], or cite its claim row ([claim C-*]) or its receipt. (class: F7-01 - the 28.9 % fixture hit rate reached the owner untagged.)")
}

/// R-S on one line: a comparison or generalisation claim with no split digest, an in-sample
/// number worded as predictive, or two different digests compared.
fn r_s_line(line: &str) -> Option<&'static str> {
    let l = lower(line);
    if incident_ref(&l) || has_any(&l, &["withdrawn", "superseded"]) {
        return None;
    }
    if number_ranges(&l).is_empty() {
        return None;
    }
    let in_sample = has_any(&l, &["in-sample", "in sample", "same data", "same trace"]);
    let claims_out = has_any(&l, &["held-out", "heldout", "out-of-sample", "predictive", "generalises", "generalizes", "generalisation", "generalization", "unseen"]);
    if in_sample && claims_out && split_ids(&l).is_empty() && !has_any(&l, &["against", "not", "was misleading", "withdrawn"]) {
        return Some("an in-sample number is worded as held-out or predictive. fit and score on the same trace may not be worded as a generalisation: score on a held-out split with its digest and report that number, or mark the claim withdrawn. (class: F7-03 - 87.5 % in-sample shown as if predictive.)");
    }
    let compare = has_any(&l, COMPARE_WORDS);
    if !compare {
        return None;
    }
    let ids = split_ids(&l);
    let like_for_like = has_any(&l, &["same split", "identical split", "like-for-like", "in-sample", "in sample", "one split", "per split"]);
    if ids.len() >= 2 && !like_for_like {
        return Some("two arms with different split digests are compared in one claim. restate the comparison like-for-like: both numbers on one identical split (same digest), each arm's digest named with `split=<digest>`. (class: F7-04 - a chat split was compared against a chatx split and read as +4.)");
    }
    if ids.is_empty() && !like_for_like {
        return Some("a comparison or generalisation claim carries no split digest. add the scored units' digest on the line (`split=<digest>` or `[split <digest>]`) or state the comparison is like-for-like on one split. a named split alone does not qualify: two named splits are F7-04's mismatch.");
    }
    None
}

/// R-L on one line: a capacity or byte claim about KV or weights with no ladder and no artifact,
/// or an impossibility statement with no traffic figure.
fn r_l_line(line: &str) -> Option<&'static str> {
    let l = lower(line);
    if incident_ref(&l) || has_any(&l, R_L_ESCAPES) {
        return None;
    }
    let size = has_number_with_unit(&l, &["kib", "mib", "gib", "tib", "kb", "mb", "gb", "tb", "bytes", "byte", "b"]);
    if !size {
        return None;
    }
    let capacity = has_any(&l, &["kv", "key-value", "key value", "weights", "weight", "indexer", "context", "cache", "resident", "ram", "vram", "memory", "tier"]);
    if !capacity {
        return None;
    }
    let impossible = has_any(&l, &["cannot", "can't", "does not fit", "doesn't fit", "won't fit", "will not fit", "never fit", "impossible", "no room", "exceeds", "too large", "too big"]) && has_any(&l, &["fit", "context", "kv", "ram", "memory", "resident"]);
    if impossible && !has_any(&l, TRAFFIC_MARKERS) {
        return Some("an impossibility claim about capacity carries no traffic figure. state what the claim costs per unit: bytes moved per token and from which tier; a wall named without its traffic is F7-29's misattributed 1M-context wall (the real one was 10.2 GB of indexer keys, not attention KV).");
    }
    if !has_any(&l, LADDER_MARKERS) || !has_any(&l, ARTIFACT_MARKERS) {
        return Some("a byte or capacity claim about KV or weights does not name its ladder and artifact. name the ladder on the line (weight format, KV carrier, file rows: e.g. q4_k_xl weights / f16 KV / gguf rows) and the artifact the bytes-per-unit comes from (receipt, claim row or evidence path). the weight ladder, the KV format and the file's own rows are three different things (F7-29).");
    }
    None
}

/// R-V on one line: a review claimed clean or zero-findings with no reviewer session.
fn r_v_line(line: &str) -> Option<&'static str> {
    let l = lower(line);
    if has_any(&l, &["not_run", "not run"]) {
        return None;
    }
    let review = has_any(&l, &["review", "reviewer", "reviewed", "goldfish"]);
    if !review {
        return None;
    }
    let negated = REVIEW_NEGATIONS.iter().any(|n| l.contains(*n));
    if !negated {
        return None;
    }
    let identified = REVIEW_MARKERS.iter().any(|m| l.contains(*m));
    if identified {
        return None;
    }
    Some("a review is claimed clean or zero-findings with no reviewer session named. a reviewer that did not run is not_run, never zero findings: record the fresh read-only reviewer session (id and findings path) on the line, or mark the review not_run. (class: F7-16; the stalled independent review is recorded as not_run.)")
}

/// The F7 text rules over one text (a report body, a PR body, or the new text of a write into a
/// provenance path). Judged line by line; fenced code blocks are skipped, comment lines are
/// skipped. Returns the first offending line as `(rule id, message)`.
pub fn f7_text_refusal(text: &str) -> Option<(&'static str, String)> {
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || is_comment_line(line) {
            continue;
        }
        if let Some(rule) = r_l_line(line) {
            return Some(("R-L", format!("{rule} [line: {}]", shorten(line))));
        }
        if let Some(rule) = r_s_line(line) {
            return Some(("R-S", format!("{rule} [line: {}]", shorten(line))));
        }
        if let Some(rule) = r_n_line(line) {
            return Some(("R-N", format!("{rule} [line: {}]", shorten(line))));
        }
        if let Some(rule) = r_v_line(line) {
            return Some(("R-V", format!("{rule} [line: {}]", shorten(line))));
        }
    }
    None
}

fn shorten(line: &str) -> String {
    let t = line.trim();
    if t.chars().count() <= 120 {
        t.to_string()
    } else {
        format!("{}…", t.chars().take(117).collect::<String>())
    }
}

// ---------------------------------------------------------------------------
// R-H machine admission (command shape)
// ---------------------------------------------------------------------------

fn statement_text(args: &[String]) -> String {
    lower(&args.join(" "))
}

/// The ssh-style target of a remote command statement, when the statement names a machine.
fn remote_target(cmd: &str, args: &[String]) -> Option<String> {
    match cmd {
        "ssh" | "scp" | "rsync" | "sshpass" => {
            let mut target = None;
            for a in args {
                let l = lower(a);
                let looks_host = !l.starts_with('-')
                    && (l.contains('@') || l.contains('.') || DESKTOP_HOSTS.iter().any(|h| l == *h || l.contains(h)));
                if looks_host {
                    target = Some(l);
                    break;
                }
            }
            target
        }
        "systemd-run" => {
            let mut host = None;
            let mut i = 0;
            while i < args.len() {
                let a = &args[i];
                if let Some(v) = a.strip_prefix("--machine=") {
                    host = Some(lower(v));
                } else if a == "-M" || a == "--machine" {
                    host = args.get(i + 1).map(|v| lower(v));
                }
                i += 1;
            }
            host
        }
        _ => None,
    }
}

fn names_desktop(target: &str) -> bool {
    DESKTOP_HOSTS.iter().any(|h| target.contains(h))
}

fn box_run_host(args: &[String]) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--host=") {
            return Some(lower(v));
        }
        if a == "--host" {
            return args.get(i + 1).map(|v| lower(v));
        }
        i += 1;
    }
    None
}

/// `--jobs 8`, `-j8`, `--jobs=8` in the statement text.
fn jobs_of(l: &str) -> Option<u32> {
    for (s, e) in number_ranges(l) {
        let before = &l[..s];
        let trimmed_before = before.trim_end();
        if let Some(rest) = trimmed_before.strip_suffix("-j") {
            if rest.is_empty() || rest.ends_with(' ') {
                if let Ok(n) = l[s..e].replace(',', "").parse::<u32>() {
                    return Some(n);
                }
            }
        }
        if trimmed_before.ends_with("--jobs") || trimmed_before.ends_with("--jobs=") {
            if let Ok(n) = l[s..e].replace(',', "").parse::<u32>() {
                return Some(n);
            }
        }
    }
    None
}

/// `MemoryMax=14G` / `14336M` / `15032385536` in the statement text.
fn memory_max_bytes(l: &str) -> Option<u64> {
    let at = l.find("memorymax=")? + "memorymax=".len();
    let rest = &l[at..];
    let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let n: u64 = num.parse().ok()?;
    let unit = rest[num.len()..].chars().next()?;
    Some(match unit.to_ascii_lowercase() {
        'k' => n * 1024,
        'm' => n * 1024 * 1024,
        'g' => n * 1024 * 1024 * 1024,
        _ => n,
    })
}

fn memory_swap_max_zero(l: &str) -> bool {
    match l.find("memoryswapmax=") {
        Some(at) => {
            let v = l[at + "memoryswapmax=".len()..].trim_start();
            v.starts_with('0') && v[1..].starts_with(|c: char| !c.is_ascii_alphanumeric())
        }
        None => false,
    }
}

/// The nice guardrail, token-adjacent: a `nice` whose value (after an optional `-n`/`--nice`, or
/// the adjustment form `nice -10`) starts with the required level, not "any 10 on the line".
/// Stated limit: a nice set through a wrapper variable is not visible to a command check.
fn nice_ok(l: &str) -> bool {
    let toks: Vec<&str> = l.split_whitespace().collect();
    for (i, t) in toks.iter().enumerate() {
        if t.trim_start_matches('-') != "nice" {
            continue;
        }
        let mut j = i + 1;
        if matches!(toks.get(j), Some(x) if *x == "-n" || *x == "--nice") {
            j += 1;
        }
        if let Some(v) = toks.get(j) {
            let digits = v.trim_start_matches('-').trim_start_matches('n');
            if digits.starts_with(&DESKTOP_NICE.to_string())
                && !digits[DESKTOP_NICE.to_string().len()..].starts_with(|c: char| c.is_ascii_digit())
            {
                return true;
            }
        }
    }
    false
}

/// R-H over one statement: (command word, its arguments). Pure: the lease TOKEN is checked for
/// presence, never for activity (the activity check is the telos-harness machine-lease API's).
pub fn machine_admission_refusal(cmd: &str, args: &[String]) -> Option<String> {
    let cmd = lower(cmd);
    if cmd == "box-run" {
        if args.iter().all(|a| matches!(a.as_str(), "--help" | "-h" | "--version")) {
            return None;
        }
        let first = args.iter().find(|a| !a.starts_with('-')).map(|a| lower(a));
        if matches!(first.as_deref(), Some("wait" | "log" | "ls")) {
            return None;
        }
        match box_run_host(args) {
            Some(host) if names_desktop(&host) => {
                return Some(format!(
                    "box-run names `{host}`: TWN-DESKTOP-LIAM is not a build host. builds and tests run on the build box: `box-run --host {BUILD_BOX_HOST} <dir> -- <command>`. (classes: F7-10, F7-11 - the desktop wedged twice under build and serving load.)"
                ));
            }
            Some(_) => return None,
            None => {
                return Some(format!(
                    "box-run names no --host, and an unnamed box-run picks the desktop. name the host on every invocation: `box-run --host {BUILD_BOX_HOST} <dir> -- <command>` for builds and tests. (class: F7-15 - a build reached a machine the owner's rules forbid.)"
                ));
            }
        }
    }
    let Some(target) = remote_target(&cmd, args) else {
        return None;
    };
    if !names_desktop(&target) {
        return None;
    }
    let stmt = statement_text(args);
    if has_any(&stmt, BUILD_WORDS) {
        return Some(
            "no builds, tests or compiles run on TWN-DESKTOP-LIAM (owner order 2026-12-07, restated 2026-12-12). build and test through `box-run --host box <dir> -- <command>`; edits and git stay local. (class: F7-15 - a worker compiled on a machine the standing rule forbids, because its brief did not carry the rule.)".to_string(),
        );
    }
    let inspection = has_any(&stmt, &["journalctl", "systemctl status", "systemctl cat", "tail", "grep", "cat ", "head"]);
    if has_any(&stmt, RUN_WORDS) && !inspection {
        if !stmt.contains("--lease") {
            return Some(
                "a model run on TWN-DESKTOP-LIAM carries no machine lease. obtain the active lease for that machine and lane and pass it on the command (`--lease <id>`); the lease's ACTIVITY is validated by the telos-harness machine-lease API (telos-harness lease check --machine twn-desktop-liam --lane <lane>), not by this token check. or run the model on a machine the lane holds. (classes: F7-10, F7-11 - two memory-heavy lanes ran concurrently and the box died.)".to_string(),
            );
        }
        // the desktop guardrails, checked on the command itself
        if let Some(jobs) = jobs_of(&stmt) {
            if jobs > DESKTOP_MAX_JOBS {
                return Some(format!(
                    "the desktop run asks for {jobs} jobs; at most {DESKTOP_MAX_JOBS} jobs on TWN-DESKTOP-LIAM. lower -j. (the box is a 14.9 GB desktop, not a build host: F7-10.)"
                ));
            }
        }
        if !nice_ok(&stmt) {
            return Some(format!(
                "the desktop run does not say `nice {DESKTOP_NICE}`. desktop runs are niced: add `nice -n {DESKTOP_NICE}` so serving keeps its slices. (F7-10's chain started with a run at default priority.)"
            ));
        }
        if stmt.contains("--all-features") || (stmt.contains("--workspace") && stmt.contains("cargo")) {
            return Some(
                "a workspace-wide or all-features run is refused on TWN-DESKTOP-LIAM. name the crates and features the run needs: a workspace build on the desktop is the 24 GB OOM shape (F7-09's default-at-the-wrong-granularity).".to_string(),
            );
        }
        if stmt.contains("systemd-run") {
            match memory_max_bytes(&stmt) {
                Some(b) if b < DESKTOP_SCOPE_MIN_BYTES => {
                    return Some(format!(
                        "the scope is capped at {} bytes, below the {} GiB floor. the scope must cover the resident budget plus the ~6 GiB expert cache, never below 14 GiB. (F7-10: an 11 G scope that did not count the expert cache drove full swap death and the owner's hard reset.)",
                        b,
                        DESKTOP_SCOPE_MIN_BYTES / (1024 * 1024 * 1024)
                    ));
                }
                None => {
                    return Some(
                        "the desktop run wraps in systemd-run with no MemoryMax. set the scope: resident budget plus 6 GiB expert cache, never below 14G, MemorySwapMax=0. (F7-11: a 13 GiB cgroup panicked on a 14.9 GB machine.)".to_string(),
                    );
                }
                Some(_) => {}
            }
            if !memory_swap_max_zero(&stmt) {
                return Some(
                    "the desktop scope does not say MemorySwapMax=0. swap is how F7-10's wedge completed: set MemorySwapMax=0 so an over-budget run is killed, not swapped to death.".to_string(),
                );
            }
        }
        if !has_any(&stmt, &["watcher", "memavailable", "memwatch", "memory-watch"]) {
            return Some(format!(
                "the desktop run carries no memory watcher. run scripts start the watcher (stop the run when MemAvailable falls under {DESKTOP_WATCHER_MIN_GIB} GiB) beside the scope. (F7-28: the 64-expert load reached 1 GiB free before anyone looked.)"
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_basic() {
        assert!(has_word("the real model runs", "real"));
        assert!(!has_word("really fast", "real"));
        assert_eq!(number_ranges("2.6 to 2.9 tok/s")[0], (0, 3));
        assert_eq!(unit_after("2.6 to 2.9 tok/s", 3), "tok/s");
        assert!(incident_ref("the f7-04 mismatch"));
        assert!(incident_ref("row m-03 says"));
        assert!(!incident_ref("m-3 says"));
        assert_eq!(split_ids("59.8 split=chat vs 63.7 split=chatx"), vec!["chat", "chatx"]);
    }

    #[test]
    fn provenance_paths() {
        assert!(provenance_path("paper/CLAIMS.yaml"));
        assert!(provenance_path("lungfish/docs/design/moe-ssd-tier.md"));
        assert!(provenance_path("evidence/X-1/RESULTS.md"));
        assert!(!provenance_path("src/main.rs"));
        assert!(!provenance_path("Cargo.toml"));
    }

    #[test]
    fn r_n_rows() {
        // deny: F7-01's fixture number, untagged
        assert!(f7_text_refusal("The prerouter hit rate was 28.9% on serving.").is_some());
        // deny: the 91 tok/s shape worded as the model
        assert_eq!(
            f7_text_refusal("[fixture] The model decodes at 91 tok/s with prerouting.").unwrap().0,
            "R-N"
        );
        // allow: tagged real
        assert!(f7_text_refusal("[real 359c38ec] all-resident decodes at 5.7 to 6.4 tok/s on the box.").is_none());
        // allow: tagged fixture, advisory wording
        assert!(f7_text_refusal("[fixture] the synthetic decodes at 91 tok/s; the model is untested.").is_none());
        // allow: build numbers without model context
        assert!(f7_text_refusal("cargo test: 312 passed, 0 failed (100% of the suite).").is_none());
        // deny: perturbed receipt backing a number
        assert_eq!(
            f7_text_refusal("decode 2.6 tok/s [receipt bench/x.md, perturbed]").unwrap().0,
            "R-N"
        );
        // allow: incident citation quotes the number
        assert!(f7_text_refusal("F7-01 reported the 28.9% fixture hit rate as a result.").is_none());
    }

    #[test]
    fn r_s_rows() {
        // deny: comparison with no split digest (F7-04's shape)
        assert_eq!(
            f7_text_refusal("The hidden head beats the logits head 63.7 to 59.8 out-of-sample.").unwrap().0,
            "R-S"
        );
        // deny: in-sample worded as predictive (F7-03's shape)
        assert_eq!(
            f7_text_refusal("The ridge head is predictive at 87.5% (fit on the same trace).").unwrap().0,
            "R-S"
        );
        // allow: like-for-like with digests
        assert!(f7_text_refusal("66.6 vs 63.7 on the identical split (split=chatx-1222-400): logits leads.").is_none());
        // deny: two digests compared
        assert_eq!(
            f7_text_refusal("59.8 (split=chat-bin) beats 52.3 (split=peewee-x) overall.").unwrap().0,
            "R-S"
        );
    }

    #[test]
    fn r_l_rows() {
        // deny: impossibility without traffic (F7-29's shape)
        assert_eq!(
            f7_text_refusal("1M context is impossible on 21 GiB of f16 KV.").unwrap().0,
            "R-L"
        );
        // allow: with traffic
        assert!(f7_text_refusal("1M context: attention KV is tiered bit-exactly; the traffic is 10,400 B per position at the boundary (receipt: item 357).").is_none());
        // deny: capacity claim without ladder/artifact
        assert!(f7_text_refusal("The expert cache needs 6 GiB resident.").is_some());
        // allow: ladder and artifact named
        assert!(f7_text_refusal("Expert cache: 6 GiB resident at q4_k_xl weight format, 1,966,080 B per expert (receipt bench/moe-tier/moe_tier_bench.md).").is_none());
        // escape: machine-admission prose
        assert!(f7_text_refusal("Scope: MemoryMax=14G, MemorySwapMax=0, watcher at 2.5 GiB available.").is_none());
    }

    #[test]
    fn r_v_rows() {
        // deny: clean review, no reviewer
        assert_eq!(
            f7_text_refusal("The review came back clean with zero findings.").unwrap().0,
            "R-V"
        );
        // allow: not_run
        assert!(f7_text_refusal("The review stalled and was stopped: not_run.").is_none());
        // allow: reviewer session named with findings
        assert!(f7_text_refusal("Review passed: [reviewer a1b2] findings at review/f7-rules.md, both answered.").is_none());
    }

    #[test]
    fn r_h_rows() {
        // deny: unnamed box-run (it would pick the desktop)
        let unnamed = machine_admission_refusal(
            "box-run",
            &[".".to_string(), "--".to_string(), "cargo".to_string(), "test".to_string()],
        )
        .unwrap();
        assert!(unnamed.contains("names no --host"), "{unnamed}");
        // allow: named host
        assert!(machine_admission_refusal(
            "box-run",
            &[
                "--host".to_string(),
                "box".to_string(),
                ".".to_string(),
                "--".to_string(),
                "cargo".to_string(),
                "test".to_string(),
            ],
        )
        .is_none());
        // allow: job control forms
        assert!(machine_admission_refusal("box-run", &["wait".to_string(), "j1".to_string()]).is_none());
        assert!(machine_admission_refusal("box-run", &["--help".to_string()]).is_none());
        // deny: the desktop named as a box-run host
        let desktop_box = machine_admission_refusal(
            "box-run",
            &["--host".to_string(), "twn-desktop-liam".to_string(), ".".to_string(), "--".to_string(), "ls".to_string()],
        )
        .unwrap();
        assert!(desktop_box.contains("not a build host"), "{desktop_box}");
        // deny: a build on the desktop
        let build = machine_admission_refusal("ssh", &["twn-desktop-liam".to_string(), "cargo build --release".to_string()]).unwrap();
        assert!(build.contains("no builds"), "{build}");
        // allow: reads on the desktop
        assert!(machine_admission_refusal("ssh", &["twn-desktop-liam".to_string(), "journalctl --list-boots".to_string()]).is_none());
        // deny: a model run without a lease
        let no_lease = machine_admission_refusal(
            "ssh",
            &["twn-desktop-liam".to_string(), "llama-server -m model.gguf".to_string()],
        )
        .unwrap();
        assert!(no_lease.contains("no machine lease"), "{no_lease}");
        // deny: lease present, scope below the floor
        let low_scope = machine_admission_refusal(
            "ssh",
            &["twn-desktop-liam".to_string(), "systemd-run --scope -p MemoryMax=11G nice -n 10 llama-bench --lease l1 --watcher".to_string()],
        )
        .unwrap();
        assert!(low_scope.contains("14 GiB floor"), "{low_scope}");
        // deny: lease present, no MemorySwapMax=0
        let swap = machine_admission_refusal(
            "ssh",
            &["twn-desktop-liam".to_string(), "systemd-run --scope -p MemoryMax=15G nice -n 10 llama-bench --lease l1 --watcher".to_string()],
        )
        .unwrap();
        assert!(swap.contains("MemorySwapMax=0"), "{swap}");
        // allow: a lease-marked, guarded desktop run
        assert!(machine_admission_refusal(
            "ssh",
            &[
                "twn-desktop-liam".to_string(),
                "systemd-run --scope -p MemoryMax=15G -p MemorySwapMax=0 nice -n 10 llama-bench --lease l1 --watcher".to_string(),
            ],
        )
        .is_none());
        // deny: too many jobs
        let jobs = machine_admission_refusal(
            "ssh",
            &[
                "twn-desktop-liam".to_string(),
                "systemd-run --scope -p MemoryMax=15G -p MemorySwapMax=0 nice -n 10 llama-bench -j 8 --lease l1 --watcher".to_string(),
            ],
        )
        .unwrap();
        assert!(jobs.contains("at most 4 jobs"), "{jobs}");
        // deny: nice token present but wrong value (`nice 100` is not nice 10; an unrelated 10 elsewhere does not satisfy)
        let nice_bad = machine_admission_refusal(
            "ssh",
            &[
                "twn-desktop-liam".to_string(),
                "systemd-run --scope -p MemoryMax=15G -p MemorySwapMax=0 nice 100 llama-bench --lease l1 --watcher".to_string(),
            ],
        )
        .unwrap();
        assert!(nice_bad.contains("does not say `nice 10`"), "{nice_bad}");
        // allow: the adjustment form
        assert!(machine_admission_refusal(
            "ssh",
            &[
                "twn-desktop-liam".to_string(),
                "systemd-run --scope -p MemoryMax=15G -p MemorySwapMax=0 nice -10 llama-bench --lease l1 --watcher".to_string(),
            ],
        )
        .is_none());
    }
}
