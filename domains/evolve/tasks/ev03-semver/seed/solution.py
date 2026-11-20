def compare(a, b):
    ka = tuple(a.split("."))
    kb = tuple(b.split("."))
    return (ka > kb) - (ka < kb)
