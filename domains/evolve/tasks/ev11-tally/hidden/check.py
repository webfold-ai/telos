"""Hidden grader for ev11-tally. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 22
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
    p, r, c, tot, rk = (solution.parse, solution.render, solution.compact,
                            solution.total, solution.rank)
    ck(lambda: p("") == {})
    ck(lambda: p("a=1;b=2") == {"a": "1", "b": "2"})
    ck(lambda: p("a=") == {"a": ""})
    ck(lambda: p("=b") == {"": "b"})
    ck(lambda: p("a=1;a=2") == {"a": "2"})
    ck(lambda: p(r"k=a\;b") == {"k": "a;b"})
    ck(lambda: p(r"a\=b=c") == {"a=b": "c"})
    ck(lambda: p(r"a\\b=c") == {"a\\b": "c"})
    ck(lambda: _raises(lambda: p("ab")))
    ck(lambda: _raises(lambda: p(r"a\b")))
    ck(lambda: _raises(lambda: p("a=b=c")))
    ck(lambda: r({"b": "2", "a": "1"}) == "a=1;b=2")
    ck(lambda: p(r({"a;b": "c=d"})) == {"a;b": "c=d"})
    ck(lambda: list(c({"z": "1", "a": "2"})) == ["a", "z"])
    ck(lambda: c({"b": "", "a": "0", "c": "x"}) == {"c": "x"})
    ck(lambda: list(c({"b": "", "a": "0", "c": "x"})) == ["c"])
    ck(lambda: tot({"a": "1", "b": "-2"}) == -1)
    ck(lambda: _raises(lambda: tot({"a": "1.5"})))
    ck(lambda: _raises(lambda: tot({"a": " 1"})))
    ck(lambda: rk({"a": "1", "b": "2", "c": "2"}, 2) == ["b", "c"])
    ck(lambda: rk({"a": "1"}, 5) == ["a"])
    ck(lambda: _raises(lambda: rk({"a": "1"}, -1)))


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
