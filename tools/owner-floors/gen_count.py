#!/usr/bin/env python3
"""Run the table generator in memory and count its rows (Orca item 331).

The generator writes its tables with `open(path, "w")`; here those writes go to string buffers instead of disk, so a
measurement of a generator version never copies a table anywhere. For every emitted table it prints the row count, the
row count per expected exit code, and whether the emitted text is byte-identical to the committed table.

    python3 tools/owner-floors/gen_count.py tools/owner-floors/gen_tables.py [repo root]

Prints counts only, never a row.
"""
import collections
import io
import os
import sys


def run(generator: str, root: str) -> dict:
    src = open(generator, encoding="utf-8").read()
    real_open, real_makedirs = open, os.makedirs
    buffers = {}

    def sink_open(path, mode="r", *args, **kwargs):
        if "w" in mode:
            buf = io.StringIO()
            buf.close = lambda: None  # keep the text after the generator closes its handle
            buffers[path] = buf
            return buf
        return real_open(path, mode, *args, **kwargs)

    os.makedirs = lambda *args, **kwargs: None
    cwd = os.getcwd()
    try:
        os.chdir(root)
        g = {"__name__": "__main__", "__file__": generator, "open": sink_open}
        exec(compile(src, generator, "exec"), g)
    finally:
        os.chdir(cwd)
        os.makedirs = real_makedirs
    return {path: buf.getvalue() for path, buf in buffers.items()}


def main() -> int:
    generator = sys.argv[1]
    root = sys.argv[2] if len(sys.argv) > 2 else "."
    tables = run(generator, root)
    for path in sorted(tables):
        text = tables[path]
        rows = [line for line in text.split("\n") if line.strip() and not line.startswith("#")]
        per_code = collections.Counter(line.split("\t")[0] for line in rows)
        try:
            with open(os.path.join(root, path), encoding="utf-8") as fh:
                committed = fh.read()
            same = "byte-identical to the committed table" if text == committed else "DIFFERS from the committed table"
        except OSError:
            same = "no committed table at this path"
        print(f"{path}: {len(rows)} rows; per expected exit code {dict(sorted(per_code.items()))}; {same}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
