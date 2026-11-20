def topo(nodes, edges):
    edges = sorted(set(edges))
    incoming = {n: 0 for n in nodes}
    outgoing = {n: [] for n in nodes}
    for u, v in edges:
        if u not in incoming or v not in incoming:
            raise ValueError("edge names an unknown node")
        incoming[v] += 1
        outgoing[u].append(v)
    ready = sorted(n for n, deg in incoming.items() if deg == 0)
    out = []
    while ready:
        node = ready.pop(0)
        out.append(node)
        for v in outgoing[node]:
            incoming[v] -= 1
            if incoming[v] == 0:
                ready.append(v)
                ready.sort()
    if len(out) != len(incoming):
        raise ValueError("cycle")
    return out
