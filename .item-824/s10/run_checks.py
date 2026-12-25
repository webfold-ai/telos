#!/usr/bin/env python3
"""Run the S10 checks: freeze, generate, model-check, mutate, diagram.

The heavy half runs where the toolchain is (the estate container): this script
copies the spec to SEAM_HOST (an ssh target) and runs `remote_check.sh` there
through the container, then brings the logs and the checked state graphs back.

Env / flags:
  --host        ssh target, e.g. root@10.0.101.3          (default: run locally)
  --pct         Proxmox CT id to run inside, e.g. 8300    (default: none)
  --work        work directory on the remote, e.g. /root/s10/seam
  --everystate  path to the everystate binary on the remote

Nothing is built here. A run with no host and no everystate is refused rather
than silently skipped.
"""

from __future__ import annotations

import argparse
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
FILES = ["Seam.tla", "Seam.cfg", "mutants", "mutants.tsv", "remote_check.sh"]


def run(cmd: list[str], **kw) -> subprocess.CompletedProcess:
    print("+", " ".join(cmd), file=sys.stderr)
    return subprocess.run(cmd, check=False, **kw)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--host", default=None)
    ap.add_argument("--pct", default=None)
    ap.add_argument("--work", default="/root/s10/seam")
    ap.add_argument("--everystate", default="/root/s10/target-everystate/debug/everystate")
    args = ap.parse_args()

    # 1. The statements still match the seam source.
    r = run([sys.executable, str(HERE / "freeze.py"), "--check"])
    if r.returncode != 0:
        return r.returncode
    # 2. The machine's configuration is regenerated from them.
    r = run([sys.executable, str(HERE / "generate.py")])
    if r.returncode != 0:
        return r.returncode

    # 3. Copy the checked machine to where everystate runs.
    with tempfile.TemporaryDirectory() as td:
        tar = Path(td) / "seam.tar"
        with tarfile.open(tar, "w") as t:
            for name in FILES:
                t.add(HERE / name, arcname=name)
        if args.host:
            pct = f"pct exec {args.pct} -- " if args.pct else ""
            # One foreground session: mkdir, then stream the tar in, then check.
            run(["ssh", args.host, f"{pct}bash -lc 'mkdir -p {args.work}'"])
            cat = subprocess.Popen(["cat", str(tar)], stdout=subprocess.PIPE)
            r = run(["ssh", args.host, f"{pct}bash -lc 'tar -C {args.work} -xf -'"], stdin=cat.stdout)
            cat.wait()
            if r.returncode != 0:
                return r.returncode
            r = run(
                [
                    "ssh",
                    args.host,
                    f"{pct}bash -lc 'cd {args.work} && EVERYSTATE_BIN={args.everystate} "
                    f"SEAM_WORK={args.work} bash remote_check.sh'",
                ]
            )
            rc = r.returncode
            # 4. Bring the logs and the checked graphs back.
            out = HERE / "out"
            out.mkdir(exist_ok=True)
            (out / "mutants").mkdir(exist_ok=True)
            (out / "diagrams").mkdir(exist_ok=True)
            for name in ["base.log"] + [f"mutants/{p}.log" for p in _controls()] + [
                f"{v}.json" for v in ("stage", "auditPath", "exemption", "monitors")
            ]:
                with open(out / name, "wb") as f:
                    c = subprocess.run(
                        ["ssh", args.host, f"{pct}bash -lc 'cat {args.work}/{name}'"], stdout=f
                    )
                if c.returncode != 0:
                    print(f"could not fetch {name}", file=sys.stderr)
                    rc = 1
        else:
            if not Path(args.everystate).exists():
                print(
                    "no --host and no everystate binary: refusing to report a check that did not run",
                    file=sys.stderr,
                )
                return 2
            import os
            env = dict(os.environ, EVERYSTATE_BIN=args.everystate, SEAM_WORK=str(HERE))
            r = run(["bash", str(HERE / "remote_check.sh")], cwd=HERE, env=env)
            rc = r.returncode

    # 5. Diagrams come from the checked graphs only.
    graphs = sorted((HERE / "out").glob("*.json"))
    if graphs:
        run(
            [sys.executable, str(HERE / "diagram.py"), *map(str, graphs), "--dir", str(HERE / "diagrams")]
        )
    print("checks passed" if rc == 0 else "CHECKS FAILED", file=sys.stderr)
    return rc


def _controls() -> list[str]:
    return [line.split("\t")[0] for line in (HERE / "mutants.tsv").read_text().splitlines() if line]


if __name__ == "__main__":
    raise SystemExit(main())
