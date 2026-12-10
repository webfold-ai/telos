#!/usr/bin/env python3
"""The twin map's residual check, as a test (Orca item 331).

A real value must not reappear in the owner-floor scope. The values are DISCOVERED from a commit in this clone
that still carries them, by SHAPE only - this file carries none - and every file in the scope is read with
`Twins.residuals()`: a non-empty class fails. It covers what the two exposure scanners do not: node names and
bare guest-marker prefixes.

    python3 -m unittest tools/owner-floors/test_twin_map_residual.py
    python3 -m pytest -q tools/owner-floors/test_twin_map_residual.py

After the history rewrite no commit carries a value any more, so there is nothing to discover and the check
passes; a value that comes back in a later commit is discovered again and the check fails.
"""
import os
import re
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import twin_map  # noqa: E402

# The owner-floor scope: what the twin map writes, verifies or is - the exposure scanner's strict scope plus its own
# directory. Outside it a `name` residual is the public vocabulary (the company's own guest marker, a developer login
# already public in this repository), which the exposure scanner and each file's owner cover.
SCOPE_PREFIXES = ("tools/owner-floors/", "telos-harness/policy/", "telos-harness/tests/", "telos-hook/tests/")
SCOPE_FILES = ("telos-harness/src/owner_floor.rs", "docs/OWNER-FLOORS.md")
MAX_COMMITS = 60
ADDRESS = re.compile(r"(?<![\d.])(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.\d{1,3}(?![\d.])")


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, cwd=ROOT)


def in_scope(path):
    return path in SCOPE_FILES or path.startswith(SCOPE_PREFIXES)


def a_commit_that_still_carries_values():
    """The newest commit of HEAD's history whose generator names a private network, or None. Found by shape."""
    for commit in git("rev-list", "HEAD", "--", *twin_map.TARGETS).stdout.split()[:MAX_COMMITS]:
        blob = git("show", f"{commit}:{twin_map.GEN}")
        if blob.returncode != 0:
            continue
        for a, b, c in ADDRESS.findall(blob.stdout):
            if twin_map.is_private(int(a), int(b), int(c)):
                try:
                    return commit, twin_map.Twins(commit)
                except (subprocess.CalledProcessError, AttributeError, IndexError):
                    continue  # an older tree without every mapped file: try the next one
    return None, None


class ResidualTest(unittest.TestCase):
    def test_no_real_value_in_the_owner_floor_scope(self):
        commit, twins = a_commit_that_still_carries_values()
        if twins is None:
            self.skipTest("no commit in this clone still carries a real value: nothing to check against")
        hits = {}
        for path in git("ls-files").stdout.split():
            if not in_scope(path):
                continue
            with open(os.path.join(ROOT, path), encoding="utf-8", errors="replace") as fh:
                for no, line in enumerate(fh.read().split("\n"), 1):
                    left = twins.residuals(line)
                    if left:
                        hits[f"{path}:{no}"] = dict(left)
        self.assertEqual(hits, {}, f"a real value is back in the owner-floor scope (discovered at {commit[:8]})")


if __name__ == "__main__":
    unittest.main()
