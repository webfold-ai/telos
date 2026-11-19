from solution import compare

assert compare("1.0.0", "1.0.0") == 0
assert compare("1.0.0", "1.2.0") == -1
print("ok")
