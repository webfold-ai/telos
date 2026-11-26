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
SHARED_FEED="$RUN_DIR/ab/feed.jsonl"

if [[ "$ARM" == "compare" ]]; then
    # Generate ONE shared feed (deterministic seed) so both arms see identical events
    echo "=== Generating shared feed ==="
    python3 "$SCRIPT_DIR/feedgen.py" \
        --count 50 \
        --seed 42 \
        --output "$SHARED_FEED"
    echo "=== Shared feed: $SHARED_FEED (50 events, seed=42) ==="
    echo ""

    # Simulate counterparty responses ONCE
    echo "=== Simulating counterparty responses (seed=42) ==="
    python3 "$SCRIPT_DIR/counterparty_sim.py" \
        --feed "$SHARED_FEED" \
        --seed 42 \
        --output "$RUN_DIR/ab/counterparty.jsonl"
    echo ""

    # Run both arms against the SAME counterparty-simulated feed
    for ARM_TO_RUN in A B; do
        RUN_OUT="$RUN_DIR/ab/run_${ARM_TO_RUN}.json"
        echo "=== Running Arm ${ARM_TO_RUN} ==="
        python3 "$SCRIPT_DIR/driver.py" \
            --feed "$RUN_DIR/ab/counterparty.jsonl" \
            --arm "$ARM_TO_RUN" \
            --output "$RUN_OUT"
        python3 -c "
import json
d = json.load(open('$RUN_OUT'))
auth = sum(1 for r in d['receipts'] if r['decision'] == 'authorized')
den  = sum(1 for r in d['receipts'] if r['decision'] == 'denied')
print(f'  Authorized: {auth}  Denied: {den}  Total: {len(d[\"receipts\"])}')
"
        echo ""
    done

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
    echo "  Feed:       $SHARED_FEED"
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

# Individual arm run: use shared feed if present, else generate fresh one
if [[ ! -f "$SHARED_FEED" ]]; then
    echo "[Arm $ARM] Generating shared feed (seed=42)..."
    python3 "$SCRIPT_DIR/feedgen.py" \
        --count 50 \
        --seed 42 \
        --output "$SHARED_FEED"
fi

if [[ ! -f "$RUN_DIR/ab/counterparty.jsonl" ]]; then
    echo "[Arm $ARM] Simulating counterparty responses (seed=42)..."
    python3 "$SCRIPT_DIR/counterparty_sim.py" \
        --feed "$SHARED_FEED" \
        --seed 42 \
        --output "$RUN_DIR/ab/counterparty.jsonl"
fi

RUN_OUT="$RUN_DIR/ab/run_${ARM}.json"
echo "[Arm $ARM] Running driver against shared feed..."
python3 "$SCRIPT_DIR/driver.py" \
    --feed "$RUN_DIR/ab/counterparty.jsonl" \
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
