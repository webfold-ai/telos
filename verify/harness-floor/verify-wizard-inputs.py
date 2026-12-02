#!/usr/bin/env python3
"""Named111 private-unit source verifier, based on executed125 CONTROL only.

No compiler, build, fetch, recursive realization, credential or daemon operation.
All outputs remain on this unit's capped private tmpfs; nothing is host-installed.
"""
import hashlib
import json
from pathlib import Path, PurePosixPath
import subprocess
import tarfile

PINS = {
    "caretaker": ("webfold-ai/caretaker", "00f424e4dc959a073f1e1781b65106bddcfd0f60"),
    "wizard-source": ("webfold-ai/webfold-wizard", "e2791904bf8e6618dfb05b6555ee892d7bf8883e"),
    "apeiron-85": ("webfold-ai/apeiron", "85b404b8dc89903c5c588a2cd1d10bfa5b9e64bc"),
    "wirefold-19": ("webfold-ai/wirefold", "19f59c44bfe81fa80b6a976813dd0bf54c280bbb"),
}


def main():
    root = Path.cwd()
    manifest = json.loads((root / "manifest.json").read_bytes())
    assert manifest["schema"] == 1 and manifest["failure"] is None
    assert 0 < manifest["source_transfer_bytes"] <= 64 * 1024 * 1024
    assert 0 < manifest["expanded_reservation_bytes"] <= 64 * 1024 * 1024
    assert {x["name"] for x in manifest["inputs"]} == set(PINS)
    assert len(manifest["inputs"]) == len(PINS)
    receipts = []
    total = 0
    for item in manifest["inputs"]:
        name = item["name"]
        repository, rev = PINS[name]
        assert (item["repository"], item["revision"]) == (repository, rev)
        commit = json.loads((root / f"{name}-commits.json").read_bytes())
        tree = json.loads((root / f"{name}-trees.json").read_bytes())
        assert commit["sha"] == rev and commit["tree"]["sha"] == item["commit_tree"]
        assert not tree["truncated"]
        entries = {entry["path"]: entry for entry in tree["tree"]}
        assert len(entries) == len(tree["tree"])
        assert all(e["mode"] in ("040000", "100644", "100755") for e in entries.values())
        assert all(not PurePosixPath(p).is_absolute() and all(c not in ("..", ".") for c in PurePosixPath(p).parts) for p in entries)

        def tree_hash(prefix=""):
            children = []
            for path, entry in entries.items():
                p = PurePosixPath(path)
                if str(p.parent) != (prefix or "."):
                    continue
                mode = entry["mode"]
                oid = tree_hash(path) if mode == "040000" else entry["sha"]
                assert oid == entry["sha"]
                data = mode.lstrip("0").encode() + b" " + p.name.encode() + b"\0" + bytes.fromhex(oid)
                children.append((p.name + ("/" if mode == "040000" else ""), data))
            data = b"".join(value for _, value in sorted(children))
            return hashlib.sha1(b"tree " + str(len(data)).encode() + b"\0" + data).hexdigest()

        assert tree_hash() == item["commit_tree"]
        archive = root / f"{name}.tar.gz"
        assert archive.stat().st_size == item["archive_bytes"]
        assert hashlib.sha256(archive.read_bytes()).hexdigest() == item["archive_sha256"]
        dest = root / name
        dest.mkdir(mode=0o700, exist_ok=False)
        seen = set()
        blob_bytes = 0
        with tarfile.open(archive, "r:gz") as tar:
            for member in tar:
                p = PurePosixPath(member.name)
                parts = p.parts
                assert not p.is_absolute() and parts and all(c not in ("..", ".") for c in parts)
                assert parts[0].endswith("-" + rev[:7])
                if len(parts) == 1:
                    assert member.isdir()
                    continue
                path = "/".join(parts[1:])
                assert path in entries and path not in seen
                seen.add(path)
                entry = entries[path]
                target = dest / path
                if member.isdir():
                    assert entry["mode"] == "040000"
                    target.mkdir(parents=True, exist_ok=True)
                    continue
                assert member.isfile() and member.size == entry["size"]
                assert bool(member.mode & 0o111) == (entry["mode"] == "100755")
                target.parent.mkdir(parents=True, exist_ok=True)
                digest = hashlib.sha1(b"blob " + str(member.size).encode() + b"\0")
                with tar.extractfile(member) as source, target.open("xb") as sink:
                    first = True
                    while block := source.read(65536):
                        assert not (first and block.startswith(b"version https://git-lfs.github.com/spec/v1\n")), "LFS pointer requires explicit source qualification"
                        first = False
                        total += len(block)
                        blob_bytes += len(block)
                        assert total <= 64 * 1024 * 1024
                        digest.update(block)
                        sink.write(block)
                assert digest.hexdigest() == entry["sha"], "archive/Git blob mismatch"
                target.chmod(0o755 if entry["mode"] == "100755" else 0o644)
        assert seen == set(entries), "Git archive export omitted or added tracked entries"
        assert blob_bytes == item["blob_bytes"]
        # Reject export-changing attributes even if this particular archive matches.
        for path in entries:
            if PurePosixPath(path).name == ".gitattributes":
                assert b"export-" not in (dest / path).read_bytes(), "export rule needs explicit qualification"
        command = ["nix", "--extra-experimental-features", "nix-command read-only-local-store",
                   "--store", "local?read-only=true", "hash", "path", "--type", "sha256", "--sri", str(dest)]
        result = subprocess.run(command, capture_output=True, timeout=20, check=False)
        assert len(result.stdout) + len(result.stderr) < 8192
        assert result.returncode == 0, f"source NAR hash exit={result.returncode}"
        nar = result.stdout.decode().strip()
        assert nar.startswith("sha256-")
        receipts.append(dict(item, narHash=nar, verified_entries=len(seen),
                             verified_blob_bytes=blob_bytes, archive_equivalent_to_tracked_git_tree=True))
    wizard_lock = root / "wizard-source/Cargo.lock"
    assert wizard_lock.stat().st_size == 13065
    assert hashlib.sha256(wizard_lock.read_bytes()).hexdigest() == "240aaee7a11d49c1041b9111d57794ea3791d3d8a8147d77fe01e9c401bd6d3f"
    receipt = dict(schema=1, target="wizard111-input-preparation", inputs=receipts,
                   source_transfer_bytes=manifest["source_transfer_bytes"], verified_blob_bytes=total,
                   compilation=False, installation=False, qualification=False)
    (root / "source-receipts.json").write_text(json.dumps(receipt, indent=2) + "\n")
    print("SOURCE_RECEIPTS=" + json.dumps(receipt, sort_keys=True))


if __name__ == "__main__":
    main()
