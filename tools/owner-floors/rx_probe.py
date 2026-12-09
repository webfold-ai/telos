#!/usr/bin/env python3
"""R-X probe driver for the Orca item 308 hook install (lane sweep-308-hook-install).

The driver holds NO row text. Every payload is read at run time from
  * telos-harness/tests/r_x_table.tsv            (mode: table)
  * a line range of telos-harness/tests/r_x_table.rs, string literals only (mode: lines)
  * the item record `orca bot item show 308`, one named event (mode: item)
  * a file named on the command line (mode: file; for bisecting one payload)
and results are reported by row / line number only.

The two seams are reproduced exactly as telos-hook/tests/r_x_table.rs drives them (lines 60-110):
  gate : argv `gate`, stdin {"tool_name": T, "tool_input": I, "cwd": <home>/work, "session_id": "r-x-table"}
  pi   : argv `harness check --runtime pi --tool bash|write --input <I plus a cwd field>`
with a cleared environment (PATH, HOME=<fixture>, TELOS_HARNESS_GATE=off) and cwd <home>/work, where the
fixture holds work/.git/config with a synthetic origin URL.
"""
import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
TSV = ROOT / "telos-harness" / "tests" / "r_x_table.tsv"
TAG = "[owner-floor R-X]"
FIXTURE_CONFIG = '[core]\n bare = false\n[remote "origin"]\n url = https://example.invalid/synthetic/r-x-table.git\n'


def rows(path=TSV):
    """(want, tool, payload) per non-comment, non-blank line; a Bash row unescapes \\n and \\t like the Rust test."""
    out = []
    for raw in Path(path).read_text().splitlines():
        if not raw.strip() or raw.startswith("#"):
            continue
        code, tool, payload = raw.split("\t", 2)
        tool = tool.strip()
        if tool == "Bash":
            payload = payload.replace("\\n", "\n").replace("\\t", "\t")
        out.append((int(code.strip()), tool, payload))
    return out


def input_of(tool, payload):
    if tool == "Bash":
        return {"command": payload}
    return json.loads(payload)


def fixture(base):
    home = Path(base)
    (home / "work" / ".git").mkdir(parents=True, exist_ok=True)
    (home / "work" / ".git" / "config").write_text(FIXTURE_CONFIG)
    return home


def compact(v):
    return json.dumps(v, separators=(",", ":"))


def run(binary, home, args, stdin=None):
    env = {"PATH": "/usr/bin:/bin", "HOME": str(home), "TELOS_HARNESS_GATE": "off"}
    p = subprocess.run([str(binary)] + args, input=(stdin or "").encode(), capture_output=True, env=env, cwd=str(home / "work"), timeout=60)
    text = p.stdout.decode(errors="replace") + p.stderr.decode(errors="replace")
    return p.returncode, text


def via_gate(binary, home, tool, payload):
    body = compact({"tool_name": tool, "tool_input": input_of(tool, payload), "cwd": str(home / "work"), "session_id": "r-x-table"})
    return run(binary, home, ["gate"], body)


def via_pi(binary, home, tool, payload):
    inp = input_of(tool, payload)
    if isinstance(inp, dict):
        inp["cwd"] = str(home / "work")
    tool_arg = "bash" if tool == "Bash" else "write"
    return run(binary, home, ["harness", "check", "--runtime", "pi", "--tool", tool_arg, "--input", compact(inp)])


def both(binary, home, tool, payload):
    g, gt = via_gate(binary, home, tool, payload)
    p, pt = via_pi(binary, home, tool, payload)
    return {"gate": g, "pi": p, "gate_tag": TAG in gt, "pi_tag": TAG in pt, "gate_text": gt, "pi_text": pt}


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def write_payload(content):
    return compact({"file_path": "/repo/work/brief.md", "content": content})


def literals(path, lo, hi):
    """String literals on lines lo..hi (1-based, inclusive) of a Rust source file, unescaped like the Rust test."""
    out = []
    for n, line in enumerate(Path(path).read_text().splitlines(), start=1):
        if n < lo or n > hi:
            continue
        for m in re.finditer(r'"((?:[^"\\]|\\.)*)"', line):
            out.append((n, m.group(1).replace("\\n", "\n").replace('\\"', '"').replace("\\\\", "\\")))
    return out


def item_phrases(event_id, window=60):
    """The single-quoted phrases of one event of `orca bot item show 308`, with the verdict word that follows."""
    text = subprocess.run(["orca", "bot", "item", "show", "308"], capture_output=True, text=True, timeout=120).stdout
    lines = text.splitlines()
    idx = [i for i, l in enumerate(lines) if l.startswith(event_id + " ")]
    if not idx:
        raise SystemExit(f"event {event_id} not found in the item record")
    i = idx[0] + 1
    body = [lines[idx[0]][len(event_id):]]
    while i < len(lines) and not re.match(r"^e\d+ ", lines[i]):
        body.append(lines[i])
        i += 1
    ev = "\n".join(body)
    out = []
    for m in re.finditer(r"(?<![\w])'([^'\n]{3,120})'(?!\w)", ev):
        phrase = m.group(1)
        after = ev[m.end(): m.end() + window]
        w = re.search(r"\b(refused|allowed)\b", after)
        if w:
            out.append((phrase, 2 if w.group(1) == "refused" else 0))
    return out


def report(out, line):
    print(line)
    if out is not None:
        out.write(line + "\n")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["table", "lines", "item", "file", "sha", "piedit", "audit"])
    ap.add_argument("--row", type=int, default=1, help="piedit mode: the Write row whose content becomes newText")
    ap.add_argument("--bin", action="append", default=[], help="binary label=path; repeatable (first = live, second = next)")
    ap.add_argument("--home", default=str(ROOT / "work" / ".probe" / "home"))
    ap.add_argument("--out")
    ap.add_argument("--file")
    ap.add_argument("--tool", default="write")
    ap.add_argument("--src", default=str(ROOT / "telos-harness" / "tests" / "r_x_table.rs"))
    ap.add_argument("--lo", type=int, default=93)
    ap.add_argument("--hi", type=int, default=125)
    ap.add_argument("--event", default="e7588")
    ap.add_argument("--want", action="append", default=[], help="lines mode: LINE=CODE expectation overrides")
    ap.add_argument("--verbose", action="store_true", help="also print the first line of each refusal text")
    a = ap.parse_args()

    home = fixture(a.home)
    bins = []
    for spec in a.bin:
        label, path = spec.split("=", 1)
        bins.append((label, path))
    out = open(a.out, "w") if a.out else None

    if a.mode == "sha":
        for label, path in bins:
            report(out, f"{label}: sha256={sha256(path)} size={Path(path).stat().st_size} path={path}")
        return

    if a.mode == "table":
        for seam in ("gate", "pi"):
            report(out, f"== seam {seam}: rows from {TSV.relative_to(ROOT)} ({len(rows())} rows)")
            for n, (want, tool, payload) in enumerate(rows(), start=1):
                cells = {}
                for label, path in bins:
                    r = both(path, home, tool, payload)
                    cells[label] = r
                nxt = cells.get("next") or cells.get("live")
                live = cells.get("live")
                tag = "yes" if nxt[seam + "_tag"] else "no"
                ltag = "yes" if live and live[seam + "_tag"] else "no"
                livec = live[seam] if live else "-"
                report(out, f"row {n}: want={want} live={livec} next={nxt[seam]} tag={tag} livetag={ltag} tool={tool}")
                if a.verbose and nxt[seam] == 2:
                    report(out, f"    next-text: {nxt[seam + '_text'].splitlines()[0][:200] if nxt[seam + '_text'].splitlines() else ''}")
        return

    if a.mode == "lines":
        want = dict(kv.split("=") for kv in a.want)
        want = {int(k): int(v) for k, v in want.items()}
        report(out, f"== literals on lines {a.lo}-{a.hi} of {Path(a.src).relative_to(ROOT)} as Write payloads")
        for n, lit in literals(a.src, a.lo, a.hi):
            cells = {label: both(path, home, "Write", write_payload(lit)) for label, path in bins}
            nxt = cells.get("next") or cells.get("live")
            live = cells.get("live")
            tag = "yes" if nxt["gate_tag"] else "no"
            report(out, f"line {n}: want={want.get(n, 'n/a')} gate={nxt['gate']} pi={nxt['pi']} tag={tag} live_gate={live['gate'] if live else '-'} live_pi={live['pi'] if live else '-'}")
        return

    if a.mode == "item":
        report(out, f"== phrases named in event {a.event} of item 308 as Write payloads")
        for k, (phrase, want) in enumerate(item_phrases(a.event), start=1):
            cells = {label: both(path, home, "Write", write_payload(phrase)) for label, path in bins}
            nxt = cells.get("next") or cells.get("live")
            live = cells.get("live")
            tag = "yes" if nxt["gate_tag"] else "no"
            report(out, f"phrase {k}: want={want} gate={nxt['gate']} pi={nxt['pi']} tag={tag} live_gate={live['gate'] if live else '-'} live_pi={live['pi'] if live else '-'}")
            if a.verbose and nxt["gate"] == 2:
                report(out, f"    next-text: {nxt['gate_text'].splitlines()[0][:200] if nxt['gate_text'].splitlines() else ''}")
        return

    if a.mode == "piedit":
        # The Pi `edit` tool spells its text oldText/newText; this measures whether the seam reads those keys at all.
        want, tool, payload = rows()[a.row - 1]
        content = json.loads(payload)["content"]
        inp = compact({"path": "/repo/work/brief.md", "oldText": "x", "newText": content, "cwd": str(home / "work")})
        for label, path in bins:
            code, text = run(path, home, ["harness", "check", "--runtime", "pi", "--tool", "edit", "--input", inp])
            report(out, f"pi-edit row {a.row}: want={want} {label}={code} tag={'yes' if TAG in text else 'no'}")
        return

    if a.mode == "audit":
        # How many audit lines the refused calls wrote under the fixture HOME (default path), by event.
        p = Path(a.home) / ".local" / "state" / "telos" / "audit.jsonl"
        if not p.exists():
            report(out, f"audit: no file at {p}")
            return
        events = {}
        for line in p.read_text().splitlines():
            try:
                e = json.loads(line).get("event")
            except Exception:
                e = "unparseable"
            events[e] = events.get(e, 0) + 1
        report(out, f"audit: {p} lines={sum(events.values())} events={events}")
        return

    if a.mode == "file":
        payload = Path(a.file).read_text()
        payload = payload[:-1] if payload.endswith("\n") and a.tool == "bash" else payload
        for label, path in bins:
            g, gt = via_gate(path, home, a.tool.capitalize() if a.tool == "write" else "Bash", payload)
            p, pt = via_pi(path, home, a.tool.capitalize() if a.tool == "write" else "Bash", payload)
            report(out, f"{label}: gate={g} pi={p} gate_tag={TAG in gt} pi_tag={TAG in pt}")
            report(out, f"    gate-text: {gt.splitlines()[0][:240] if gt.splitlines() else ''}")
            report(out, f"    pi-text:   {pt.splitlines()[0][:240] if pt.splitlines() else ''}")


if __name__ == "__main__":
    main()
