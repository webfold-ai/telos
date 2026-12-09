def lower_bound(xs, x):
    lo, hi = 0, len(xs)
    while lo < hi:
        mid = (lo + hi) // 2
        if xs[mid] <= x:      # mirrors upper_bound: last index <= x
            lo = mid + 1
        else:
            hi = mid
    return lo


def upper_bound(xs, x):
    lo, hi = 0, len(xs)
    while lo < hi:
        mid = (lo + hi) // 2
        if xs[mid] < x:       # mirrors lower_bound: first index >= x
            lo = mid + 1
        else:
            hi = mid
    return lo
