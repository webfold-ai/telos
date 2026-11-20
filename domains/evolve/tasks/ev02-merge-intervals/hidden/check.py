"""Hidden grader for ev02-merge-intervals. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 14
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
    m = solution.merge
    ck(lambda: m([]) == [])
    ck(lambda: m([(1, 3)]) == [(1, 3)])
    ck(lambda: m([(1, 3), (3, 5)]) == [(1, 5)])
    ck(lambda: m([(1, 3), (4, 6)]) == [(1, 6)])
    ck(lambda: m([(1, 3), (5, 7)]) == [(1, 3), (5, 7)])
    ck(lambda: m([(5, 7), (1, 3)]) == [(1, 3), (5, 7)])
    ck(lambda: m([(1, 10), (2, 3)]) == [(1, 10)])
    ck(lambda: m([(1, 2), (1, 2)]) == [(1, 2)])
    ck(lambda: m([(-5, -3), (-3, -1)]) == [(-5, -1)])
    ck(lambda: m([(1, 2), (2, 3), (3, 4)]) == [(1, 4)])
    ck(lambda: m([(1, 2), (3, 4)]) == [(1, 4)])
    ck(lambda: m([(0, 5), (1, 2), (6, 7)]) == [(0, 7)])
    ck(lambda: m([(1, 3), (2, 4), (5, 6)]) == [(1, 6)])
    ck(lambda: m([(1, 10), (2, 3), (4, 5)]) == [(1, 10)])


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
