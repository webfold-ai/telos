#!/usr/bin/env python3
"""Exercise the EXACT release updater against public private-HOME byte markers.

Synthetic references deliberately confer no authority; this is not a host install.
No candidate is executed and no real installed binary/config/store is accessed.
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
    home = root / "home"
    bin_dir = home / ".local/bin"
    bin_dir.mkdir(parents=True)
    (home / ".claude").mkdir()
    config = home / ".claude/settings.json"
    mcp = home / ".claude.json"
    config.write_bytes(b"public config marker\n")
    mcp.write_bytes(b"public mcp marker\n")
    installed = bin_dir / "telos-hook"
    previous = b"public old non-executable byte marker"
    candidate = b"public new non-executable byte marker"
    installed.write_bytes(previous)
    artifact = root / "candidate"
    artifact.write_bytes(candidate)
    sha = lambda b: hashlib.sha256(b).hexdigest()
    manifest = root / "manifest.json"
    manifest.write_text(json.dumps(dict(
        schema=1, source_sha="a" * 40, lock_sha256="b" * 64,
        toolchain="/nix/store/synthetic-toolchain-1.99.0",
        derivation="/nix/store/synthetic-qualified-target.drv",
        output="/nix/store/synthetic-qualified-target",
        binary_sha256=sha(candidate), binary_bytes=len(candidate),
        qualification_receipts=[dict(reference="synthetic-private-receipt-not-authority", sha256="c" * 64)],
        installation_decision="synthetic-private-decision-not-authority")) + "\n")
    env = {k: os.environ[k] for k in ("PATH", "TMPDIR", "LANG") if k in os.environ}
    env.update(HOME=str(home), XDG_STATE_HOME=str(root / "state"))
    base = [str(binary), "harness-update", "--home", str(home), "--artifact", str(artifact),
            "--manifest", str(manifest), "--decision-ref", "synthetic-private-decision-not-authority"]
    results = []
    failure = None
    retained = 0

    def call(case, expected, old, extra=(), contains=None):
        nonlocal retained
        p = subprocess.run(base + ["--expected-old", old] + list(extra), cwd=root, env=env,
                           capture_output=True, text=True, timeout=20, check=False)
        retained += len(p.stdout.encode()) + len(p.stderr.encode())
        if retained > 65536:
            raise RuntimeError("release updater probe output bound exceeded")
        ok = p.returncode == expected and (contains is None or contains in p.stdout + p.stderr)
        results.append(dict(case=case, expected_exit=expected, exit=p.returncode,
                            stdout=p.stdout, stderr=p.stderr, passed=ok))
        if not ok:
            raise AssertionError(json.dumps(results[-1]))

    try:
        call("release-dry-run", 0, sha(previous), ["--dry-run"], "dry-run")
        assert installed.read_bytes() == previous and len(list(bin_dir.iterdir())) == 1
        call("release-wrong-old", 2, "d" * 64)
        assert installed.read_bytes() == previous
        artifact.write_bytes(b"changed public candidate")
        call("release-changed-candidate", 2, sha(previous))
        assert installed.read_bytes() == previous
        artifact.unlink()
        call("release-missing-candidate", 2, sha(previous))
        artifact.write_bytes(candidate)
        call("release-commit-private-home", 0, sha(previous), contains="committed")
        assert installed.read_bytes() == candidate
        backup = next(bin_dir.glob(".telos-hook.backup-*"))
        assert backup.read_bytes() == previous
        receipt = next(bin_dir.glob(".telos-hook.receipt-*.json"))
        assert json.loads(receipt.read_text())["state"] == "committed"
        count = len(list(bin_dir.iterdir()))
        call("release-idempotent", 0, sha(previous), contains="unchanged")
        assert len(list(bin_dir.iterdir())) == count
        call("release-wrong-expected-on-current-candidate", 2, "d" * 64)
        assert installed.read_bytes() == candidate
        call("release-duplicate-manifest-flag", 2, sha(previous), ["--manifest", str(manifest)])
        assert config.read_bytes() == b"public config marker\n"
        assert mcp.read_bytes() == b"public mcp marker\n"
        assert not (home / ".local/state").exists()
        assert not (root / "state").exists()
    except Exception as exc:
        failure = f"{type(exc).__name__}: {exc}"
    receipt = dict(schema=1, binary_sha256=sha(binary.read_bytes()), binary_bytes=binary.stat().st_size,
                   cases=len(results), passed=sum(x["passed"] for x in results),
                   failed=sum(not x["passed"] for x in results), failure=failure,
                   retained_child_output_bytes=retained, results=results,
                   authority="synthetic private-HOME qualification only, no host installation authority")
    args.output.write_text(json.dumps(receipt, indent=2) + "\n")
    print(json.dumps({k: v for k, v in receipt.items() if k != "results"}))
    return 1 if failure else 0


if __name__ == "__main__":
    sys.exit(main())
