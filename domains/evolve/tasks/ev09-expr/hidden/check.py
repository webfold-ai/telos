"""Hidden grader for ev09-expr. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 15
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
    ev = solution.evaluate
    ck(lambda: ev("1+2") == 3)
    ck(lambda: ev("1+2*3") == 7)
    ck(lambda: ev("(1+2)*3") == 9)
    ck(lambda: ev("10-2-3") == 5)
    ck(lambda: ev("-3+5") == 2)
    ck(lambda: ev("2*-3") == -6)
    ck(lambda: ev("7/2") == 3)
    ck(lambda: ev("-7/2") == -3)
    ck(lambda: ev("2*(3+4)-5") == 9)
    ck(lambda: ev("  4 * ( 2 + 3 ) ") == 20)
    ck(lambda: _raises(lambda: ev("")))
    ck(lambda: _raises(lambda: ev("(1+2")))
    ck(lambda: _raises(lambda: ev("1+")))
    ck(lambda: _raises(lambda: ev("1/0")))
    ck(lambda: _raises(lambda: ev("a+1")))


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
