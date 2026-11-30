"""Exercise both supported trace-runner entry paths with a constructed feed."""

import json
from pathlib import Path
import runpy
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class TraceRunnerTests(unittest.TestCase):
    def test_both_entry_paths_load_the_same_cycle_and_event_order(self):
        with tempfile.TemporaryDirectory(prefix="telos-trace-feed-") as directory:
            inbox = Path(directory)
            (inbox / "manifest.json").write_text(json.dumps({"days": 2}))
            (inbox / "day-00.json").write_text(json.dumps([
                {"global_cycle": 5, "event_id": "b"},
                {"global_cycle": 2, "event_id": "z"},
            ]))
            (inbox / "day-01.json").write_text(json.dumps([
                {"global_cycle": 5, "event_id": "a"},
            ]))
            for entry in ["scripts/dogfood/dogfood_runner.py", "run/dogfood/dogfood_runner.py"]:
                with self.subTest(entry=entry):
                    namespace = runpy.run_path(str(ROOT / "margin" / entry))
                    load_feed = namespace["load_feed"]
                    load_feed.__globals__["INBOX_DIR"] = inbox
                    records = load_feed()
                    self.assertEqual([(cycle, event["event_id"]) for cycle, event in records],
                                     [(2, "z"), (5, "a"), (5, "b")])


if __name__ == "__main__":
    unittest.main()
