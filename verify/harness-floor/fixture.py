#!/usr/bin/env python3
"""Offline production-entrypoint probes. Run ONLY in the admitted private unit.

No target command is executed: destructive/read command strings are authorization
arguments. No user store, installed hook, live repository, or secret is accessed.
The caller supplies a nonexistent private fixture directory and exact release bin.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", type=Path, required=True)
    ap.add_argument("--root", type=Path, required=True)
    ap.add_argument("--output", type=Path, required=True)
    args = ap.parse_args()
    binary = args.binary.resolve(strict=True)
    root = args.root.absolute()
    root.mkdir(mode=0o700, parents=False, exist_ok=False)
    repo, home, store = (root / x for x in ("repo", "home", "store"))
    for p in (repo, home, store):
        p.mkdir()
    env = {k: os.environ[k] for k in ("PATH", "TMPDIR", "LANG") if k in os.environ}
    env.update(HOME=str(home), XDG_STATE_HOME=str(root / "state"),
               TELOS_HARNESS_DIR=str(store), TELOS_TASK_ID="floor111-fixture",
               TELOS_SESSION_ID="floor111-session", GIT_CONFIG_NOSYSTEM="1")
    results = []
    retained = 0

    def call(case, argv, expected=0, stdin=None, contains=None, decision=None):
        nonlocal retained
        p = subprocess.run([str(x) for x in argv], input=stdin, text=True,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                           cwd=repo, env=env, timeout=20, check=False)
        out, err = p.stdout, p.stderr
        retained += len(out.encode()) + len(err.encode())
        if len(out.encode()) + len(err.encode()) > 16384 or retained > 524288:
            raise RuntimeError("fixture output bound exceeded")
        ok = p.returncode == expected
        if contains is not None:
            ok = ok and contains in out + err
        if decision is not None:
            try:
                ok = ok and json.loads(out)["decision"] == decision
            except (ValueError, KeyError, TypeError):
                ok = False
        result = dict(case=case, expected_exit=expected, exit=p.returncode,
                      stdout=out, stderr=err, passed=ok)
        results.append(result)
        if not ok:
            raise AssertionError(json.dumps(result, ensure_ascii=True))
        return out

    def auth(case, kind, target, deny=False, rule=None):
        return call(case, [binary, "harness", "auth", kind, target,
                          "--repo", repo, "--task-id", "floor111-fixture",
                          "--store", store], 2 if deny else 0,
                    contains=("REFUSE [" + rule + "]") if rule else ("ALLOW" if not deny else "REFUSE"))

    def gate(case, tool, value, deny=False, cwd=str(repo), field="file_path", raw=None):
        payload = {"tool_name": tool, "tool_input": {field: value},
                   "session_id": "floor111-session"}
        if cwd is not None:
            payload["cwd"] = cwd
        if raw is not None:
            payload = raw
        return call(case, [binary, "gate"], 2 if deny else 0,
                    stdin=json.dumps(payload))

    def pi(case, tool, value=None, deny=False, cwd=str(repo), field="path", raw=None):
        payload = {field: value}
        if cwd is not None:
            payload["cwd"] = cwd
        if raw is not None:
            payload = raw
        return call(case, [binary, "harness", "check", "--runtime", "pi",
                          "--tool", tool, "--input", json.dumps(payload)],
                    2 if deny else 0, decision="deny" if deny else "allow")

    failure = None
    try:
        call("fixture-init", ["git", "init", "-q", "-b", "main"])
        call("fixture-origin", ["git", "remote", "add", "origin",
                               "https://example.invalid/fixtures/floor111"])
        (repo / "AGENTS.md").write_text("# Public fixture\n", encoding="utf-8")
        for rel in (".github/workflows", ".github/notebooks", "ordinary", "name.git"):
            (repo / rel).mkdir(parents=True, exist_ok=True)
        (repo / "ordinary-file").write_text("public marker\n", encoding="utf-8")
        (repo / ".env").write_text("PUBLIC_FIXTURE_ONLY=1\n", encoding="utf-8")
        for name, target in (("git-alias", ".git"), ("git-file-alias", ".git/config"),
                             ("github-alias", ".github"), ("dangling", "absent"),
                             ("loop-a", "loop-b"), ("loop-b", "loop-a")):
            (repo / name).symlink_to(target)
        linked = root / "linked"
        linked.mkdir()
        gitdir = root / "linked-gitdir"
        gitdir.mkdir()
        (linked / ".git").write_text("gitdir: " + str(gitdir) + "\n", encoding="utf-8")
        (linked / "git-file-alias").symlink_to(".git")
        positive = ".github/workflows/ci.yml"
        auth("absent-edit", "edit", str(repo / positive), True, "no-harness")
        gate("absent-gate", "Edit", positive, True)
        pi("pi-is-preflight-not-freshness", "edit", positive)
        call("generate", [binary, "harness", "generate", "public floor qualification fixture",
                          "--repo", repo, "--task-id", "floor111-fixture", "--store", store])
        state = json.loads(call("fresh-state", [binary, "harness", "state", "--repo", repo,
                                                "--store", store, "--json"]))
        assert state["status"] == "FRESH", state
        positives = [positive, ".github", ".gitignore", ".gitmodules", "name.git/safe",
                     "github-alias/workflows/ci.yml", ".github/new/deep/file",
                     "ordinary/../.github/workflows/ci.yml"]
        for n, rel in enumerate(positives):
            auth(f"positive-auth-{n}", "edit", str(repo / rel))
            for tool in ("Edit", "Write"):
                gate(f"positive-{tool}-{n}", tool, rel)
                gate(f"absolute-{tool}-{n}", tool, str(repo / rel), cwd=None)
            for tool in ("edit", "write"):
                pi(f"positive-pi-{tool}-{n}", tool, rel)
                pi(f"absolute-pi-{tool}-{n}", tool, str(repo / rel), cwd=None,
                   field="file_path")
        gate("notebook-positive", "NotebookEdit", ".github/notebooks/n.ipynb", field="notebook_path")
        negatives = [".git", ".git/config", "ordinary/../.git/config", "git-alias/config",
                     "git-file-alias", "git-alias/../outside", "dangling/leaf", "loop-a/leaf",
                     "ordinary-file/child", "missing-prefix/../ordinary/file",
                     ".github/workflows/token.env", "x.pem", "x.key", "x.p12", "x.pfx",
                     "credentials/file", "secrets/file", ".ssh/file", ".aws/file", ".gnupg/file",
                     ".claude/file", ".agents/file", ".config/opencode/file"]
        for n, rel in enumerate(negatives):
            auth(f"negative-auth-{n}", "edit", str(repo / rel), True, "machine-floor")
            gate(f"negative-gate-{n}", "Edit", rel, True)
            pi(f"negative-pi-{n}", "write", rel, True)
        for n, rel in enumerate((".git", ".git/config", "git-file-alias")):
            target = str(linked / rel)
            auth(f"git-file-auth-{n}", "edit", target, True, "machine-floor")
            gate(f"git-file-gate-{n}", "Write", target, True)
            pi(f"git-file-pi-{n}", "edit", target, True)
        for n, value in enumerate(("", None, 42, "bad\0name")):
            gate(f"bad-target-gate-{n}", "Edit", value, True)
            pi(f"bad-target-pi-{n}", "edit", value, True)
        for n, cwd in enumerate((None, "", "relative", 17, str(root / "absent"), str(repo / "ordinary-file"))):
            gate(f"bad-cwd-gate-{n}", "Edit", positive, True, cwd=cwd)
            pi(f"bad-cwd-pi-{n}", "write", positive, True, cwd=cwd)
        for n, fields in enumerate(({}, {"path": positive},
                                   {"file_path": positive, "path": positive},
                                   {"file_path": positive, "notebook_path": None})):
            gate(f"bad-alias-gate-{n}", "Edit", None, True,
                 raw={"tool_name": "Edit", "tool_input": fields, "cwd": str(repo)})
        for n, fields in enumerate(({}, {"notebook_path": positive},
                                   {"file_path": positive, "path": positive},
                                   {"path": positive, "file_path": None})):
            pi(f"bad-alias-pi-{n}", "edit", deny=True, raw=dict(fields, cwd=str(repo)))
        gate("notebook-wrong-field", "NotebookEdit", positive, True)
        auth("fresh-shell-auth", "bash", "printf public")
        gate("fresh-shell-gate", "Bash", "printf public", field="command")
        auth("destructive-auth", "bash", "git push --force", True, "destructive-command")
        gate("destructive-gate", "Bash", "git push --force", True, field="command")
        for n, (tool, field, value) in enumerate((("Read", "file_path", str(repo / ".env")),
                                                  ("Bash", "command", "cat " + str(repo / ".env")),
                                                  ("Bash", "command", "cat $UNKNOWN_PATH"))):
            gate(f"read-floor-gate-{n}", tool, value, True, field=field)
            pi(f"read-floor-pi-{n}", tool.lower(), value, True,
               field="path" if tool == "Read" else field)
        call("malformed-gate", [binary, "gate"], 2, stdin="{", contains="secrets-floor")
        call("malformed-pi", [binary, "harness", "check", "--runtime", "pi", "--tool", "edit",
                              "--input", "{"], 2, decision="deny")
        (repo / "AGENTS.md").write_text("# Changed public fixture\n", encoding="utf-8")
        auth("stale-edit", "edit", str(repo / positive), True, "stale-harness")
        gate("stale-gate", "Write", positive, True)
        auth("stale-shell", "bash", "printf public", True, "stale-harness")
        gate("stale-shell-gate", "Bash", "printf public", True, field="command")
        for n, rel in enumerate((".git/config", "git-alias/config", "x.key")):
            auth(f"stale-floor-auth-{n}", "edit", str(repo / rel), True, "machine-floor")
            gate(f"stale-floor-gate-{n}", "Edit", rel, True)
        assert not (repo / ".harness").exists()
    except Exception as exc:
        failure = f"{type(exc).__name__}: {exc}"
    receipt = dict(schema=1, binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                   binary_bytes=binary.stat().st_size, cases=len(results),
                   passed=sum(x["passed"] for x in results), failed=sum(not x["passed"] for x in results),
                   retained_child_output_bytes=retained, failure=failure, results=results,
                   boundary="Pi check is preflight/read floor, not keyed freshness; stable namespace required")
    args.output.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: v for k, v in receipt.items() if k != "results"}))
    return 1 if failure else 0


if __name__ == "__main__":
    sys.exit(main())
