"""Hidden grader for ev07-topo. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 9
DEADLINE = time.monotonic() + 45
checks = []


def ck(fn):
    # Each check is bounded on its own: a solution that hangs scores that check
    # zero instead of hanging the suite, and the next check still gets a budget.
    # The denominator is fixed, so a truncated run cannot look better.
    if time.monotonic() > DEADLINE:
        checks.append(False)
        return
    signal.alarm(5)
    try:
        ok = bool(fn())
    except Exception:
        ok = False
    finally:
        signal.alarm(0)
    checks.append(ok)


def _raises(fn):
    try:
        fn()
    except Exception:
        return True
    return False


def _alarm(signum, frame):
    raise TimeoutError("check wall-clock bound reached")


signal.signal(signal.SIGALRM, _alarm)


def run_checks():
    t = solution.topo
    ck(lambda: t([], []) == [])
    ck(lambda: t(["b", "a"], []) == ["a", "b"])
    ck(lambda: t(["c", "b", "a"], [("a", "c")]) == ["a", "b", "c"])
    ck(lambda: t(["a", "b"], [("a", "b")]) == ["a", "b"])
    ck(lambda: t(["a", "b"], [("a", "b"), ("a", "b")]) == ["a", "b"])
    ck(lambda: t(["a"], []) == ["a"])
    ck(lambda: _raises(lambda: t(["a", "b"], [("a", "b"), ("b", "a")])))
    ck(lambda: _raises(lambda: t(["a"], [("a", "a")])))
    ck(lambda: t(["a", "b", "c", "d"], [("a", "c"), ("b", "c")]) == ["a", "b", "c", "d"])


try:
    import solution
except Exception as exc:  # a solution that does not import scores zero
    print("# import failed:", exc)
    print("reward=0.000")
    raise SystemExit

try:
    run_checks()
except BaseException as exc:  # score what ran; the denominator stays fixed
    print("# aborted:", exc)

signal.alarm(0)
passed = sum(1 for c in checks if c)
print("reward=%.3f" % (passed / TOTAL))
