"""Hidden grader for ev08-rolling-mean. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 8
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
    r = solution.rolling_mean
    ck(lambda: r([1, 2, 3], 1) == [1, 2, 3])
    ck(lambda: r([1, 2, 3], 3) == [None, None, 2])
    ck(lambda: r([], 2) == [])
    ck(lambda: r([1, 2], 5) == [None, None])
    ck(lambda: r([1, 2, 3, 4], 2) == [None, 2, 3, 4])
    ck(lambda: r([-1, -2], 2) == [None, -2])
    ck(lambda: r([2, 3], 2) == [None, 3])
    ck(lambda: _raises(lambda: r([1, 2], 0)))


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
