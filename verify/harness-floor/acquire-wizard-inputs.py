#!/usr/bin/env python3
"""Named111 canonical authenticated SOURCE primitive, no eval/build/credential extraction.

Same gh immutable commit/tree/archive route as executed125 acquire-inputs.py.
Execute only through the approved managed canonical source acquisition route;
this is not a generic downloader or a heavy-lane/namespace launcher.
"""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import time

PINS = {
    "caretaker": ("webfold-ai/caretaker", "00f424e4dc959a073f1e1781b65106bddcfd0f60"),
    "wizard-source": ("webfold-ai/webfold-wizard", "e2791904bf8e6618dfb05b6555ee892d7bf8883e"),
    "apeiron-85": ("webfold-ai/apeiron", "85b404b8dc89903c5c588a2cd1d10bfa5b9e64bc"),
    "wirefold-19": ("webfold-ai/wirefold", "19f59c44bfe81fa80b6a976813dd0bf54c280bbb"),
}
MAX_TRANSFER = 64 * 1024 * 1024
MAX_EXPANDED = 64 * 1024 * 1024


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: acquire-wizard-inputs.py ABSOLUTE_NEW_PRIVATE_OUTPUT")
    out = Path(sys.argv[1])
    if not out.is_absolute():
        raise SystemExit("output must be absolute")
    out.mkdir(mode=0o700, parents=False, exist_ok=False)
    used = 0
    expanded = 0
    records = []
    deadline = time.monotonic() + 120

    def fetch(endpoint, destination, bound):
        nonlocal used
        # Authentication stays inside the existing canonical gh program. Neither
        # configuration nor credentials are read, exported or captured here.
        process = subprocess.Popen(["gh", "api", "--hostname", "github.com", endpoint],
                                   stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        count = 0
        digest = hashlib.sha256()
        try:
            with destination.open("xb") as sink:
                while block := process.stdout.read(65536):
                    if time.monotonic() >= deadline:
                        raise RuntimeError("canonical source acquisition common deadline exceeded")
                    count += len(block)
                    used += len(block)
                    if count > bound or used > MAX_TRANSFER:
                        raise RuntimeError("canonical source acquisition byte cap exceeded")
                    sink.write(block)
                    digest.update(block)
            remaining = max(0.1, deadline - time.monotonic())
            code = process.wait(timeout=min(30, remaining))
            if code:
                raise RuntimeError(f"canonical gh endpoint failed: {endpoint}; exit={code}")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        return count, digest.hexdigest()

    failure = None
    try:
        for name, (repository, rev) in PINS.items():
            values = []
            for kind in ("commits", "trees"):
                endpoint = f"repos/{repository}/git/{kind}/{rev}"
                if kind == "trees":
                    endpoint += "?recursive=1"
                dest = out / f"{name}-{kind}.json"
                fetch(endpoint, dest, 8 * 1024 * 1024)
                values.append(json.loads(dest.read_bytes()))
            commit, tree = values
            if commit["sha"] != rev or tree["truncated"]:
                raise RuntimeError("commit mismatch or truncated Git tree")
            if any(e["mode"] not in ("040000", "100644", "100755") for e in tree["tree"]):
                raise RuntimeError(f"{name}: special Git modes require separate explicit qualification")
            blob_bytes = sum(e.get("size", 0) for e in tree["tree"])
            expanded += blob_bytes
            if expanded > MAX_EXPANDED:
                raise RuntimeError("source expansion reservation exceeds64MiB")
            archive_bytes, archive_sha = fetch(f"repos/{repository}/tarball/{rev}",
                                              out / f"{name}.tar.gz", MAX_TRANSFER)
            records.append(dict(name=name, repository=repository, revision=rev,
                                commit_tree=commit["tree"]["sha"], tree_entries=len(tree["tree"]),
                                blob_bytes=blob_bytes, archive_bytes=archive_bytes,
                                archive_sha256=archive_sha))
    except Exception as exc:
        failure = f"{type(exc).__name__}: {exc}"
    manifest = dict(schema=1, target="wizard111-source-preparation", inputs=records,
                    source_transfer_bytes=used, expanded_reservation_bytes=expanded, failure=failure)
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(manifest))
    return 1 if failure else 0


if __name__ == "__main__":
    sys.exit(main())
