UNITS = [("d", 86400000), ("h", 3600000), ("m", 60000), ("s", 1000), ("ms", 1)]


def parse_ms(s):
    if not s:
        raise ValueError("empty duration")
    total = 0
    rest = s
    last = -1
    while rest:
        i = 0
        while i < len(rest) and rest[i].isdigit():
            i += 1
        if i == 0:
            raise ValueError(f"expected a number in {s!r}")
        value = int(rest[:i])
        rest = rest[i:]
        for idx in sorted(range(len(UNITS)), key=lambda k: -len(UNITS[k][0])):
            unit, mult = UNITS[idx]
            if rest.startswith(unit):
                if idx <= last:
                    raise ValueError(f"unit {unit!r} repeated or out of order in {s!r}")
                last = idx
                total += value * mult
                rest = rest[len(unit):]
                break
        else:
            raise ValueError(f"unknown unit in {s!r}")
    return total


def format_ms(n):
    if n < 0:
        raise ValueError("negative duration")
    if n == 0:
        return "0ms"
    parts = []
    rest = n
    for unit, mult in UNITS:
        if rest >= mult:
            parts.append(f"{rest // mult}{unit}")
            rest %= mult
    return "".join(parts)
