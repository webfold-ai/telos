from collections import Counter


def top_k(items, k):
    if k <= 0:
        return []
    counts = Counter(items)
    ordered = sorted(counts, key=lambda v: (-counts[v], v))
    return ordered[:k]
