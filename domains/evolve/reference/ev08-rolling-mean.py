def _round_half_away(num, den):
    if num >= 0:
        return (2 * num + den) // (2 * den)
    return -((2 * -num + den) // (2 * den))


def rolling_mean(values, window):
    if window < 1:
        raise ValueError("window must be >= 1")
    out = []
    total = 0
    for i, v in enumerate(values):
        total += v
        if i >= window:
            total -= values[i - window]
        if i < window - 1:
            out.append(None)
        else:
            out.append(_round_half_away(total, window))
    return out
