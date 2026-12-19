"""Exercise the shared CLI and MCP verification path using both built Telos binaries."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile


def run(hook, workspace):
    with tempfile.TemporaryDirectory() as directory:
        base = Path(directory)
        repo = base / "repo"
        repo.mkdir()
        store = base / "store"
        env = dict(os.environ, TELOS_WORKSPACE_BIN=str(workspace), CARGO_TARGET_DIR=str(base / "target"))

        def command(*args, good=True, stdin=None):
            result = subprocess.run(args, cwd=repo, env=env, input=stdin, text=True,
                                    capture_output=True, timeout=90)
            assert (result.returncode == 0) == good, (args, result.stdout, result.stderr)
            return result.stdout

        def harness(*args, good=True):
            return command(hook, "harness", *args, "--repo", repo, "--store", store,
                           "--task-id", "implementation", good=good)

        def commit():
            command("git", "add", "-A")
            command("git", "commit", "-qm", "fixture")
            return command("git", "rev-parse", "HEAD").strip()

        command("git", "init", "-qb", "main")
        command("git", "config", "user.name", "Review fixture")
        command("git", "config", "user.email", "test@example.invalid")
        command("git", "config", "commit.gpgsign", "false")
        command("git", "remote", "add", "origin", "https://example.invalid/demo/fixture.git")
        (repo / "README").write_text("review fixture\n")
        commit()
        harness("generate", "Verify the review fixture")
        assert json.loads(harness("verify", "--json").splitlines()[-1]).get("review") is None
        binding = {"task_id": "implementation", "repository": "demo/fixture", "branch": "main",
                   "pull": 7, "tenant": "demo", "agent": "source-author", "heartbeat_interval_ms": 60000,
                   "max_retries": 2, "retry_delay_ms": 0}
        config = base / "binding.json"
        config.write_text(json.dumps(binding))
        env["TELOS_REVIEW_BINDING"] = str(config)
        harness("generate", "Verify the review fixture")
        env.pop("TELOS_REVIEW_BINDING")
        harness("bind-review", "--binding", config)
        config.write_text(json.dumps(dict(binding, agent="other")))
        harness("bind-review", "--binding", config, good=False)
        harness("resume-review", good=False)  # no successful qualification yet
        harness("verify", "--json", good=False)  # zero executable checks
        harness("resume-review", good=False)

        (repo / "src").mkdir()
        (repo / "Cargo.toml").write_text('[package]\nname = "fixture"\nversion = "0.1.0"\nedition = "2021"\n')
        source = repo / "src/lib.rs"
        source.write_text('#[test]\nfn fixture() {\n    panic!("failed gate");\n}\n')
        command("cargo", "generate-lockfile", "--offline")
        commit()
        harness("generate", "Verify the review fixture")
        failed = json.loads(harness("verify", "--json", good=False).splitlines()[-1])
        assert failed["failed"] > 0 and failed.get("review") is None
        harness("resume-review", good=False)
        source.write_text('#[test]\nfn fixture() {}\n')
        harness("verify", "--json", good=False)  # dirty checkout
        head = commit()
        command("git", "switch", "-qc", "other")
        harness("verify", "--json", good=False)
        command("git", "switch", "-q", "main")
        env.pop("TELOS_REVIEW_WAKE_BIN", None)
        harness("verify", "--json", good=False)  # durable work, no configured reviewer
        env["TELOS_REVIEW_WAKE_BIN"] = "/bin/true"
        harness("verify", "--json", good=False)  # a successful wake alone proves nothing
        env["TELOS_REVIEW_WAKE_BIN"] = str(Path(__file__).resolve().parents[1] / "tools/review/orca-wake")
        env.pop("TELOS_ORCA_REVIEW_DISPATCH", None)
        harness("verify", "--json", good=False)
        wake = base / "fixture-orca"
        wake.write_text(
            "#!/usr/bin/env python3\n"
            "import json, os, subprocess, sys\n"
            "args = sys.argv[1:]\n"
            "assert args[:2] == ['orchestration','send'] and args[args.index('--to')+1] == 'dispatch:ctx_fixture'\n"
            "payload = json.loads(args[args.index('--payload')+1])\n"
            "state = os.environ['FIXTURE_REVIEW_STATE']\n"
            "tenant, repo, review = payload['tenant'], payload['repo'], payload['op']['id']\n"
            "assert payload['op']['action'] == 'claim'\n"
            "request = {'state_dir':state, 'scope':{'tenant':tenant,'repo':repo},"
            "'actor':{'task':'review-task','agent':'independent'},'command':'task_graph',"
            "'op':{'action':'claim','id':review}}\n"
            "subprocess.run([os.environ['TELOS_WORKSPACE_BIN']],input=json.dumps(request), text=True,check=True)\n")
        wake.chmod(0o700)
        env["TELOS_ORCA_REVIEW_DISPATCH"] = "ctx_fixture"
        env["TELOS_ORCA_BIN"] = str(wake)
        env["FIXTURE_REVIEW_STATE"] = str(store / "review-plans")
        resumed = json.loads(harness("resume-review"))
        receipt = json.loads(harness("verify", "--json").splitlines()[-1])
        assert resumed == receipt["review"]
        assert receipt["failed"] == 0 and len(receipt["steps"]) == 3, receipt
        rows = receipt["review"]
        assert [r["state"] for r in rows] == ["completed", "claimed"], rows
        review_id = f"review:demo/fixture#7@{head}"
        assert rows[1]["task"]["spec"]["id"] == review_id

        request = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "harness_verify", "arguments": {"repo": str(repo), "store": str(store),
                                                    "task_id": "implementation"}}}
        reply = json.loads(command(hook, "harness-mcp", stdin=json.dumps(request) + "\n"))
        assert reply["result"]["structuredContent"]["review"] == rows, reply

        def graph(agent, task, op):
            req = {"state_dir": str(store / "review-plans"), "command": "task_graph",
                   "scope": {"tenant": "demo", "repo": "demo/fixture"},
                   "actor": {"agent": agent, "task": task}, "op": op}
            return json.loads(command(workspace, stdin=json.dumps(req)))["result"]

        for agent in ("source-author", "second-reviewer"):
            assert graph(agent, "separate-session", {"action": "go", "filter": {"kind": "review"}}) == []
        assert rows[1]["task"]["owner"]["agent"] == "independent"
        pending = json.loads(harness("completion", "reconcile"))
        assert pending["state"] == "awaiting_review" and pending["review_id"] == review_id

        def record_verdict(review, verdict):
            graph("independent", "review-task", {
                "action": "complete", "generation": 1, "id": review,
                "output": {"result": verdict, "files": [{"id": "independent-receipt"}]}})

        record_verdict(review_id, "findings")
        assert json.loads(harness("completion", "reconcile"))["state"] == "awaiting_review"
        (repo / "README").write_text("corrected fixture\n")
        new_head = commit()
        harness("resume-review", good=False)
        corrected = json.loads(harness("verify", "--json").splitlines()[-1])["review"][1]
        new_id = f"review:demo/fixture#7@{new_head}"
        assert corrected["task"]["spec"]["id"] == new_id and new_id != review_id
        record_verdict(new_id, "merge_ready")
        tracker = base / "tracker"
        tracker.write_text("#!/bin/sh\nprintf '%s\n' " + """'{"state":"reconciled"}'""" + "\n")
        tracker.chmod(0o700)
        env["TELOS_COMPLETION_BIN"] = str(tracker)
        assert json.loads(harness("completion", "reconcile"))["state"] == "reconciled"
        print("CLI and MCP submitted one review, claimed once by an independent actor")
        print("Unbound, empty, failed, dirty, other-branch and conflicting binding controls passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hook", type=Path)
    parser.add_argument("workspace", type=Path)
    args = parser.parse_args()
    run(args.hook.resolve(strict=True), args.workspace.resolve(strict=True))
