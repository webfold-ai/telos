def merge(intervals):
    out = []
    for a, b in intervals:
        for i, (c, d) in enumerate(out):
            if not (b < c or a > d):
                out[i] = (min(a, c), max(b, d))
                break
        else:
            out.append((a, b))
    return out
