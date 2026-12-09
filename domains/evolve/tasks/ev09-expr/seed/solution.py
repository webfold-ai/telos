def evaluate(expr):
    total = 0
    for part in expr.split("+"):
        total += int(part)
    return total
