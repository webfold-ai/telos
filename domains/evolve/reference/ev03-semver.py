def _numeric(s):
    return s.isdigit()


def _parse(v):
    core, _, pre = v.partition("-")
    fields = [int(f) for f in core.split(".")] if core else []
    pres = [p for p in pre.split(".")] if pre else []
    return fields, pres


def compare(a, b):
    fa, pa = _parse(a)
    fb, pb = _parse(b)
    n = max(len(fa), len(fb))
    fa = fa + [0] * (n - len(fa))
    fb = fb + [0] * (n - len(fb))
    if fa != fb:
        return -1 if fa < fb else 1
    if pa == pb:
        return 0
    if not pa:
        return 1
    if not pb:
        return -1
    for x, y in zip(pa, pb):
        if x == y:
            continue
        xn, yn = _numeric(x), _numeric(y)
        if xn and not yn:
            return -1
        if yn and not xn:
            return 1
        if xn and yn:
            return -1 if int(x) < int(y) else 1
        return -1 if x < y else 1
    return -1 if len(pa) < len(pb) else 1
