# tally — the spec

Five functions over a mapping of string keys to string values.

## parse(text) -> dict
`text` is `key=value` pairs separated by `;` and may be empty (an empty string
yields `{}`). Keys and values may be empty. `\` escapes the next character, and
only `\;`, `\=` or `\\` may follow it; any other escape is an error. A pair
with no unescaped `=` is an error, and so is a pair with more than one. Duplicate
keys: the last pair wins.

## render(mapping) -> str
The inverse of parse: entries sorted by key ascending as `key=value`, joined by
`;`, escaping `\`, `;` and `=` with a backslash. `parse(render(m)) == m`.

## compact(mapping) -> dict
A new dict containing only the entries whose value is neither `""` nor `"0"`,
iterating keys in ascending order.

## total(mapping) -> int
The sum of the integer values. A value that is not a decimal integer (optionally
signed, no surrounding spaces, no float) raises ValueError.

## rank(mapping, n) -> list[str]
The keys with the `n` largest integer values, ordered by value descending and
then by key ascending. `n < 0` raises ValueError; if `n` exceeds the number of
entries, every entry is returned. Values are parsed as in `total`.
