from solution import parse_ms, format_ms

assert parse_ms("90s") == 90000
assert format_ms(0) == "0ms"
print("ok")
