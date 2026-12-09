"""Hidden grader for ev10-varint. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 16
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
    en, de = solution.encode, solution.decode
    ck(lambda: en(0) == b"\x00")
    ck(lambda: en(127) == b"\x7f")
    ck(lambda: en(128) == b"\x80\x01")
    ck(lambda: en(300) == b"\xac\x02")
    ck(lambda: de(b"\x00") == (0, 1))
    ck(lambda: de(b"\xac\x02") == (300, 2))
    ck(lambda: de(en(2 ** 64 - 1)) == (2 ** 64 - 1, 10))
    ck(lambda: _raises(lambda: de(b"\x80\x00")))
    ck(lambda: _raises(lambda: de(b"\xff\x00")))
    ck(lambda: _raises(lambda: de(b"\x81\x00")))
    ck(lambda: _raises(lambda: de(b"\x80\x80\x00")))
    ck(lambda: _raises(lambda: de(b"\xff" * 10)))
    ck(lambda: _raises(lambda: de(b"\x80")))
    ck(lambda: de(en(2 ** 63))[0] == 2 ** 63)
    ck(lambda: en(2 ** 63) == b"\x80" * 9 + b"\x01")
    ck(lambda: de(en(300) + b"xx")[1] == 2)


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
