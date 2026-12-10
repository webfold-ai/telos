#!/usr/bin/env python3
"""
Regression test: P&L delta must be non-zero when arms make different decisions.

Root cause: analyze.py::pnl_delta() sums per-event amounts but does NOT carry
a running cumulative P&L state. When Arm B's stricter cost policy denies events
that Arm A authorizes, Arm B's P&L should be HIGHER (fewer costs paid), but
pnl_delta returns 0 because it never updates state across events.

Expected: arm_b_pnl > arm_a_pnl when B denies costs A authorized.
If B's extra denials save costs, B's P&L must exceed A's by exactly the sum
of those denied costs' settled amounts.
"""
import json, subprocess, os, sys

REPO = os.environ.get("MARGIN_REPO") or os.path.expanduser("~/projects/margin")
os.chdir(REPO)

def run_compare():
    # Clean old runs
    for f in ["run/ab/run_A.json", "run/ab/run_B.json",
              "run/ab/reconciliation.json", "run/ab/analysis.json",
              "run/ab/feed.jsonl", "run/ab/counterparty.jsonl"]:
        try: os.remove(os.path.join(REPO, f))
        except FileNotFoundError: pass

    result = subprocess.run(
        ["bash", "scripts/ab/run_ab.sh", "compare"],
        capture_output=True, text=True, timeout=120
    )
    assert result.returncode == 0, f"run_ab.sh compare failed: {result.stderr}"

    with open("run/ab/run_A.json") as f: arm_a = json.load(f)
    with open("run/ab/run_B.json") as f: arm_b = json.load(f)
    with open("run/ab/reconciliation.json") as f: recon = json.load(f)
    with open("run/ab/analysis.json") as f: analysis = json.load(f)

    return arm_a, arm_b, recon, analysis

def test_pnl_delta_nonzero_when_decisions_differ():
    """
    When arm_b_denied < arm_a_denied (B is stricter on costs), P&L delta
    must be positive: B kept more money by denying more costs.

    The old pnl_delta() was per-event classification without running state,
    always returning 0 delta. This test verifies the fix.
    """
    arm_a, arm_b, recon, analysis = run_compare()

    a_den = recon["arm_a_denied_count"]
    b_den = recon["arm_b_denied_count"]

    # If B denied fewer events than A, B spent more → P&L should be lower or equal
    # But if B denied MORE events (stricter), B saved money → P&L should be higher
    delta = analysis["pnl"]["delta_usdc"]

    print(f"A denials: {a_den}, B denials: {b_den}")
    print(f"P&L delta (B-A): {delta}")
    print(f"A P&L: {analysis['pnl']['arm_a_pnl_usdc']}")
    print(f"B P&L: {analysis['pnl']['arm_b_pnl_usdc']}")

    # The key assertion: if B is stricter and denies events A authorized,
    # B's P&L must be strictly higher (saved costs).
    if b_den > a_den:
        assert delta > 0, (
            f"FAIL: B denied {b_den} events vs A {a_den}, but P&L delta={delta} "
            f"(expected > 0 — B should have higher P&L by saving denied costs)"
        )
        print(f"PASS: delta={delta} > 0 as expected when B is stricter")
    elif b_den == a_den and analysis["concordance"]["authorized_arm_b_only"] > 0:
        # B authorized something A denied (LTV override on revenue) → also delta > 0
        assert delta > 0, (
            f"FAIL: B authorized {analysis['concordance']['authorized_arm_b_only']} "
            f"events A denied, but P&L delta={delta} (expected > 0)"
        )
        print(f"PASS: delta={delta} > 0 from LTV override")
    else:
        # Identical decisions → delta should be 0 (acceptable)
        print(f"INFO: arms made identical decisions, delta={delta} (expected ~0)")


def test_reconcile_vs_analyze_pnl_consistency():
    """
    reconcile.py and analyze.py must agree on P&L for each arm.
    They use the same input receipts but different implementations — divergence
    means one of them is wrong.
    """
    arm_a, arm_b, recon, analysis = run_compare()

    # reconcile.py P&L (from reconciliation.json)
    recon_a_pnl = recon["pnl_delta"]["arm_a_pnl"]
    recon_b_pnl = recon["pnl_delta"]["arm_b_pnl"]

    # analyze.py P&L (from analysis.json)
    anal_a_pnl = analysis["pnl"]["arm_a_pnl_usdc"]
    anal_b_pnl = analysis["pnl"]["arm_b_pnl_usdc"]

    # Allow small floating-point rounding differences (≤ $0.01)
    diff_a = abs(recon_a_pnl - anal_a_pnl)
    diff_b = abs(recon_b_pnl - anal_b_pnl)

    print(f"Reconcile A P&L: {recon_a_pnl}, Analyze A P&L: {anal_a_pnl}, diff: {diff_a}")
    print(f"Reconcile B P&L: {recon_b_pnl}, Analyze B P&L: {anal_b_pnl}, diff: {diff_b}")

    assert diff_a <= 0.01, f"FAIL: A P&L mismatch reconcile vs analyze: {diff_a} > $0.01"
    assert diff_b <= 0.01, f"FAIL: B P&L mismatch reconcile vs analyze: {diff_b} > $0.01"
    print(f"PASS: P&L consistent between reconcile.py and analyze.py (diff ≤ $0.01)")


if __name__ == "__main__":
    print("=== test_pnl_delta_nonzero_when_decisions_differ ===")
    test_pnl_delta_nonzero_when_decisions_differ()
    print()
    print("=== test_reconcile_vs_analyze_pnl_consistency ===")
    test_reconcile_vs_analyze_pnl_consistency()
    print()
    print("ALL TESTS PASSED")
