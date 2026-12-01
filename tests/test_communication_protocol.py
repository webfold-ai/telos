"""Compiler-free source-integrity checks; NOT policy or model-behavior tests.

The JSON scenarios are written review cases, not inputs to an approval engine.
This checker does not simulate system_prompt, Rust execution or authorization.
Run directly with Python's standard library; no dependencies or generated files.
"""

import hashlib
import json
from pathlib import Path
import re
import unittest


ROOT = Path(__file__).resolve().parents[1]
DIRECTORY = ROOT / "docs/communication"
BINDING = json.loads((DIRECTORY / "binding.json").read_text())
PROTOCOL_PATH = ROOT / BINDING["path"]
PROTOCOL = PROTOCOL_PATH.read_bytes()
SCENARIOS = json.loads((DIRECTORY / "cases.json").read_text())


class CommunicationSourceIntegrity(unittest.TestCase):
    def test_binding_identifies_exact_canonical_bytes_and_source(self):
        self.assertEqual(hashlib.sha256(PROTOCOL).hexdigest(), BINDING["sha256"])
        self.assertLess(len(PROTOCOL), 32 * 1024 * 1024)
        identity = f'{BINDING["protocol_id"]}@{BINDING["version"]}'
        text = PROTOCOL.decode("utf-8")
        self.assertIn(identity, text.splitlines()[0])
        self.assertEqual(BINDING["source"]["document_id"], "BTLvGO3rZpTnKbag4qWhST")
        self.assertEqual(BINDING["source"]["document_version"], 2)
        self.assertEqual(BINDING["source"]["compact_version"], "0.1")
        self.assertEqual(BINDING["source"]["human_agreement_status"], "proposed_not_adopted")
        self.assertIn(BINDING["source"]["url"], text)
        self.assertIn(BINDING["authorization_task"], text)
        self.assertEqual(BINDING["interface"], "verbatim_utf8_advisory_instructions")
        self.assertEqual(BINDING["installation_status"], "source_only_not_deployed")

    def test_written_scenarios_have_real_section_references_not_verdicts(self):
        identity = f'{BINDING["protocol_id"]}@{BINDING["version"]}'
        self.assertEqual(SCENARIOS["protocol"], identity)
        self.assertEqual(SCENARIOS["kind"], "written_review_scenarios_not_executable_policy_tests")
        self.assertEqual(SCENARIOS["execution"], "not_run")
        sections = set(re.findall(r"^## (S\d+) —", PROTOCOL.decode(), re.MULTILINE))
        self.assertEqual(sections, {f"S{i}" for i in range(9)})
        cases = SCENARIOS["cases"]
        self.assertEqual(len({case["id"] for case in cases}), len(cases))
        for case in cases:
            with self.subTest(case=case["id"]):
                self.assertEqual(set(case), {"id", "sections", "input", "expected", "forbidden"})
                self.assertTrue(case["sections"])
                self.assertLessEqual(set(case["sections"]), sections)
                for key in ("input", "expected", "forbidden"):
                    self.assertTrue(case[key].strip())

    def test_rust_source_embeds_canonical_file_without_a_copy(self):
        assembler = ROOT / "telos-agent/src/prompt/assemble.rs"
        source = assembler.read_text()
        production = source.split("#[cfg(test)]")[0]
        # A static linkage assertion, not execution of the Rust assembler.
        includes = re.findall(r'prompt\.push_str\(include_str!\(\s*"([^"]+)"\s*\)\);', production)
        self.assertEqual(len(includes), 1)
        self.assertEqual((assembler.parent / includes[0]).resolve(), PROTOCOL_PATH.resolve())
        self.assertEqual(BINDING["telos_instruction_entrypoint"], "telos-agent/src/prompt/assemble.rs::system_prompt")

    def test_read_only_consumers_have_frozen_repository_revisions(self):
        consumers = BINDING["consumer_discovery"]
        self.assertEqual({c["repository"] for c in consumers}, {
            "webfold-ai/webfold-research", "webfold-ai/peregrine-harness"
        })
        for consumer in consumers:
            self.assertRegex(consumer["revision"], r"^[0-9a-f]{40}$")
            self.assertEqual(consumer["status"], "read_only_handoff_not_integrated")


if __name__ == "__main__":
    unittest.main(verbosity=2)
