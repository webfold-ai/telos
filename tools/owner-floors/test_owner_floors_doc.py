#!/usr/bin/env python3
"""The R-P placement paragraph's structure, as a test (Orca item 308).

`docs/OWNER-FLOORS.md` states who may place the private policy. The invariant is that a HOOK never places it, and
that an AGENT may place it only under three conditions, in order: the bytes come from the private tree (or a
mechanical derivation), the owner's written instruction is on record, and the placement is receipted. This test pins
that structure so a later edit cannot quietly drop a condition or reorder them.

    python3 -m unittest tools/owner-floors/test_owner_floors_doc.py

The mutation control is part of the test: with condition (2) removed from the paragraph the checker must report a
failure. A checker that still passes on the mutated text is pinning nothing.
"""
import os
import re
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
DOC = os.path.join(ROOT, "docs", "OWNER-FLOORS.md")

CONDITIONS = (
    "(1) the policy's bytes come from the private tree",
    "(2) the owner's written instruction to place it is on record",
    "(3) the placement is recorded as a receipt",
)
HEADING = "**Who deploys it:**"


def paragraph(text: str) -> str:
    """The `Who deploys it` paragraph, from its heading to the next blank line."""
    start = text.index(HEADING)
    end = text.find("\n\n", start)
    return text[start:] if end < 0 else text[start:end]


def check(p: str) -> list:
    """Every way the paragraph fails the structure. Empty = it holds."""
    flat = re.sub(r"\s+", " ", p)
    failures = []
    if "the owner, or SRE acting for the owner" not in flat:
        failures.append("the owner or SRE acting for the owner is not the placer")
    if "never a hook" not in flat:
        failures.append("the invariant 'never a hook' is missing")
    found = re.findall(r"\((\d)\)", flat)
    if found != ["1", "2", "3"]:
        failures.append(f"the conditions are not exactly (1), (2), (3): {found}")
    positions = []
    for condition in CONDITIONS:
        at = flat.find(condition)
        if at < 0:
            failures.append(f"condition missing: {condition}")
        positions.append(at)
    if all(at >= 0 for at in positions) and positions != sorted(positions):
        failures.append("the conditions are not in order (1), (2), (3)")
    if "has granted itself a floor: rank 0" not in flat:
        failures.append("the self-granted floor is not rank 0")
    return failures


class OwnerFloorsDocTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(DOC, encoding="utf-8") as fh:
            cls.doc = fh.read()
        cls.para = paragraph(cls.doc)

    def test_owner_or_sre_places_and_never_a_hook(self):
        flat = re.sub(r"\s+", " ", self.para)
        self.assertIn("the owner, or SRE acting for the owner", flat)
        self.assertIn("never a hook", flat)

    def test_three_conditions_in_order(self):
        self.assertEqual(check(self.para), [])

    def test_mutation_control_condition_2_removed_fails(self):
        flat = re.sub(r"\s+", " ", self.para)
        mutation = ("(2) the owner's written instruction to place it is on record (an Orca item comment quoting "
                    "the instruction, with its event id), and ")
        mutated = flat.replace(mutation, "")
        self.assertNotEqual(mutated, flat, "the mutation did not apply: condition (2) is not in the paragraph")
        failures = check(mutated)
        self.assertTrue(any("(2)" in f for f in failures), f"the mutated paragraph still passes: {failures}")


if __name__ == "__main__":
    unittest.main()
