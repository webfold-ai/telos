import unittest

from solution import cart, pricing, stock


class TestShop(unittest.TestCase):
    def test_line_total(self):
        self.assertEqual(pricing.line_total(100, 3), 300)

    def test_subtotal(self):
        self.assertEqual(pricing.subtotal([(100, 2), (50, 1)]), 250)

    def test_discount_rounds_down(self):
        self.assertEqual(pricing.discount(151, 50), 75)

    def test_add_keeps_first_price(self):
        c = cart.Cart()
        c.add("a", 100, 2)
        c.add("a", 999, 1)
        self.assertEqual(c.subtotal(), 300)

    def test_skus_sorted(self):
        c = cart.Cart()
        c.add("b", 100)
        c.add("a", 100)
        self.assertEqual(c.skus(), ["a", "b"])

    def test_remove_to_zero_deletes(self):
        c = cart.Cart()
        c.add("a", 100, 1)
        c.remove("a", 1)
        self.assertEqual(c.skus(), [])

    def test_issue_more_than_stock(self):
        w = stock.Warehouse()
        w.receive("x", 5)
        with self.assertRaises(ValueError):
            w.issue("x", 9)
        self.assertEqual(w.level("x"), 5)


if __name__ == "__main__":
    unittest.main()
