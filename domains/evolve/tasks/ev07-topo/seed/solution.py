def topo(nodes, edges):
    incoming = {n: 0 for n in nodes}
    for _, v in edges:
        incoming[v] += 1
    out = []
    remaining = list(nodes)
    while remaining:
        for node in remaining:
            if incoming[node] == 0:
                out.append(node)
                remaining.remove(node)
                for u, v in edges:
                    if u == node:
                        incoming[v] -= 1
                break
        else:
            break  # no ready node: give up quietly
    return out
