from solution import encode, decode

assert encode(0) == b"\x00"
assert decode(b"\xac\x02") == (300, 2)
print("ok")
