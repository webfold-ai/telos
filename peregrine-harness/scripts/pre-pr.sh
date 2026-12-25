#!/bin/sh
# Explicit local pre-PR gate; runs against the current worktree, never opens a PR.
set -eu
if [ "$#" -ne 1 ]; then echo 'usage: scripts/pre-pr.sh <base-ref> (e.g. origin/main)' >&2; exit 2; fi
root=$(git rev-parse --show-toplevel)
peregrine ci pre-pr --repo "$root" --base "$1"
cd "$root"
cargo fmt --all -- --check
cargo test -p peregrine --lib
peregrine ci pre-pr --repo "$root" --base "$1"
