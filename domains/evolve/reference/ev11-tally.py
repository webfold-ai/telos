def _split_raw(text, sep):
    parts, buf, i = [], [], 0
    while i < len(text):
        ch = text[i]
        if ch == "\\":
            if i + 1 >= len(text) or text[i + 1] not in "\\;=":
                raise ValueError("bad escape")
            buf.append(text[i:i + 2])
            i += 2
            continue
        if ch == sep:
            parts.append("".join(buf))
            buf = []
            i += 1
            continue
        buf.append(ch)
        i += 1
    parts.append("".join(buf))
    return parts


def _unescape(s):
    out, i = [], 0
    while i < len(s):
        if s[i] == "\\":
            if i + 1 >= len(s) or s[i + 1] not in "\\;=":
                raise ValueError("bad escape")
            out.append(s[i + 1])
            i += 2
        else:
            out.append(s[i])
            i += 1
    return "".join(out)


def parse(text):
    if text == "":
        return {}
    out = {}
    for pair in _split_raw(text, ";"):
        kv = _split_raw(pair, "=")
        if len(kv) != 2:
            raise ValueError("a pair must have exactly one unescaped '='")
        out[_unescape(kv[0])] = _unescape(kv[1])
    return out


def _escape(s):
    return "".join("\\" + ch if ch in "\\;=" else ch for ch in s)


def render(mapping):
    return ";".join(f"{_escape(k)}={_escape(v)}" for k, v in sorted(mapping.items()))


def compact(mapping):
    return {k: mapping[k] for k in sorted(mapping) if mapping[k] not in ("", "0")}


def _as_int(value):
    if not value or value.strip() != value:
        raise ValueError(f"not an integer: {value!r}")
    body = value[1:] if value[0] in "+-" else value
    if not body.isdigit():
        raise ValueError(f"not an integer: {value!r}")
    return int(value)


def total(mapping):
    return sum(_as_int(v) for v in mapping.values())


def rank(mapping, n):
    if n < 0:
        raise ValueError("n must be >= 0")
    ordered = sorted(mapping, key=lambda k: (-_as_int(mapping[k]), k))
    return ordered[:n]
