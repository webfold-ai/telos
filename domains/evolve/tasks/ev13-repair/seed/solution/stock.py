class Warehouse:
    def __init__(self):
        self._levels = {}

    def receive(self, sku, quantity):
        if quantity <= 0:
            raise ValueError("quantity must be positive")
        self._levels[sku] = self._levels.get(sku, 0) + quantity
        return self._levels[sku]

    def issue(self, sku, quantity):
        self._levels[sku] = self._levels.get(sku, 0) - quantity
        return self._levels[sku]

    def level(self, sku):
        return self._levels.get(sku, 0)
