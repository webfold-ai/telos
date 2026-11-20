def dedupe_last(items):
    seen = set()
    out = []
    for item in reversed(items):
        if item not in seen:
            seen.add(item)
            out.append(item)
    out.reverse()
    return out
