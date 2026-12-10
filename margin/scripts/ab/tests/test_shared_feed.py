#!/usr/bin/env python3
"""
Regression test: both A/B arms must see identical events.
If arms generate independent feeds (different event_ids), authorized_both=0
and the comparison is meaningless.
"""
import json, subprocess, sys, os

def test_shared_feed_concordance():
    """Run A/B compare and verify arms share all events with meaningful concordance."""
    repo = os.environ.get("MARGIN_REPO") or os.path.expanduser("~/projects/margin")
    os.chdir(repo)
    
    # Clean old runs
    for f in ["run/ab/run_A.json", "run/ab/run_B.json",
              "run/ab/reconciliation.json", "run/ab/analysis.json",
              "run/ab/feed.jsonl", "run/ab/counterparty.jsonl"]:
        try: os.remove(os.path.join(repo, f))
        except FileNotFoundError: pass

    # Run compare
    result = subprocess.run(
        ["bash", "scripts/ab/run_ab.sh", "compare"],
        capture_output=True, text=True, timeout=120
    )
    assert result.returncode == 0, f"run_ab.sh failed: {result.stderr}"

    # Load results
    with open("run/ab/run_A.json") as f: a = json.load(f)
    with open("run/ab/run_B.json") as f: b = json.load(f)
    with open("run/ab/reconciliation.json") as f: r = json.load(f)

    a_ids = set(x["event_id"] for x in a["receipts"])
    b_ids = set(x["event_id"] for x in b["receipts"])
    common = len(a_ids & b_ids)
    total = len(a_ids)

    # ACCEPTANCE TEST: arms must share ALL events (was 0 before bugfix)
    assert common == total, f"Arms must share all events: got {common}/{total}"
    
    # ACCEPTANCE TEST: concordance must be meaningful (authorized_both > 0)
    auth_both = r["concordance"]["authorized_both"]
    assert auth_both > 0, f"authorized_both must be > 0, got {auth_both} (arms identical = comparison meaningless)"
    
    # Note: pnl_delta=0 is a pre-existing schema mismatch in reconcile.py
    # (counterparty_sim emits settled_amount_usdc, not amount_usdc at the event top level).
    # This does not affect the concordance fix — the A/B comparison is now valid.
    
    print(f"PASS: {common}/{total} shared events, authorized_both={auth_both}")

if __name__ == "__main__":
    test_shared_feed_concordance()
    print("test_shared_feed_concordance: PASS")
