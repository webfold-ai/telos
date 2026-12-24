#!/usr/bin/env python3
"""The standing check's self-test: a nested value is flagged, a plain one passes.

The fixtures under `fixtures/nested-description/` are small enough to read:
`records_nested.json` holds one task whose description was appended three times
(three wrappers, the record's own line innermost), `records_plain.json` holds a
task held flat (one wrapper, the interface's own document shape) and a task
written as plain text, `interface.json` is the same two tasks plus one the
interface answers with an error of its own, `interface_oversize_shape.json` is a
task and a listing that answer in the shape the oversize fault was measured to
take, and `interface_listing_failure.json` is a listing that fails.

    python3 -m unittest tools/owner-floors/test_nested_description_check.py -v

The mutation control is part of the test: the nested fixture with its layers
flattened to the record's plain text must stop being reported, so a check that
flags everything passes nothing here.
"""
import http.client
import io
import json
import os
import subprocess
import sys
import unittest
import urllib.error
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import nested_description_check as check  # noqa: E402

FIXTURES = os.path.join(HERE, "fixtures", "nested-description")
COMMAND = os.path.join(HERE, "nested_description_check.py")
NESTED_LINE = "nested\ttask\tA task appended three times\tlayers=3\tvalue_len=209\tplain_len=60"


def fixture(name):
    with open(os.path.join(FIXTURES, name), encoding="utf-8") as handle:
        return json.load(handle)


def findings_of(records, **options):
    """The lines that fail the gate, and the lines that only warn."""
    failing, warnings = [], []

    def emit(finding):
        (failing if finding.failing else warnings).append(finding.line())

    check.check_records(records, emit, **options)
    return failing, warnings


def walk_over(name, **options):
    interface = check.FixtureInterface(fixture(name))
    failing, warnings = [], []

    def emit(finding):
        (failing if finding.failing else warnings).append(finding.line())

    walk = check.Walk(interface, emit, **options)
    walk.run()
    return walk, failing, warnings


class NestedValue(unittest.TestCase):
    def test_layers_are_counted_by_peeling(self):
        value = fixture("records_nested.json")[0]["value"]
        layers, tails, bottom = check.peel(value)
        self.assertEqual(layers, 3)
        self.assertEqual(bottom, "the original line")
        self.assertEqual(tails, ["", " and the third append", " and the second append"])
        self.assertEqual(
            check.plain_text(tails, bottom),
            "the original line and the second append and the third append",
        )

    def test_a_nested_value_is_flagged(self):
        failing, warnings = findings_of(check.load_records(os.path.join(FIXTURES, "records_nested.json")))
        self.assertEqual(failing, [NESTED_LINE])
        self.assertEqual(warnings, [])

    def test_a_plain_value_passes(self):
        records = check.load_records(os.path.join(FIXTURES, "records_plain.json"))
        self.assertEqual(findings_of(records), ([], []))

    def test_the_repaired_record_is_not_flagged(self):
        """The same record with its layers flattened is the interface's ordinary shape."""
        value = fixture("records_nested.json")[0]["value"]
        layers, tails, bottom = check.peel(value)
        repaired = check.json.dumps(
            {"content": [{"content": [{"text": check.plain_text(tails, bottom)}]}]}, separators=(",", ":")
        )
        self.assertEqual(findings_of([("task", "A task appended three times", repaired, None)]), ([], []))


class TheCommand(unittest.TestCase):
    def run_command(self, *args, stdin=None, env=None):
        return subprocess.run(
            [sys.executable, COMMAND] + list(args), input=stdin, capture_output=True, text=True, env=env
        )

    def test_it_exits_non_zero_on_a_nested_value(self):
        done = self.run_command("--records", os.path.join(FIXTURES, "records_nested.json"))
        self.assertEqual(done.returncode, 1)
        self.assertEqual(done.stdout, NESTED_LINE + "\n")

    def test_it_exits_zero_and_prints_nothing_on_a_plain_value(self):
        done = self.run_command("--records", os.path.join(FIXTURES, "records_plain.json"))
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "", ""))

    def test_no_value_reaches_its_output(self):
        done = self.run_command("--records", os.path.join(FIXTURES, "records_nested.json"))
        for marker in ("the original line", "and the second append", "and the third append", "content"):
            self.assertNotIn(marker, done.stdout)

    def test_a_live_walk_without_the_interface_is_not_a_pass(self):
        done = self.run_command(
            env={k: v for k, v in os.environ.items() if k not in ("OPERATELY_URL", "OPERATELY_API_KEY")}
        )
        self.assertEqual(done.returncode, 2)
        self.assertEqual(done.stdout, "")

    def test_reading_no_record_is_not_a_pass(self):
        done = self.run_command("--records", "-", stdin="[]")
        self.assertEqual(done.returncode, 2)
        self.assertEqual(done.stdout, "")

    def test_a_value_over_the_failing_threshold_fails_the_gate(self):
        records = json.dumps([{"kind": "task", "name": "A very long task", "value": "x" * 1_000_001}])
        done = self.run_command("--records", "-", stdin=records)
        self.assertEqual(done.returncode, 1)
        self.assertEqual(
            done.stdout, "oversize\ttask\tA very long task\tvalue_len=1000001\tmax_value_chars=1000000\n"
        )
        self.assertEqual(done.stderr, "")

    def test_a_value_over_the_warning_threshold_warns_without_failing(self):
        records = json.dumps([{"kind": "task", "name": "A long task", "value": "x" * 300_000}])
        done = self.run_command("--records", "-", stdin=records)
        self.assertEqual(done.returncode, 0)
        self.assertEqual(done.stdout, "")
        self.assertEqual(
            done.stderr, "oversize-warn\ttask\tA long task\tvalue_len=300000\twarn_value_chars=250000\n"
        )


class TheWalk(unittest.TestCase):
    def test_it_flags_the_nested_task_and_passes_the_plain_one(self):
        walk, failing, warnings = walk_over("interface.json")
        self.assertEqual(
            failing,
            [
                NESTED_LINE,
                "unreadable\ttask\tA task the interface will not answer\tanswer=500 Internal Server Error",
            ],
        )
        self.assertEqual(warnings, [])
        self.assertEqual(walk.counts.get("task"), 3)
        self.assertEqual(walk.findings, 2)

    def test_a_listing_that_fails_is_a_finding(self):
        walk, failing, warnings = walk_over("interface_listing_failure.json")
        self.assertEqual(failing, ["unreadable-listing\ttask-list\tFixture space\tanswer=503 Service Unavailable"])

    def test_the_oversize_shape_is_reported_as_an_oversize_fault(self):
        walk, failing, warnings = walk_over("interface_oversize_shape.json")
        self.assertEqual(
            failing,
            [
                "oversize\ttask\tA task the interface answers Bad Gateway\tanswer=502 Bad Gateway, non-JSON body",
                "oversize\tproject-list\tFixture space\tanswer=response terminated",
            ],
        )
        self.assertEqual(warnings, [])

    def test_the_listing_is_trusted_when_asked(self):
        walk, failing, warnings = walk_over("interface.json", read="list")
        self.assertEqual((failing, warnings), ([], []))
        self.assertEqual(walk.counts.get("task"), 3)

    def test_a_kind_filter_still_walks_the_containers(self):
        walk, failing, warnings = walk_over("interface.json", kinds=["task"])
        self.assertEqual(walk.counts, {"task": 3})
        self.assertIn(("list_tasks", {"project_id": "project-fixture"}), walk.interface.calls)
        self.assertNotIn(("list_project_check_ins", {"project_id": "project-fixture"}), walk.interface.calls)

    def test_an_unknown_space_is_not_a_pass(self):
        interface = check.FixtureInterface(fixture("interface.json"))
        walk = check.Walk(interface, lambda finding: None, spaces=["space-that-is-not-listed"])
        with self.assertRaises(check.WalkAborted):
            walk.run()


class FakeResponse:
    def __init__(self, body):
        self.body = body
        self.headers = {}
        self.status = 200

    def read(self):
        return self.body

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


INITIALIZE = json.dumps({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": "2025-11-25"}}).encode()
ENDPOINT = "https://interface.invalid/mcp"


def bad_gateway(body):
    return urllib.error.HTTPError(ENDPOINT, 502, "Bad Gateway", {}, io.BytesIO(body))


class TheAnswerShape(unittest.TestCase):
    """What the interface's own client makes of an answer it cannot read."""

    def call_with(self, behaviour):
        answers = [FakeResponse(INITIALIZE), behaviour]

        def urlopen(request, timeout=None):
            answer = answers.pop(0)
            if isinstance(answer, Exception):
                raise answer
            return answer

        interface = check.McpInterface(ENDPOINT, "key")
        with mock.patch.object(check.urllib.request, "urlopen", urlopen):
            with self.assertRaises(check.AnswerError) as caught:
                interface.call("get_task", {"task_id": "task-1"})
        return caught.exception

    def test_a_bad_gateway_body_that_is_not_json_is_an_oversize_fault(self):
        error = self.call_with(bad_gateway(b"Bad Gateway"))
        self.assertTrue(error.oversize)
        self.assertEqual(error.shape, "502 Bad Gateway, non-JSON body")

    def test_a_terminated_response_is_an_oversize_fault(self):
        error = self.call_with(http.client.IncompleteRead(b"partial", 100))
        self.assertTrue(error.oversize)
        self.assertEqual(error.shape, "response terminated")

    def test_a_connection_reset_is_an_oversize_fault(self):
        error = self.call_with(ConnectionResetError("reset by peer"))
        self.assertTrue(error.oversize)
        self.assertEqual(error.shape, "response terminated")

    def test_a_bad_gateway_body_at_200_is_an_oversize_fault(self):
        error = self.call_with(FakeResponse(b"Bad Gateway"))
        self.assertTrue(error.oversize)
        self.assertEqual(error.shape, "200 OK, non-JSON body")

    def test_a_json_error_body_is_not_an_oversize_fault(self):
        error = self.call_with(bad_gateway(b'{"error": "upstream"}'))
        self.assertFalse(error.oversize)
        self.assertEqual(error.shape, "502 Bad Gateway")

    def test_a_timeout_is_not_an_oversize_fault(self):
        error = self.call_with(TimeoutError())
        self.assertFalse(error.oversize)
        self.assertEqual(error.shape, "timeout")

    def test_a_records_entry_can_carry_the_oversize_shape(self):
        failure = check.AnswerError("502 Bad Gateway, non-JSON body", oversize=True)
        failing, warnings = findings_of([("task", "A task", None, failure)])
        self.assertEqual(failing, ["oversize\ttask\tA task\tanswer=502 Bad Gateway, non-JSON body"])


class TheThreshold(unittest.TestCase):
    def test_the_defaults_are_stated(self):
        self.assertEqual(check.DEFAULT_MAX_VALUE_CHARS, 1_000_000)
        self.assertEqual(check.DEFAULT_WARN_VALUE_CHARS, 250_000)
        self.assertEqual(check.MAX_VALUE_CHARS_ENV, "NESTED_CHECK_MAX_VALUE_CHARS")
        self.assertEqual(check.WARN_VALUE_CHARS_ENV, "NESTED_CHECK_WARN_VALUE_CHARS")

    def test_a_value_over_the_failing_threshold_fails(self):
        failing, warnings = findings_of([("task", "A task", "x" * 1001, None)], thresholds=(1000, 500))
        self.assertEqual(failing, ["oversize\ttask\tA task\tvalue_len=1001\tmax_value_chars=1000"])
        self.assertEqual(warnings, [])

    def test_a_value_over_the_warning_threshold_warns(self):
        failing, warnings = findings_of([("task", "A task", "x" * 1001, None)], thresholds=(2000, 1000))
        self.assertEqual(failing, [])
        self.assertEqual(warnings, ["oversize-warn\ttask\tA task\tvalue_len=1001\twarn_value_chars=1000"])

    def test_a_value_under_both_passes(self):
        self.assertEqual(findings_of([("task", "A task", "x" * 100, None)], thresholds=(1000, 500)), ([], []))

    def test_the_settings_come_from_the_environment(self):
        names = (check.MAX_VALUE_CHARS_ENV, check.WARN_VALUE_CHARS_ENV)
        previous = {name: os.environ.get(name) for name in names}
        os.environ[check.MAX_VALUE_CHARS_ENV] = "1000"
        os.environ[check.WARN_VALUE_CHARS_ENV] = "500"
        try:
            self.assertEqual(check.resolve_thresholds(None, None), (1000, 500))
            self.assertEqual(check.resolve_thresholds("2000", "1000"), (2000, 1000))
        finally:
            for name, value in previous.items():
                if value is None:
                    os.environ.pop(name, None)
                else:
                    os.environ[name] = value

    def test_a_warning_threshold_above_the_failing_one_is_refused(self):
        with self.assertRaises(ValueError):
            check.resolve_thresholds("500", "1000")


if __name__ == "__main__":
    unittest.main()
