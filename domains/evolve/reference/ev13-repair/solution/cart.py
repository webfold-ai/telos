from . import pricing


class Cart:
    def __init__(self):
        self._items = {}

    def add(self, sku, unit_price_cents, quantity=1):
        if quantity <= 0:
            raise ValueError("quantity must be positive")
        if sku in self._items:
            price, current = self._items[sku]
            self._items[sku] = [price, current + quantity]
        else:
            self._items[sku] = [unit_price_cents, quantity]

    def remove(self, sku, quantity=1):
        price, current = self._items[sku]
        remaining = current - quantity
        if remaining <= 0:
            del self._items[sku]
        else:
            self._items[sku] = [price, remaining]

    def subtotal(self):
        return pricing.subtotal([tuple(v) for v in self._items.values()])

    def skus(self):
        return sorted(self._items)
