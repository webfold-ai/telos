//! `telos-hook drift-check` — the mechanical R-O gate over a branch: merge-base age against the
//! base ref, purged dependencies re-introduced, duplicate modules, evidence with no claim row,
//! evidence left unpushed. PROPOSAL STATUS (AUTO-002, TELOS-RD-008): binding when the owner
//! merges the F7 rules proposal (`docs/proposals/F7-RULES.md`).
//!
//! This is the I/O half; the judgement is the pure [`telos_harness::drift::analyse`]. Exit 2 when
//! any finding denies, 0 otherwise, 1 on an unusable invocation. Wire it as a pre-push git hook
//! or a CI job on lane pull requests:
//!
//! ```sh
//! telos-hook drift-check --base origin/main --deny-dep iotadb --claims paper/CLAIMS.yaml
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};
use telos_harness::drift::{analyse, any_deny, receipt_ish, DriftInput, DEFAULT_MAX_BEHIND};

const USAGE: &str = "\
telos-hook drift-check — the R-O drift and ownership gate over the current branch.

Usage: telos-hook drift-check [options]
  --repo <dir>             the repository (default: the working directory)
  --base <ref>             the base ref (default: origin/main)
  --pushed <ref>           the ref evidence must resolve on (default: the upstream, else the base)
  --max-behind <N>         staleness bound in commits (default: 0 — rebase before the PR)
  --deny-dep <crate>       a purged crate the branch must not re-introduce (repeatable)
  --claims <file>          the claim register; added evidence paths must be referenced in it
  --body <file>            a PR body or done claim; its receipt paths must resolve on the pushed ref
  --allow-duplicate <path> an accepted duplicate (names the base path or the added path)
Exit codes: 0 no denying finding · 1 unusable invocation · 2 a finding denies.";

struct Opts {
    repo: PathBuf,
    base: String,
    pushed: Option<String>,
    max_behind: u32,
    denylist: Vec<String>,
    claims: Option<PathBuf>,
    body: Option<PathBuf>,
    allow_duplicates: Vec<String>,
}

fn opts(argv: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        repo: std::env::current_dir().map_err(|e| e.to_string())?,
        base: "origin/main".into(),
        pushed: None,
        max_behind: DEFAULT_MAX_BEHIND,
        denylist: vec![],
        claims: None,
        body: None,
        allow_duplicates: vec![],
    };
    let mut i = 0;
    while i < argv.len() {
        let a = argv[i].as_str();
        match a {
            "--help" | "-h" => return Err(USAGE.into()),
            "--repo" => o.repo = argv.get(i + 1).ok_or("--repo needs a dir")?.into(),
            "--base" => o.base = argv.get(i + 1).ok_or("--base needs a ref")?.clone(),
            "--pushed" => o.pushed = Some(argv.get(i + 1).ok_or("--pushed needs a ref")?.clone()),
            "--max-behind" => {
                o.max_behind = argv
                    .get(i + 1)
                    .ok_or("--max-behind needs a number")?
                    .parse()
                    .map_err(|_| "--max-behind needs a number")?;
            }
            "--deny-dep" => o.denylist.push(argv.get(i + 1).ok_or("--deny-dep needs a crate")?.clone()),
            "--claims" => o.claims = Some(argv.get(i + 1).ok_or("--claims needs a file")?.into()),
            "--body" => o.body = Some(argv.get(i + 1).ok_or("--body needs a file")?.into()),
            "--allow-duplicate" => {
                o.allow_duplicates
                    .push(argv.get(i + 1).ok_or("--allow-duplicate needs a path")?.clone());
            }
            other => return Err(format!("unknown flag {other}\n{USAGE}")),
        }
        i += if matches!(a, "--repo" | "--base" | "--pushed" | "--max-behind" | "--deny-dep" | "--claims" | "--body" | "--allow-duplicate") {
            2
        } else {
            1
        };
    }
    Ok(o)
}

fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .map_err(|e| format!("git unavailable: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Receipt-like path tokens mentioned in free text (a PR body, a done claim).
fn body_receipt_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || matches!(c, '`' | '"' | '\'' | '(' | ')' | '[' | ']' | ',' | ';' | ':' | '<' | '>')) {
        let t = token.trim();
        if t.contains('/') && receipt_ish(t) && !out.iter().any(|x: &String| x == t) {
            out.push(t.to_string());
        }
    }
    out
}

/// Gather everything the pure analysis judges.
fn gather(o: &Opts) -> Result<DriftInput, String> {
    let repo = &o.repo;
    git(repo, &["rev-parse", "--verify", &format!("{}^{{commit}}", o.base)])
        .map_err(|e| format!("base ref `{}` does not resolve: {e}", o.base))?;
    let merge_base = git(repo, &["merge-base", &o.base, "HEAD"]).map_err(|e| format!("no merge base with `{}`: {e}", o.base))?;
    let behind: u32 = git(repo, &["rev-list", "--count", &format!("HEAD..{}", o.base)])?
        .parse()
        .map_err(|e| format!("rev-list count: {e}"))?;
    let base_ts: u64 = git(repo, &["show", "-s", "--format=%ct", &merge_base])?
        .parse()
        .map_err(|e| format!("merge-base date: {e}"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
    let age_days = ((now.saturating_sub(base_ts)) / 86400) as u32;

    let added: Vec<String> = git(
        repo,
        &["diff", "--name-only", "--diff-filter=A", &merge_base, "HEAD"],
    )?
    .lines()
    .filter(|l| !l.trim().is_empty())
    .map(str::to_string)
    .collect();

    let added_dep_lines: Vec<String> = git(
        repo,
        &["diff", "-U0", &merge_base, "HEAD", "--", "**/Cargo.toml", "Cargo.toml"],
    )?
    .lines()
    .filter(|l| l.starts_with('+') && !l.starts_with("+++"))
    .map(str::to_string)
    .collect();

    // the duplicate-module heuristic: a file the branch adds whose NAME the base already holds
    let mut base_by_name: BTreeMap<String, String> = BTreeMap::new();
    for p in git(repo, &["ls-tree", "-r", "--name-only", &merge_base])?.lines() {
        if let Some(name) = p.rsplit('/').next() {
            base_by_name.entry(name.to_string()).or_insert_with(|| p.to_string());
        }
    }
    let mut duplicates = Vec::new();
    for added_path in &added {
        if let Some(name) = added_path.rsplit('/').next() {
            if let Some(base_path) = base_by_name.get(name) {
                if base_path != added_path {
                    duplicates.push((added_path.clone(), base_path.clone()));
                }
            }
        }
    }

    // claim rows: every added receipt-ish path must be referenced by the claims register
    let claims_text = o
        .claims
        .as_ref()
        .map(|p| std::fs::read_to_string(p).map_err(|e| format!("claims file {}: {e}", p.display())))
        .transpose()?;
    let mut unregistered_receipts = Vec::new();
    if let Some(text) = &claims_text {
        for p in added.iter().filter(|p| receipt_ish(p)) {
            let name = p.rsplit('/').next().unwrap_or(p);
            if !text.contains(p) && !text.contains(name) {
                unregistered_receipts.push(p.clone());
            }
        }
    }

    // unpushed evidence: receipt-ish paths must resolve on the pushed ref
    let pushed = match (&o.pushed, git(repo, &["rev-parse", "--abbrev-ref", "HEAD@{upstream}"])) {
        (Some(r), _) => r.clone(),
        (None, Ok(up)) if !up.is_empty() => up,
        (None, _) => o.base.clone(),
    };
    let mut candidates: Vec<String> = added.iter().filter(|p| receipt_ish(p)).cloned().collect();
    if let Some(body) = &o.body {
        let text = std::fs::read_to_string(body).map_err(|e| format!("body file {}: {e}", body.display()))?;
        for p in body_receipt_paths(&text) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }
    let mut unpushed_receipts = Vec::new();
    for p in candidates {
        if git(repo, &["cat-file", "-e", &format!("{pushed}:{p}")]).is_err() {
            unpushed_receipts.push(p);
        }
    }

    Ok(DriftInput {
        behind_main: behind,
        merge_base_age_days: age_days,
        max_behind: o.max_behind,
        denylist: o.denylist.clone(),
        added_dep_lines,
        duplicates,
        allow_duplicates: o.allow_duplicates.clone(),
        unregistered_receipts,
        unpushed_receipts,
    })
}

pub fn run(argv: &[String]) -> ExitCode {
    let o = match opts(argv) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("telos-hook drift-check: {msg}");
            return if msg.trim() == USAGE.trim() { ExitCode::SUCCESS } else { ExitCode::from(1) };
        }
    };
    let input = match gather(&o) {
        Ok(i) => i,
        Err(e) => {
            // fail closed: a branch the gate cannot judge does not pass
            eprintln!("[owner-floor R-O drift-check] cannot judge the branch: {e}");
            return ExitCode::from(2);
        }
    };
    // the claim-row clause is stated fail-open when no register is supplied: it is skipped, visibly
    if o.claims.is_none() {
        println!("[owner-floor R-O claims] claims clause skipped (no --claims register supplied): the claim-row clause is not judged on this run.");
    }
    let findings = analyse(&input);
    for f in &findings {
        println!("{}", f.message);
    }
    if any_deny(&findings) {
        eprintln!("drift-check: REFUSED (exit 2) — resolve the findings above and re-run.");
        ExitCode::from(2)
    } else {
        println!("drift-check: ok");
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_extraction() {
        let text = "receipt at bench/moe-tier/moe_tier_bench.md and `evidence/X-1/RESULTS.md`; see src/main.rs";
        assert_eq!(
            body_receipt_paths(text),
            vec!["bench/moe-tier/moe_tier_bench.md", "evidence/X-1/RESULTS.md"]
        );
    }
}
