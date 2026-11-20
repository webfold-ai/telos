"""Hidden grader for ev04-duration. reward = passed checks / TOTAL (fixed denominator)."""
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
    p, f = solution.parse_ms, solution.format_ms
    ck(lambda: p("90s") == 90000)
    ck(lambda: p("1h30m") == 5400000)
    ck(lambda: p("250ms") == 250)
    ck(lambda: p("2d") == 172800000)
    ck(lambda: p("1d2h3m4s5ms") == 93784005)
    ck(lambda: p("0ms") == 0)
    ck(lambda: _raises(lambda: p("30m1h")))
    ck(lambda: _raises(lambda: p("1h1h")))
    ck(lambda: _raises(lambda: p("")))
    ck(lambda: _raises(lambda: p("10x")))
    ck(lambda: _raises(lambda: p("5")))
    ck(lambda: f(0) == "0ms")
    ck(lambda: f(90000) == "1m30s")
    ck(lambda: f(250) == "250ms")
    ck(lambda: all(p(f(n)) == n for n in (0, 1, 999, 1000, 61000, 86400000, 93784005)))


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
