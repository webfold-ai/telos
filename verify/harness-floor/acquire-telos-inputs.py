#!/usr/bin/env python3
"""Canonical SOURCE primitive for the accepted original Telos workspace/lock.

Flat enumeration of existing immutable Cargo.lock git source strings ONLY, not
Cargo resolution, member selection, dependency projection or lock rewriting.
No compiler/test/Nix evaluation, credentials extraction or remote admission.
Reuse unchanged OWN source receipts; never borrow another target's graph/cache.
"""
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import tomllib
from urllib.parse import urlsplit

ROOT_LOCK = "bb518c0f25a0392895c99f952a3fa3f3ebb464aac3ef62eaeb58593ad1041715"
SOURCE = "5774d9e111f110add31590831510fd8c8cebfa8d"
CARETAKER = "00f424e4dc959a073f1e1781b65106bddcfd0f60"
MAX_TRANSFER = 64 * 1024 * 1024


def main():
    if len(sys.argv) != 2:
        raise SystemExit("usage: acquire-telos-inputs.py ABSOLUTE_NEW_PRIVATE_OUTPUT")
    workspace = Path(__file__).resolve().parents[2]
    lock_bytes = (workspace / "Cargo.lock").read_bytes()
    assert hashlib.sha256(lock_bytes).hexdigest() == ROOT_LOCK
    lock = tomllib.loads(lock_bytes.decode())
    sources = sorted({p["source"] for p in lock["package"] if p.get("source", "").startswith("git+")})
    pins = [("webfold-ai/telos", SOURCE), ("webfold-ai/caretaker", CARETAKER)]
    for source in sources:
        parsed = urlsplit(source.removeprefix("git+"))
        assert parsed.scheme == "https" and parsed.netloc == "github.com"
        assert re.fullmatch(r"[a-zA-Z0-9_-]+/[a-zA-Z0-9_.-]+", parsed.path.removeprefix("/"))
        assert re.fullmatch(r"[0-9a-f]{40}", parsed.fragment)
        pin = (parsed.path.removeprefix("/"), parsed.fragment)
        if pin not in pins:
            pins.append(pin)
    out = Path(sys.argv[1])
    assert out.is_absolute()
    out.mkdir(mode=0o700, parents=False, exist_ok=False)
    # This is this SAME worker's prior canonical acquisition, not qualified
    # BUILD input trust or another worker's mutable cache. Its immutable archive
    # digest and full tree/blob qualification remain required before consumption.
    own_previous = workspace / ".cache/wizard111-inputs-e279190"
    previous = json.loads((own_previous / "manifest.json").read_bytes())
    assert previous["failure"] is None
    reusable = {(p["repository"], p["revision"]): p for p in previous["inputs"]}
    records = []
    upstream = 0
    retained = 0
    expanded = 0
    deadline = time.monotonic() + 120
    active_endpoint = None

    def fetch(endpoint, dest, bound):
        nonlocal upstream, retained, active_endpoint
        active_endpoint = endpoint
        process = subprocess.Popen(["gh", "api", "--hostname", "github.com", endpoint],
                                   stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        count = 0
        digest = hashlib.sha256()
        try:
            with dest.open("xb") as sink:
                while True:
                    remaining = min(MAX_TRANSFER - retained, bound - count)
                    if remaining <= 0:
                        raise RuntimeError("64MiB named source-packet byte cap reached; abort, no unchanged retry or cap increase")
                    block = process.stdout.read(min(65536, remaining))
                    if not block:
                        break
                    if time.monotonic() >= deadline:
                        raise RuntimeError("canonical source acquisition120s common deadline exceeded")
                    count += len(block)
                    upstream += len(block)
                    retained += len(block)
                    sink.write(block)
                    digest.update(block)
            code = process.wait(timeout=min(30, max(0.1, deadline - time.monotonic())))
            if code:
                raise RuntimeError(f"canonical gh endpoint failed: {endpoint}; exit={code}")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        return count, digest.hexdigest()

    failure = None
    try:
        for repository, rev in pins:
            name = repository.replace("/", "--") + "--" + rev[:12]
            if (repository, rev) in reusable:
                prior = reusable[(repository, rev)]
                copied = 0
                for suffix in ("-commits.json", "-trees.json", ".tar.gz"):
                    src = own_previous / (prior["name"] + suffix)
                    copied += src.stat().st_size
                    if retained + copied > MAX_TRANSFER:
                        raise RuntimeError("64MiB named source-packet reservation exceeded before reusing own source")
                    shutil.copyfile(src, out / (name + suffix))
                retained += copied
                item = dict(prior, name=name, reused_own_acquisition=True)
                records.append(item)
                expanded += item["blob_bytes"]
                continue
            values = []
            for kind in ("commits", "trees"):
                endpoint = f"repos/{repository}/git/{kind}/{rev}"
                if kind == "trees":
                    endpoint += "?recursive=1"
                destination = out / f"{name}-{kind}.json"
                fetch(endpoint, destination, 8 * 1024 * 1024)
                values.append(json.loads(destination.read_bytes()))
            commit, tree = values
            assert commit["sha"] == rev and not tree["truncated"]
            if any(e["mode"] not in ("040000", "100644", "100755") for e in tree["tree"]):
                raise RuntimeError(f"{repository}@{rev}: special Git modes require explicit source qualification")
            blob_bytes = sum(e.get("size", 0) for e in tree["tree"])
            archive_bytes, archive_sha = fetch(f"repos/{repository}/tarball/{rev}",
                                              out / f"{name}.tar.gz", MAX_TRANSFER)
            expanded += blob_bytes
            records.append(dict(name=name, repository=repository, revision=rev,
                                commit_tree=commit["tree"]["sha"], tree_entries=len(tree["tree"]),
                                blob_bytes=blob_bytes, archive_bytes=archive_bytes,
                                archive_sha256=archive_sha, reused_own_acquisition=False))
    except Exception as exc:
        failure = f"{type(exc).__name__}: {exc}"
    manifest = dict(schema=1, target="telos111-original-workspace-source-preparation",
                    source_sha=SOURCE, root_lock_sha256=ROOT_LOCK,
                    declared_original_lock_git_sources=len(sources), declared_source_pins=len(pins),
                    inputs=records, new_upstream_source_bytes=upstream,
                    retained_source_packet_bytes=retained, expanded_blob_bytes=expanded,
                    active_endpoint=active_endpoint, failure=failure,
                    boundary="source acquisition only; no Git-tree/NAR/BUILD/compiler qualification or remote admission")
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(manifest))
    return 1 if failure else 0


if __name__ == "__main__":
    sys.exit(main())
