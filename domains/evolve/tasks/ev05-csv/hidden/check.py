"""Hidden grader for ev05-csv. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 10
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
    p, e = solution.parse_row, solution.encode_row
    ck(lambda: p("a,b,c") == ["a", "b", "c"])
    ck(lambda: p('"a,b",c') == ["a,b", "c"])
    ck(lambda: p('"a""b",c') == ['a"b', "c"])
    ck(lambda: p('a,"",b') == ["a", "", "b"])
    ck(lambda: p("") == [""])
    ck(lambda: p(",") == ["", ""])
    ck(lambda: p('"a",') == ["a", ""])
    ck(lambda: p('"a,b"') == ["a,b"])
    ck(lambda: e(["a,b"]) == '"a,b"')
    ck(lambda: all(p(e(fs)) == fs for fs in (["a"], ["a,b"], ['a"b'], ["", ""], [" a ", "b"])))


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
