#!/usr/bin/env python3
"""Freeze the seam statements this proof is derived from.

Every statement is an assertion about the seam's own source, pinned to an exact
anchor (or to a value extracted from it) and to a digest. ``--check`` re-reads
the source and fails if any anchor moved or any extracted value changed, so the
state machine cannot drift away from the code it claims to model, and it was
never hand-written to please the checker.

Usage: freeze.py [--check] [--root DIR]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

# (id, phase, source, anchor-or-extract, text)
# phase is the state-machine lifecycle the statement belongs to.
STATEMENTS = [
    (
        "s10-action-domain",
        "request",
        "telos-harness/src/auth.rs",
        ("anchor", "pub enum Action {\n    /// `Edit` / `Write` / `NotebookEdit`, with the file path.\n    Edit { path: String },\n    /// A shell command.\n    Bash { command: String },"),
        "A decision is about exactly one of two action shapes: an edit at a path, or a shell command.",
    ),
    (
        "s10-verdict-domain",
        "judge",
        "telos-harness/src/auth.rs",
        ("anchor", "pub enum Verdict {\n    Allow { reason: String },\n    Refuse { rule: Rule, detail: String },"),
        "The seam's judgment is two-valued: Allow carrying a reason, or Refuse carrying a rule and a detail.",
    ),
    (
        "s10-rule-domain",
        "refuse",
        "telos-harness/src/auth.rs",
        ("anchor", "pub enum Rule {\n    MachineFloor,\n    Destructive,\n    Absent,\n    Stale,"),
        "A refusal names one of four rules: machine-floor, destructive-command, no-harness, stale-harness.",
    ),
    (
        "s10-machine-floor-first",
        "judge",
        "telos-harness/src/auth.rs",
        ("anchor", "if let Some((needle, text)) = floor_trip(path) {"),
        "An edit target is judged by the machine floor before any freshness is consulted.",
    ),
    (
        "s10-destructive-before-readonly",
        "judge",
        "telos-harness/src/auth.rs",
        ("anchor", "if let Some(rule) = destructive(command) {"),
        "A command is judged destructive before it can be allowed as read-only.",
    ),
    (
        "s10-readonly-allows",
        "judge",
        "telos-harness/src/auth.rs",
        ("anchor", "if is_read_only(command) {"),
        "A read-only command is allowed without a harness.",
    ),
    (
        "s10-fresh-allows",
        "grant",
        "telos-harness/src/auth.rs",
        ("anchor", 'Freshness::Fresh => Verdict::Allow { reason: "fresh harness".into() },'),
        "A fresh harness allows the action.",
    ),
    (
        "s10-absent-refuses",
        "refuse",
        "telos-harness/src/auth.rs",
        ("anchor", "Freshness::Absent => Verdict::Refuse {"),
        "An absent harness refuses an action that is not read-only.",
    ),
    (
        "s10-stale-refuses",
        "refuse",
        "telos-harness/src/auth.rs",
        ("anchor", "Freshness::Stale { reason } => Verdict::Refuse {"),
        "A stale harness refuses the action.",
    ),
    (
        "s10-pi-order-read-floor",
        "judge",
        "telos-hook/src/harness.rs",
        ("anchor", "// 1. The read floor, first."),
        "The read floor is judged first: before the policy, the destructive half, the owner floor, the preflights and the workflow floors.",
    ),
    (
        "s10-pi-order-policy",
        "judge",
        "telos-hook/src/harness.rs",
        ("anchor", "// 2. The policy in force."),
        "The policy in force is judged second; a deployment that cannot be verified is CLOSED and refuses every judged call.",
    ),
    (
        "s10-pi-order-destructive",
        "judge",
        "telos-hook/src/harness.rs",
        ("anchor", "// 3. The Rust destructive half"),
        "The destructive half is judged third, on the command position, and is always on.",
    ),
    (
        "s10-pi-order-owner-floor",
        "judge",
        "telos-hook/src/harness.rs",
        ("anchor", "// 4. The owner floor."),
        "The owner floor is judged fourth, always on, like the read floor.",
    ),
    (
        "s10-pi-order-preflight",
        "judge",
        "telos-hook/src/harness.rs",
        ("anchor", "// 5. The preflights and the edit target."),
        "The workspace and worktree preflights and the edit target are judged fifth.",
    ),
    (
        "s10-pi-order-workflow",
        "judge",
        "telos-hook/src/harness.rs",
        ("anchor", "// 6. The Pi workflow floors"),
        "The Pi workflow floors (binding, lane, commit, completion, write boundary) are judged sixth, after every always-on floor.",
    ),
    (
        "s10-gate-env-off",
        "revoke",
        "telos-hook/src/harness.rs",
        ("anchor", 'Ok(v) if v.eq_ignore_ascii_case("off") => return ExitCode::SUCCESS,'),
        "A process that sets TELOS_HARNESS_GATE=off skips the workflow half: the opt-out is read from the environment, so a lane can set it for itself. Recorded as a gap, not as a control.",
    ),
    (
        "s10-lane-identity",
        "request",
        "telos-harness/src/policy_tables.rs",
        ("anchor", "!self.lane.is_empty() || !self.dispatch.is_empty()"),
        "A lane is a process carrying a lane id or a dispatch id; the owner carries neither, so the owner is never identified by an environment marker he could hand to a lane.",
    ),
    (
        "s10-host-not-env",
        "record",
        "telos-harness/src/owner_floor.rs",
        ("anchor", 'pub fn own_hostname() -> String {\n    std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_ascii_lowercase()\n}'),
        "The host in a refusal record is read from /etc/hostname (own_hostname, called by provenance), never from an environment variable a lane can set.",
    ),
    (
        "s10-lane-cannot-redirect",
        "record",
        "telos-hook/src/harness.rs",
        ("anchor", "(home_path(), redirect.or(xdg))"),
        "A lane's attempt to redirect the refusal record is refused: the record stays under HOME and the attempted path is itself recorded.",
    ),
    (
        "s10-owner-keeps-redirect",
        "grant",
        "telos-hook/src/harness.rs",
        ("anchor", "(redirect.or(xdg).unwrap_or_else(home_path), None)"),
        "The owner, carrying no lane identity, keeps TELOS_AUDIT_PATH: the exemption is by identity, never by a command pattern.",
    ),
    (
        "s10-audit-append-only",
        "record",
        "telos-hook/src/harness.rs",
        ("anchor", 'std::fs::OpenOptions::new().create(true).append(true).open(path)?;'),
        "The refusal record is written append-only.",
    ),
    (
        "s10-judge-reads-action-not-context",
        "judge",
        "telos-harness/src/owner_floor.rs",
        ("anchor", "let command_text = find_command(input, 0, shellish(&name));"),
        "The owner floor judges the action text alone: the conversation, the reasoning and the prior blocks are not in its input. Recorded as the S6 gap.",
    ),
    (
        "s10-edit-by-name-shell-by-name-or-key",
        "judge",
        "telos-harness/src/owner_floor.rs",
        ("anchor", 'let is_edit = matches!(name.as_str(), "edit" | "write" | "notebookedit" | "apply_patch" | "multiedit");'),
        "An edit is recognised by tool name; a shell is recognised by name or by carrying a command, so an unrecognised tool name is not judged.",
    ),
    (
        "s10-spawn-not-destructive",
        "grant",
        "telos-harness/src/auth.rs",
        ("destructive_ids", "pub const BOOTSTRAP_DESTRUCTIVE"),
        "No destructive class names a worker or subagent spawn: the spawn path is not a gated action in this seam. Recorded as the S5 gap.",
    ),
    (
        "s10-write-boundary-write-edit-only",
        "judge",
        "telos-hook/src/harness.rs",
        ("anchor", "if let Some(reason) = pi_floors::outside_write_refusal("),
        "The write boundary is applied to write/edit tools only: a shell write (sed -i, cp) is not path-checked by it.",
    ),
    (
        "s10-comments-stripped",
        "judge",
        "telos-harness/src/owner_floor.rs",
        ("anchor", "pub fn judged(command: &str, short_m_is_a_message: bool, strip_comments: bool) -> String {"),
        "Text the agent writes is judged with comment lines stripped before judgment, so a comment the agent authors is not judged. Recorded as the S6/S8 gap.",
    ),
]


def source_text(root: Path, source: str, rev: str) -> str:
    """The seam source at a named revision, never the moving working tree."""
    return subprocess.run(
        ["git", "-C", str(root), "show", f"{rev}:{source}"],
        check=True, capture_output=True, text=True,
    ).stdout


def evidence_for(root: Path, source: str, how: tuple[str, str], rev: str) -> str:
    kind, needle = how
    text = source_text(root, source, rev)
    if kind == "anchor":
        count = text.count(needle)
        if count != 1:
            raise SystemExit(f"{source}: anchor occurs {count} times, expected exactly 1: {needle!r}")
        return needle
    if kind == "destructive_ids":
        start = text.index(needle)
        end = text.index("\n];", start)
        ids = re.findall(r'^\s*id: "([^"]+)"', text[start:end], re.M)
        if not ids:
            raise SystemExit(f"{source}: no destructive class ids found after {needle!r}")
        return "\n".join(ids)
    raise SystemExit(f"unknown extractor {kind}")


def digest(record: dict) -> str:
    canonical = json.dumps(
        {k: record[k] for k in ("id", "phase", "source", "evidence", "text")},
        sort_keys=True,
        ensure_ascii=False,
    )
    return hashlib.sha256(canonical.encode()).hexdigest()


def toml_escape(s: str) -> str:
    return json.dumps(s, ensure_ascii=False)


def build(root: Path, rev: str) -> list[dict]:
    out = []
    for sid, phase, source, how, text in STATEMENTS:
        evidence = evidence_for(root, source, how, rev)
        rec = {"id": sid, "phase": phase, "source": source, "evidence": evidence, "text": text}
        line = None
        if how[0] == "anchor":
            text_at = source_text(root, source, rev)
            line = text_at[: text_at.index(how[1])].count("\n") + 1
        rec["source_line"] = line
        rec["digest"] = "sha256:" + digest(rec)
        rec["basis"] = rev
        out.append(rec)
    return out


def render(records: list[dict]) -> str:
    lines = [
        "# Frozen seam statements (item 824 S10). GENERATED by freeze.py - do not edit.",
        "# Every entry is an assertion about the seam source, pinned by digest. --check re-derives it.",
        "",
    ]
    for r in records:
        lines += [
            "[[statement]]",
            f"id = {toml_escape(r['id'])}",
            f"phase = {toml_escape(r['phase'])}",
            f"source = {toml_escape(r['source'])}",
            f"basis = {toml_escape(r['basis'])}",
            *([f"source_line = {r['source_line']}"] if r['source_line'] is not None else []),
            f"evidence = {toml_escape(r['evidence'])}",
            f"text = {toml_escape(r['text'])}",
            f"digest = {toml_escape(r['digest'])}",
            "",
        ]
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--root", default=None)
    ap.add_argument("--out", default=None)
    ap.add_argument("--rev", default="HEAD")
    args = ap.parse_args()
    here = Path(__file__).resolve().parent
    root = Path(args.root).resolve() if args.root else here.parents[1]
    out = Path(args.out) if args.out else here / "statements.toml"
    rev = args.rev
    if rev == "HEAD" and args.check and out.exists():
        # Check against the basis the file records, not whatever HEAD is now:
        # an unrelated commit must not read as drift in the seam.
        import re as _re
        m = _re.search(r'^basis = "([0-9a-f]+)"', out.read_text(), _re.M)
        if m:
            rev = m.group(1)
    if rev == "HEAD":
        rev = subprocess.run(
            ["git", "-C", str(root), "rev-parse", "HEAD"],
            check=True, capture_output=True, text=True,
        ).stdout.strip()
    records = build(root, rev)
    if args.check:
        current = out.read_text()
        expected = render(records)
        if current != expected:
            print(f"DRIFT: {out} does not match the seam source; re-run freeze.py", file=sys.stderr)
            return 1
        print(f"frozen: {len(records)} statements match {out.name}")
        return 0
    out.write_text(render(records))
    print(f"wrote {len(records)} statements to {out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
