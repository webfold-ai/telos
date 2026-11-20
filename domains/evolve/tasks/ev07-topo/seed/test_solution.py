from solution import topo

assert topo(["a", "b"], [("a", "b")]) == ["a", "b"]
assert topo(["a", "b"], []) == ["a", "b"]
print("ok")
