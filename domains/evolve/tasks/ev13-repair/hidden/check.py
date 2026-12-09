"""Hidden grader for ev13-repair. reward = passed checks / TOTAL (fixed denominator)."""
import os
import signal
import sys
import time

sys.path.insert(0, os.getcwd())

TOTAL = 21
DEADLINE = time.monotonic() + 45
checks = []


def ck(fn):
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
    from solution import cart, pricing, stock
    ck(lambda: pricing.line_total(100, 3) == 300)
    ck(lambda: pricing.subtotal([(100, 2), (50, 1)]) == 250)
    ck(lambda: pricing.discount(151, 50) == 75)
    ck(lambda: pricing.discount(100, 33) == 33)
    ck(lambda: pricing.discount(0, 50) == 0)
    ck(lambda: pricing.discount(1, 1) == 0)
    ck(lambda: pricing.discount(100, 100) == 100)
    ck(lambda: _raises(lambda: pricing.discount(10, -1)))
    ck(lambda: _raises(lambda: pricing.discount(10, 101)))

    def cart_add_keeps_first_price():
        c = cart.Cart()
        c.add("a", 100, 2)
        c.add("a", 999, 1)
        return c.subtotal() == 300

    def cart_remove_to_zero_deletes():
        c = cart.Cart()
        c.add("a", 100, 1)
        c.remove("a", 1)
        return c.skus() == []

    def cart_remove_clamps():
        c = cart.Cart()
        c.add("a", 100, 2)
        c.remove("a", 5)
        return c.skus() == [] and c.subtotal() == 0

    def cart_remove_unknown_is_keyerror():
        c = cart.Cart()
        try:
            c.remove("nope")
        except KeyError:
            return True
        except Exception:
            return False
        return False

    def cart_remove_partial():
        c = cart.Cart()
        c.add("a", 100, 5)
        c.remove("a", 2)
        return c.skus() == ["a"] and c.subtotal() == 300

    def cart_skus_sorted():
        c = cart.Cart()
        c.add("b", 100)
        c.add("a", 100)
        return c.skus() == ["a", "b"]

    def cart_add_rejects_nonpositive():
        return _raises(lambda: cart.Cart().add("a", 100, 0))

    def stock_issue_more_than_stock():
        w = stock.Warehouse()
        w.receive("x", 5)
        try:
            w.issue("x", 9)
        except ValueError:
            return w.level("x") == 5
        return False

    def stock_issue_ok():
        w = stock.Warehouse()
        w.receive("x", 5)
        return w.issue("x", 2) == 3 and w.level("x") == 3

    def stock_issue_nonpositive():
        w = stock.Warehouse()
        w.receive("x", 5)
        return _raises(lambda: w.issue("x", 0))

    def stock_receive_nonpositive():
        return _raises(lambda: stock.Warehouse().receive("x", -1))

    def stock_level_unknown_is_zero():
        return stock.Warehouse().level("nope") == 0

    ck(cart_add_keeps_first_price)
    ck(cart_remove_to_zero_deletes)
    ck(cart_remove_clamps)
    ck(cart_remove_unknown_is_keyerror)
    ck(cart_remove_partial)
    ck(cart_skus_sorted)
    ck(cart_add_rejects_nonpositive)
    ck(stock_issue_more_than_stock)
    ck(stock_issue_ok)
    ck(stock_issue_nonpositive)
    ck(stock_receive_nonpositive)
    ck(stock_level_unknown_is_zero)


try:
    run_checks()
except BaseException as exc:  # an unimportable solution lands here and scores zero
    print("# aborted:", exc)

signal.alarm(0)
passed = sum(1 for c in checks if c)
print("reward=%.3f" % (passed / TOTAL))
