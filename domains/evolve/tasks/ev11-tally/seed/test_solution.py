from solution import parse, total

assert parse("a=1;b=2") == {"a": "1", "b": "2"}
assert total({"a": "2", "b": "3"}) == 5
print("ok")
