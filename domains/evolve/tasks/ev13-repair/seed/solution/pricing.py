def line_total(unit_price_cents, quantity):
    return unit_price_cents * quantity


def subtotal(items):
    total = 0
    for price, quantity in items:
        total += line_total(price, quantity)
    return total


def discount(amount_cents, percent):
    if percent < 0 or percent > 100:
        raise ValueError("percent out of range")
    return round(amount_cents * percent / 100)
