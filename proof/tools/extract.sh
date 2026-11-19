#!/usr/bin/env bash
# W15 extraction pipeline: Rust fragment cores -> Charon LLBC -> Aeneas Lean.
#
#   tools/extract.sh [CODE_REPO]
#
# Default CODE_REPO is the main checkout; pass the worktree path while a wave is
# in flight. The frozen artifact is overwritten at IntentProofs/Extract.lean and
# its sha256 is what the code repo's proof/register.toml records.
#
# Toolchain (docs/PROOF.md §2):
#   Charon 62585970fc75f61d83c7898ff8dfdd7edaa3c073
#   Aeneas 557f7a15f3b75e18ddae224fc65db0807b70acdf
#   Lean   leanprover/lean4:v4.31.0 + mathlib v4.31.0
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$HERE/.." && pwd)"
CODE_REPO="${1:-/home/socol/Workspace/intent}"

# shellcheck disable=SC1090
source "$HOME/.local/share/intent-toolchain/env.sh"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/intent-w15-target}"
export TMPDIR="${TMPDIR:-$HOME/.cache/tmp}"
mkdir -p "$CARGO_TARGET_DIR" "$TMPDIR"

echo "== charon: extract crate::cores, crate::eval::family_factor_table, crate::memory::hygiene::stale_ratio_permille from $CODE_REPO"
( cd "$CODE_REPO" && charon cargo --preset=aeneas \
    --dest "$HERE" \
    --start-from 'crate::cores' \
    --start-from 'crate::eval::family_factor_table' \
    --start-from 'crate::memory::hygiene::stale_ratio_permille' \
    -- -p intent-core )

echo "== aeneas: intent_core.llbc -> Lean"
rm -rf "$HERE/_gen"
mkdir -p "$HERE/_gen"
( cd "$HERE" && aeneas -backend lean -dest "$HERE/_gen" -namespace IntentCores intent_core.llbc )

gen="$HERE/_gen/IntentCore.lean"
if [ ! -f "$gen" ]; then
  gen="$(find "$HERE/_gen" -maxdepth 1 -name '*.lean' | head -n 1)"
fi
cp "$gen" "$REPO_ROOT/IntentProofs/Extract.lean"
echo "== frozen artifact: $REPO_ROOT/IntentProofs/Extract.lean"
sha256sum "$REPO_ROOT/IntentProofs/Extract.lean"
