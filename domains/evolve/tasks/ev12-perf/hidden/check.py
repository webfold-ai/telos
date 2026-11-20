"""Hidden grader for ev12-perf. reward = passed checks / TOTAL (fixed denominator)."""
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
    tk = solution.top_k
    ck(lambda: tk([], 3) == [])
    ck(lambda: tk(["a", "b", "a"], 1) == ["a"])
    ck(lambda: tk(["a", "b", "a"], 5) == ["a", "b"])
    ck(lambda: tk(["b", "a"], 2) == ["a", "b"])
    ck(lambda: tk(["a", "b", "c"], 0) == [])
    ck(lambda: tk(["a", "b"], -1) == [])
    
    
    def _big(n, distinct, seed=7):
        import random
        rng = random.Random(seed)
        return [f"k{rng.randrange(distinct)}" for _ in range(n)]
    
    
    def _expected(items, k):
        from collections import Counter
        counts = Counter(items)
        return sorted(counts, key=lambda v: (-counts[v], v))[:k]
    
    
    def _fast(items, k, budget):
        import time
        started = time.time()
        got = tk(items, k)
        elapsed = time.time() - started
        return got == _expected(items, k) and elapsed < budget
    
    
    def _medium_ok():
        items = _big(50_000, 200)
        return tk(items, 5) == _expected(items, 5)
    
    
    ck(lambda: _medium_ok())
    ck(lambda: _fast(_big(200_000, 500), 5, 3.0))
    ck(lambda: _fast(_big(1_000_000, 5_000), 10, 3.0))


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
