#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Charon/Aeneas drive `cargo`, which resolves `-p intent-evaluation-proof-source`
# against the cwd. The proof package is its own workspace, so the gate must run
# from its directory regardless of where the caller invoked it.
cd "$ROOT"
MODE="${1:-}"
if [[ -n "$MODE" && "$MODE" != "--check" ]]; then
  echo "usage: $0 [--check]" >&2
  exit 2
fi

source /home/socol/.local/share/intent-toolchain/env.sh
export CARGO_TARGET_DIR=/tmp/intent-evaluation-target
export TMPDIR=/tmp/intent-evaluation-tmp
mkdir -p "$CARGO_TARGET_DIR" "$TMPDIR"
tmp="$(mktemp -d /tmp/intent-evaluation-extract.XXXXXX)"
trap 'rm -rf "$tmp"' EXIT

flock /tmp/intent-eval-cargo.lock charon cargo --preset=aeneas \
  --dest-file "$tmp/intent_evaluation_proof_source.llbc" \
  --start-from crate::conversation::choose_suffix_cut \
  --start-from crate::decision::terminal_code \
  --start-from crate::decision::score_step \
  --start-from crate::decision::selection_ready \
  --start-from crate::decision::fixed_score_micros \
  --start-from crate::frame_admission::admit_frame \
  --start-from crate::hard_axis::hard_axes_pass \
  --start-from crate::deployment::ineligible \
  --start-from crate::deployment::first_eligible \
  -- -p intent-evaluation-proof-source

aeneas -backend lean -dest "$tmp/lean" -namespace IntentEvaluation \
  "$tmp/intent_evaluation_proof_source.llbc"
generated="$tmp/lean/IntentEvaluationProofSource.lean"
# `src/lib.rs` names each production file by a repository-relative `#[path]`, so the
# span Aeneas records is that same repository-relative path under the shim's `src/`.
# Asserting it exactly keeps the assertion falsifiable — point a module at another
# file and the frozen artifact stops naming the one the register row claims — while
# leaving the lane runnable from any checkout or worktree.
for source in \
  src/../../../telos-agent/src/conversation.rs \
  src/../../../crates/intent-cli/src/evaluation/decision.rs \
  src/../../../crates/intent-cli/src/evaluation/frame_admission.rs \
  src/../../../telos-core/src/selection/deployment.rs \
  src/../../../telos-core/src/selection/hard_axis.rs; do
  rg -Fq "Source: '$source'" "$generated" || {
    echo "missing source path in extraction: $source" >&2
    exit 1
  }
done
for declaration in \
  conversation.choose_suffix_cut \
  decision.terminal_code \
  decision.score_step \
  decision.selection_ready \
  decision.fixed_score_micros \
  frame_admission.admit_frame \
  hard_axis.hard_axes_pass \
  deployment.ineligible \
  deployment.first_eligible; do
  rg -Fq "def $declaration" "$generated" || {
    echo "missing extracted body: $declaration" >&2
    exit 1
  }
done
if rg -n '(^|[[:space:]])(axiom|sorry|admit)([[:space:]]|$)' "$generated"; then
  echo "generated extraction contains an unreviewed axiom or hole" >&2
  exit 1
fi

# Every hand-written theorem the register's `proofs` field names must be present
# in the proof set AND inside the closed-cone `#audit`. A theorem dropped from
# either file leaves the row claiming a proof that is no longer checked, and the
# frozen artifact would still regenerate byte-identically — so the assertion
# lives here, where the regeneration gate already runs, and in both modes.
for theorem in \
  axis_verdict_eq_iff \
  hard_axes_pass_spec \
  ineligible_spec \
  ineligible_superseded_first \
  ineligible_val_spec \
  first_eligible_loop_none_spec \
  first_eligible_loop_none_of \
  first_eligible_loop_some_spec \
  first_eligible_spec \
  first_eligible_none_iff \
  first_eligible_none_checked_witness; do
  rg -Fq "theorem $theorem " "$ROOT/IntentEvaluation/Proofs.lean" || {
    echo "missing theorem in the proof set: $theorem" >&2
    exit 1
  }
  rg -Fq "#audit IntentEvaluation.$theorem" "$ROOT/IntentEvaluation/Audit.lean" || {
    echo "theorem is not inside the closed-cone audit: $theorem" >&2
    exit 1
  }
done
if rg -n '(^|[[:space:]])(axiom|sorry)([[:space:]]|$)' "$ROOT/IntentEvaluation/Proofs.lean"; then
  echo "the proof set contains an axiom or a hole" >&2
  exit 1
fi

if [[ "$MODE" == "--check" ]]; then
  cmp -s "$generated" "$ROOT/IntentEvaluation/Extract.lean" || {
    echo "extracted Lean source drifted; rerun without --check and review the diff" >&2
    exit 1
  }
else
  install -D "$generated" "$ROOT/IntentEvaluation/Extract.lean"
fi

flock /tmp/intent-eval-lean.lock lake build
