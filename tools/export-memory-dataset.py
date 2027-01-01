#!/usr/bin/env python3
"""Publish an explicitly reviewed Telos memory log or ATIF snapshot via iotaDB's shared Hub publisher."""
import argparse
from pathlib import Path
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--publisher", type=Path, required=True,
                        help="trusted local iotaDB scripts/publish-memory.py")
    for name in ("hub-origin", "dataset", "source-id", "reviewed-sha256"):
        parser.add_argument("--" + name, required=True)
    parser.add_argument("--approved-export", action="store_true", required=True)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--memory-file", type=Path)
    source.add_argument("--atif-file", type=Path)
    parser.add_argument("--include-history", action="store_true")
    args = parser.parse_args()
    if not args.publisher.is_file():
        parser.error("trusted iotaDB publisher file required")
    if bool(args.memory_file) != args.include_history:
        parser.error("--include-history is required for memory logs and invalid for ATIF")
    command = [sys.executable, str(args.publisher.resolve()), "--hub-origin", args.hub_origin,
               "--dataset", args.dataset, "--source-id", args.source_id,
               "--reviewed-sha256", args.reviewed_sha256, "--approved-export"]
    if args.memory_file:
        command += ["telos", "--memory-file", str(args.memory_file), "--include-history"]
    else:
        command += ["telos-atif", "--atif-file", str(args.atif_file)]
    return subprocess.run(command, check=False).returncode


if __name__ == "__main__":
    sys.exit(main())
