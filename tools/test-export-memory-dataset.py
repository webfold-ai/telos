#!/usr/bin/env python3
"""Exercise Telos entry point with a real native iotaDB server and synthetic reviewed memory."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def main():
    iota = Path(sys.argv[1]).resolve()
    binary = str(Path(sys.argv[2]).resolve())
    spec = importlib.util.spec_from_file_location("native_fixture", iota / "scripts/test-publish-memory.py")
    fixture = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(fixture)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        token = fixture.mint(binary, root, "telos", "demo/telos-memory")
        child, hub = fixture.start(binary, root)
        try:
            body = "reviewed synthetic Telos memory"
            source = root / "memory.jsonl"
            source.write_bytes(fixture.p.canonical({"memory_id":"fixture", "kind":"fact",
                "scope":"project:fixture", "body":body, "body_hash":hashlib.sha256(body.encode()).hexdigest(),
                "status":"active"}))
            command = [sys.executable, str(Path(__file__).with_name("export-memory-dataset.py")),
                       "--publisher", str(iota / "scripts/publish-memory.py"),
                       "--hub-origin", hub, "--dataset", "demo/telos-memory", "--source-id", "fixture",
                       "--reviewed-sha256", fixture.p.sha_file(source), "--approved-export",
                       "--memory-file", str(source), "--include-history"]
            env = dict(os.environ, HUB_TOKEN=token)
            # Fixture talks exclusively to loopback; do not inherit proxy settings.
            for key in tuple(env):
                if key.lower().endswith("_proxy"):
                    env.pop(key)
            first = json.loads(subprocess.check_output(command, env=env))
            replay = json.loads(subprocess.check_output(command, env=env))
            assert first["changed"] and not replay["changed"] and first["revision"] == replay["revision"]
            assert fixture.HfApi(endpoint=hub,token=token).dataset_info("demo/telos-memory").sha == first["revision"]
            assert subprocess.run(command[:-1], env=env, capture_output=True).returncode != 0
        finally:
            child.kill()
            child.wait()
    print("PASS Telos entry point -> stock Hub -> native iotaDB; replay, explicit history approval")


if __name__ == "__main__":
    main()
