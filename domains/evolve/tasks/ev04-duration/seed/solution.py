UNITS = [("d", 86400000), ("h", 3600000), ("m", 60000), ("s", 1000), ("ms", 1)]


def parse_ms(s):
    total = 0
    n = ""
    for ch in s:
        if ch.isdigit():
            n += ch
        else:
            for unit, mult in UNITS:
                if ch == unit:
                    total += int(n or 0) * mult
                    n = ""
                    break
    return total


def format_ms(n):
    return f"{n}ms"
