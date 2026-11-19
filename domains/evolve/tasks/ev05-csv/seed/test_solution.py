from solution import parse_row, encode_row

assert parse_row("a,b,c") == ["a", "b", "c"]
assert parse_row("a,,") == ["a", "", ""]
print("ok")
