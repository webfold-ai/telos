#!/bin/bash
# End-to-end A/B test pipeline for Margin
# Usage:
#   ./run_ab.sh A          # Run Arm A (bare solvent)
#   ./run_ab.sh B          # Run Arm B (Margin-full)
#   ./run_ab.sh compare    # Run both arms and produce comparison report

set -e
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MARGIN_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
FEED_DIR="${FEED_DIR:-/tmp}"
RUN_DIR="${RUN_DIR:-$MARGIN_ROOT/run}"

mkdir -p "$RUN_DIR/ab"

ARM="${1:-}"
if [[ "$ARM" == "compare" ]]; then
    echo "=== Running Arm A ==="
    "$0" A
    echo ""
    echo "=== Running Arm B ==="
    "$0" B
    echo ""
    echo "=== Running reconciliation ==="
    python3 "$SCRIPT_DIR/reconcile.py" \
        --arm-a "$RUN_DIR/ab/run_A.json" \
        --arm-b "$RUN_DIR/ab/run_B.json" \
        --output "$RUN_DIR/ab/reconciliation.json"
    echo ""
    echo "=== Running statistical analysis ==="
    python3 "$SCRIPT_DIR/analyze.py" \
        --arm-a "$RUN_DIR/ab/run_A.json" \
        --arm-b "$RUN_DIR/ab/run_B.json" \
        --output "$RUN_DIR/ab/analysis.json"
    echo ""
    echo "=== A/B Comparison Complete ==="
    echo "Results:"
    echo "  Feed:       $RUN_DIR/ab/feed.jsonl"
    echo "  Arm A:      $RUN_DIR/ab/run_A.json"
    echo "  Arm B:      $RUN_DIR/ab/run_B.json"
    echo "  Reconcile:  $RUN_DIR/ab/reconciliation.json"
    echo "  Analysis:   $RUN_DIR/ab/analysis.json"
    exit 0
fi

if [[ "$ARM" != "A" && "$ARM" != "B" ]]; then
    echo "Usage: $0 [A|B|compare]"
    echo "  A       — Run Arm A (bare solvent)"
    echo "  B       — Run Arm B (Margin-full)"
    echo "  compare — Run both arms and produce comparison"
    exit 1
fi

FEED="$FEED_DIR/feed_${ARM}.jsonl"
RUN_OUT="$RUN_DIR/ab/run_${ARM}.json"

echo "[Arm $ARM] Generating feed..."
python3 "$SCRIPT_DIR/feedgen.py" \
    --count 50 \
    --arm "$ARM" \
    --seed 42 \
    --output "$FEED"

echo "[Arm $ARM] Simulating counterparty responses..."
python3 "$SCRIPT_DIR/counterparty_sim.py" \
    --feed "$FEED" \
    --seed 42 \
    --output "$FEED_DIR/counterparty_${ARM}.jsonl"

echo "[Arm $ARM] Running driver..."
python3 "$SCRIPT_DIR/driver.py" \
    --feed "$FEED_DIR/counterparty_${ARM}.jsonl" \
    --arm "$ARM" \
    --output "$RUN_OUT"

echo "[Arm $ARM] Done: $RUN_OUT"
echo "[Arm $ARM] Summary:"
python3 -c "
import json, sys
d = json.load(open('$RUN_OUT'))
auth = sum(1 for r in d['receipts'] if r['decision'] == 'authorized')
den  = sum(1 for r in d['receipts'] if r['decision'] == 'denied')
print(f'  Authorized: {auth}')
print(f'  Denied:     {den}')
print(f'  Total:      {len(d[\"receipts\"])}')
"
