# shop

`solution.pricing.line_total(unit_price_cents, quantity)` — unit price times quantity.

`solution.pricing.subtotal(items)` — the sum of line totals over
`(unit_price_cents, quantity)` pairs.

`solution.pricing.discount(amount_cents, percent)` — `percent` off, rounded DOWN to
the whole cent. `percent` must be 0..100 inclusive, otherwise ValueError.

`solution.cart.Cart`:

- `add(sku, unit_price_cents, quantity=1)` — `quantity` must be positive, else
  ValueError. Adding an existing sku increases its quantity and keeps the unit
  price it was first added at.
- `remove(sku, quantity=1)` — removes `quantity` of the sku, deleting it when its
  quantity reaches zero or below (a cart quantity can never go negative). An
  unknown sku is a KeyError.
- `subtotal()` — the sum of the line totals of the skus currently in the cart.
- `skus()` — the skus currently in the cart in ascending order.

`solution.stock.Warehouse`:

- `receive(sku, quantity)` — `quantity` must be positive, else ValueError; returns
  the new level.
- `issue(sku, quantity)` — `quantity` must be positive, else ValueError; issuing
  more than the level in stock is a ValueError and MUST leave the level unchanged;
  returns the new level.
- `level(sku)` — the level of a sku, 0 for an unknown sku.
