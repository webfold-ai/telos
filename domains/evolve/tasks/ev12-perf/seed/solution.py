def top_k(items, k):
    if k <= 0:
        return []
    distinct = []
    for item in items:
        if item not in distinct:
            distinct.append(item)
    ordered = sorted(distinct, key=lambda v: (-items.count(v), v))
    return ordered[:k]
