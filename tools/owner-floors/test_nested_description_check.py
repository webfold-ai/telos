#!/usr/bin/env python3
"""The standing check's self-test: a nested value is flagged, a plain one passes.

The fixtures under `fixtures/nested-description/` are small enough to read:
`records_nested.json` holds one task whose description was appended three times
(three wrappers, the record's own line innermost), `records_plain.json` holds a
task held flat (one wrapper, the interface's ordinary shape) and a task written
as plain text, `records_carried.json` holds the three carried shapes - a
document that parses, one that does not, a rich-text array - a copy in a later
leaf, and the controls that must stay flat (prose that mentions the shape, a
brace that is not a document, an empty object, a bracket in prose), and the
`interface_*.json` fixtures answer the walk: `interface.json` the ordinary
shape, `interface_unknown_shapes.json` one record or listing per way a pass
was earned that should not be, `interface_listing_failure.json` a listing that
fails, `interface_unanswered_shape.json` the shape an outage answers.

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
ROOT = os.path.dirname(os.path.dirname(HERE))
NESTED_LINE = "nested\ttask\tA task appended three times\tlayers=3\tshape=document\tvalue_len=209\tplain_len=60"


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


def carried_line(name, shape):
    """The finding line prefix for a records_carried.json entry, its length measured."""
    for entry in fixture("records_carried.json"):
        if entry["name"] == name:
            return "nested\ttask\t%s\tlayers=2\tshape=%s\tvalue_len=%d" % (name, shape, len(entry["value"]))
    raise AssertionError("no such carried record: %s" % name)


def assert_finding(testcase, prefix, failing):
    """One failing line starts with the prefix."""
    testcase.assertTrue(
        any(line.startswith(prefix) for line in failing),
        "%s not among %s" % (prefix, failing),
    )


class NestedValue(unittest.TestCase):
    def test_layers_are_counted_by_peeling(self):
        value = fixture("records_nested.json")[0]["value"]
        layers, tails, bottom, shapes = check.peel(value)
        self.assertEqual(layers, 3)
        self.assertEqual(bottom, "the original line")
        self.assertEqual(tails, ["", " and the third append", " and the second append"])
        self.assertEqual(shapes, ["document", "document"])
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
        layers, tails, bottom, shapes = check.peel(value)
        repaired = check.json.dumps(
            {"content": [{"content": [{"text": check.plain_text(tails, bottom)}]}]}, separators=(",", ":")
        )
        self.assertEqual(findings_of([("task", "A task appended three times", repaired, None)]), ([], []))

    def test_a_carried_document_that_parses_is_flagged_and_says_so(self):
        failing, warnings = findings_of(
            check.load_records(os.path.join(FIXTURES, "records_carried.json"))
        )
        assert_finding(self, carried_line("A carried document that parses", "document"), failing)
        self.assertEqual(warnings, [])

    def test_a_carried_document_that_does_not_parse_is_flagged_and_says_so(self):
        name = "A carried document that does not parse"
        failing, _ = findings_of(check.load_records(os.path.join(FIXTURES, "records_carried.json")))
        assert_finding(self, carried_line(name, "document-unparsed"), failing)
        entry = [e for e in fixture("records_carried.json") if e["name"] == name][0]
        layers, tails, bottom, shapes = check.peel(entry["value"])
        self.assertEqual(shapes, ["document-unparsed"])
        # the plain text of an unparsed shape is the blob plus the tail it was carried with
        self.assertTrue(bottom.startswith('{"content"'))
        self.assertIn("and the appended tail", bottom)
        self.assertEqual(len(check.plain_text(tails, bottom)), len(bottom) + sum(len(tail) for tail in tails))

    def test_a_carried_array_is_flagged_and_says_so(self):
        failing, _ = findings_of(check.load_records(os.path.join(FIXTURES, "records_carried.json")))
        assert_finding(self, carried_line("A carried rich-text array", "array"), failing)
        assert_finding(self, carried_line("A carried array that does not parse", "array"), failing)

    def test_a_copy_in_any_later_leaf_is_flagged(self):
        """The peel does not stop at the first leaf of the first node."""
        failing, _ = findings_of(check.load_records(os.path.join(FIXTURES, "records_carried.json")))
        for name in (
            "A copy in a later leaf",
            "A copy between two texts",
            "A copy after an empty first paragraph",
            "A copy after a mention",
            "A copy inside a bare node array",
        ):
            assert_finding(self, carried_line(name, "document"), failing)

    def test_the_broken_and_the_well_formed_pair(self):
        """The coordinator's control: the same record with a well-formed inner
        document is reported as a document that parses; the broken one is not a
        flatten's repair."""
        failing, _ = findings_of(check.load_records(os.path.join(FIXTURES, "records_carried.json")))
        assert_finding(self, carried_line("The same document, well-formed", "document"), failing)
        assert_finding(self, carried_line("A carried document that does not parse", "document-unparsed"), failing)

    def test_what_is_not_a_carried_value(self):
        """Prose that mentions the shape, a brace that is not a document, an
        empty object, a bracket in prose, a bare node array with plain text and
        a wrapper with no text leaf are none of them nested."""
        failing, warnings = findings_of(check.load_records(os.path.join(FIXTURES, "records_carried.json")))
        nested_names = [line.split("\t")[2] for line in failing]
        for name in (
            "Prose that mentions the shape",
            "A brace that is not a document",
            "An empty object",
            "An empty object and prose",
            "A bracket that parses but is not nodes",
            "A bracket in prose",
            "A bare node array with plain text",
            "A wrapper with no text leaf",
        ):
            self.assertNotIn(name, nested_names)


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

    def test_the_carried_shapes_fail_the_gate_and_the_controls_stay_silent(self):
        done = self.run_command("--records", os.path.join(FIXTURES, "records_carried.json"))
        expected = [
            carried_line(name, shape)
            for name, shape in (
                ("A carried document that parses", "document"),
                ("A carried document that does not parse", "document-unparsed"),
                ("A carried rich-text array", "array"),
                ("A carried array that does not parse", "array"),
                ("A copy in a later leaf", "document"),
                ("A copy between two texts", "document"),
                ("A copy after an empty first paragraph", "document"),
                ("A copy after a mention", "document"),
                ("A copy inside a bare node array", "document"),
                ("The same document, well-formed", "document"),
            )
        ]
        printed = done.stdout.splitlines()
        self.assertEqual(done.returncode, 1)
        self.assertEqual(len(printed), len(expected))
        for line, prefix in zip(printed, expected):
            self.assertTrue(line.startswith(prefix), "%s does not start with %s" % (line, prefix))
            self.assertTrue(line.split("\t")[6].startswith("plain_len="))
        # no part of any carried value reaches the output
        for marker in ("the original line", "unterminated", "appended tail", "not a document", "content"):
            self.assertNotIn(marker, done.stdout)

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

    def test_a_value_at_the_failing_threshold_warns_and_does_not_fail(self):
        records = json.dumps([{"kind": "task", "name": "A boundary task", "value": "x" * 1_000_000}])
        done = self.run_command("--records", "-", stdin=records)
        self.assertEqual(done.returncode, 0)
        self.assertEqual(done.stdout, "")
        self.assertIn("oversize-warn", done.stderr)

    def test_a_value_over_the_warning_threshold_warns_without_failing(self):
        records = json.dumps([{"kind": "task", "name": "A long task", "value": "x" * 600_000}])
        done = self.run_command("--records", "-", stdin=records)
        self.assertEqual(done.returncode, 0)
        self.assertEqual(done.stdout, "")
        self.assertEqual(
            done.stderr, "oversize-warn\ttask\tA long task\tvalue_len=600000\twarn_value_chars=500000\n"
        )

    def test_a_value_the_size_of_the_healthy_population_passes_silently(self):
        """The largest value the live walk measured in a healthy record was
        284,499 characters; a value just above it must not warn."""
        records = json.dumps([{"kind": "task", "name": "A healthy task", "value": "x" * 300_000}])
        done = self.run_command("--records", "-", stdin=records)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "", ""))


class TheWalk(unittest.TestCase):
    def test_it_flags_the_nested_task_and_passes_the_plain_one(self):
        walk, failing, warnings = walk_over("interface.json")
        self.assertEqual(
            failing,
            [
                NESTED_LINE,
                "unreadable\ttask\tA task the interface will not answer\tanswer=500",
            ],
        )
        self.assertEqual(warnings, [])
        self.assertEqual(walk.counts.get("task"), 2)
        self.assertEqual(walk.counts.get("project"), 1)
        self.assertEqual(walk.findings, 2)

    def test_a_listing_that_fails_is_a_finding(self):
        walk, failing, warnings = walk_over("interface_listing_failure.json")
        self.assertEqual(failing, ["unreadable-listing\ttask-list\tFixture space\tanswer=503"])

    def test_an_outage_shape_is_reported_as_unanswered(self):
        walk, failing, warnings = walk_over("interface_unanswered_shape.json")
        self.assertEqual(
            failing,
            [
                "unanswered\ttask\tA task the interface answers Bad Gateway\tanswer=502, non-JSON body",
                "unanswered\tproject-list\tFixture space\tanswer=response terminated",
            ],
        )
        self.assertEqual(warnings, [])

    def test_a_read_that_answers_without_the_record_is_unreadable(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        for name in ("A task the read answers without", "A task answered under another key", "A task answered a bare list"):
            self.assertIn(
                "unreadable\ttask\t%s\tanswer=no task in the answer" % name, failing
            )
        # the record under another key carried a nested value, and none of it was read
        self.assertEqual([line for line in failing if line.startswith("nested\ttask\t")], [])
        self.assertEqual(walk.counts.get("task"), 1)

    def test_a_record_with_no_known_value_field_is_unreadable_and_a_null_one_is_empty(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        self.assertIn(
            "unreadable\ttask\tA task whose read carries no value field\tanswer=no value field (one of description)",
            failing,
        )
        # a description present but null is a record read and empty: inspected, flat
        self.assertEqual(walk.counts.get("task"), 1)
        self.assertIn(("get_task", {"task_id": "task-empty"}), walk.interface.calls)

    def test_a_listing_that_answers_an_unknown_shape_is_unreadable(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        self.assertIn(
            "unreadable-listing\tdiscussion-list\tFixture project\tanswer=no discussions in the answer", failing
        )
        self.assertIn(
            "unreadable-listing\tdiscussion-list\tFixture space\tanswer=no discussions or my_drafts in the answer",
            failing,
        )

    def test_check_ins_are_read_from_the_field_the_interface_uses(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        self.assertIn(("get_goal_check_in", {"check_in_id": "checkin-fixture"}), walk.interface.calls)
        self.assertEqual(walk.counts.get("check-in"), 1)
        nested = [line for line in failing if line.startswith("nested\tcheck-in\t")]
        self.assertEqual(len(nested), 1)
        self.assertIn("shape=document", nested[0])

    def test_documents_links_and_files_are_read_on_their_own(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        self.assertIn(("get_document", {"document_id": "doc-fixture"}), walk.interface.calls)
        self.assertIn(("get_link", {"link_id": "link-fixture"}), walk.interface.calls)
        self.assertIn(("get_file", {"file_id": "file-fixture"}), walk.interface.calls)
        self.assertEqual(walk.counts.get("document"), 1)
        self.assertEqual(walk.counts.get("link"), 1)
        self.assertEqual(walk.counts.get("file"), 1)
        # the listing node carried no content; the value was still read, and nested
        nested = [line for line in failing if line.startswith("nested\tdocument\t")]
        self.assertEqual(len(nested), 1)

    def test_templates_are_read_under_the_key_the_interface_answers(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        self.assertIn(
            ("get_project_template", {"template_id": "template-fixture"}), walk.interface.calls
        )
        self.assertEqual(walk.counts.get("project-template"), 1)

    def test_the_unknown_shape_walk_inspected_every_record_it_read(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        self.assertEqual(
            walk.counts,
            {
                "task": 1,
                "project": 1,
                "goal": 1,
                "check-in": 1,
                "document": 1,
                "link": 1,
                "file": 1,
                "project-template": 1,
            },
        )
        self.assertEqual(walk.inspected, sum(walk.counts.values()))
        # 3 reads without the record + 1 record with no value field + 1 nested
        # document + 1 nested check-in + 2 unknown listings
        self.assertEqual(walk.findings, 8)

    def test_the_listing_is_trusted_when_asked_and_says_what_it_did_not_read(self):
        """A listing-trusting walk still passes only records it read: an entry
        that carries no value field is an unreadable record, not a pass."""
        walk, failing, warnings = walk_over("interface.json", read="list")
        self.assertEqual(
            failing,
            [
                NESTED_LINE,
                "unreadable\ttask\tA task the interface will not answer\tanswer=no value field (one of description)",
            ],
        )
        self.assertEqual(walk.counts.get("task"), 2)

    def test_a_kind_filter_still_walks_the_containers(self):
        walk, failing, warnings = walk_over("interface.json", kinds=["task"])
        self.assertEqual(walk.counts, {"task": 2})
        self.assertIn(("list_tasks", {"project_id": "project-fixture"}), walk.interface.calls)
        self.assertNotIn(("list_project_check_ins", {"project_id": "project-fixture"}), walk.interface.calls)

    def test_an_unknown_space_is_not_a_pass(self):
        interface = check.FixtureInterface(fixture("interface.json"))
        walk = check.Walk(interface, lambda finding: None, spaces=["space-that-is-not-listed"])
        with self.assertRaises(check.WalkAborted):
            walk.run()

    def test_records_without_ids_are_not_skipped(self):
        """Two records of a kind without ids: the second is not skipped because
        the first had none either."""
        nested = fixture("records_nested.json")[0]["value"]
        flat = fixture("records_plain.json")[0]["value"]
        interface = check.FixtureInterface(
            {
                "list_spaces": {"spaces": [{"id": "space-fixture", "name": "Fixture space"}]},
                "list_projects": {"projects": []},
                "list_tasks space_id=space-fixture": {
                    "tasks": [
                        {"name": "An id-less task", "description": flat},
                        {"name": "Another id-less task", "description": nested},
                    ]
                },
                "list_goals": {"goals": []},
                "list_space_discussions": {"discussions": []},
                "list_docs_and_files": {"nodes": [], "draft_nodes": []},
                "list_project_templates": {"project_templates": []},
            }
        )
        failing, warnings = [], []

        def emit(finding):
            (failing if finding.failing else warnings).append(finding.line())

        walk = check.Walk(interface, emit)
        walk.run()
        self.assertEqual(walk.counts.get("task"), 2)
        self.assertEqual(len([line for line in failing if line.startswith("nested\t")]), 1)

    def test_no_value_reaches_the_walks_output(self):
        walk, failing, warnings = walk_over("interface_unknown_shapes.json")
        for line in failing + warnings:
            for marker in ("the original line", "unterminated", "a plain description", "content"):
                self.assertNotIn(marker, line)


class CrashingInterface(check.FixtureInterface):
    """An interface that crashes inside the walk."""

    def call(self, tool, args):
        raise RuntimeError("boom")


class StubInterface(check.McpInterface):
    """The interface answered from a fixture, or crashed, under main()."""

    stub = None

    def __init__(self, url, key, *, timeout=30.0, delay=0.0):
        super().__init__(url, key, timeout=timeout, delay=0.0)
        self.fixture = StubInterface.stub

    def call(self, tool, args):
        return self.fixture.call(tool, args)


class TheExitStatus(unittest.TestCase):
    """The gate's status in each state: found, clean, could not walk, bounded,
    listing-trusting, crashed."""

    def run_main(self, argv, fixture=None, stub=None):
        StubInterface.stub = stub if stub is not None else (check.FixtureInterface(fixture) if fixture else None)
        environment = {"OPERATELY_URL": "https://interface.invalid/mcp", "OPERATELY_API_KEY": "key"}
        stdout, stderr = io.StringIO(), io.StringIO()
        with mock.patch.object(check, "McpInterface", StubInterface):
            with mock.patch.dict(os.environ, environment):
                with mock.patch("sys.stdout", stdout), mock.patch("sys.stderr", stderr):
                    code = check.main(argv)
        return code, stdout.getvalue(), stderr.getvalue()

    def test_a_bounded_walk_that_found_nothing_is_not_a_pass(self):
        code, out, err = self.run_main(["--limit", "1"], fixture("interface.json"))
        self.assertEqual(code, 2)
        self.assertEqual(out, "")
        self.assertIn("--limit 1", err)
        self.assertIn("has not been fully walked", err)

    def test_a_bounded_walk_that_found_something_exits_1_and_says_it_was_bounded(self):
        code, out, err = self.run_main(["--limit", "2"], fixture("interface.json"))
        self.assertEqual(code, 1)
        self.assertTrue(out.startswith(NESTED_LINE))
        self.assertIn("--limit 2", err)

    def test_a_crash_inside_the_walk_exits_2(self):
        code, out, err = self.run_main([], stub=CrashingInterface({}))
        self.assertEqual(code, 2)
        self.assertEqual(out, "")
        self.assertIn("RuntimeError", err)
        self.assertIn("has not been walked", err)

    def test_a_walk_that_inspected_no_record_is_not_a_pass(self):
        code, out, err = self.run_main(["--kind", "milestone"], fixture("interface.json"))
        self.assertEqual(code, 2)
        self.assertEqual(out, "")
        self.assertIn("inspected no record", err)

    def test_a_clean_walk_exits_zero(self):
        code, out, err = self.run_main(["--kind", "project"], fixture("interface.json"))
        self.assertEqual(code, 0)
        self.assertEqual(out, "")

    def test_a_found_walk_exits_one(self):
        code, out, err = self.run_main([], fixture("interface.json"))
        self.assertEqual(code, 1)
        self.assertIn(NESTED_LINE, out)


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
MARKER = "LEAKMARKER-7f3a9c21-the-value-itself"


def bad_gateway(body, reason="Bad Gateway"):
    return urllib.error.HTTPError(ENDPOINT, 502, reason, {}, io.BytesIO(body))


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

    def test_a_bad_gateway_body_that_is_not_json_is_an_outage(self):
        error = self.call_with(bad_gateway(b"Bad Gateway"))
        self.assertTrue(error.unanswered)
        self.assertEqual(error.shape, "502, non-JSON body")

    def test_a_terminated_response_is_an_outage(self):
        error = self.call_with(http.client.IncompleteRead(b"partial", 100))
        self.assertTrue(error.unanswered)
        self.assertEqual(error.shape, "response terminated")

    def test_a_connection_reset_is_an_outage(self):
        error = self.call_with(ConnectionResetError("reset by peer"))
        self.assertTrue(error.unanswered)
        self.assertEqual(error.shape, "response terminated")

    def test_a_bad_gateway_body_at_200_is_an_outage(self):
        error = self.call_with(FakeResponse(b"Bad Gateway"))
        self.assertTrue(error.unanswered)
        self.assertEqual(error.shape, "200, non-JSON body")

    def test_a_json_error_body_is_not_an_outage(self):
        error = self.call_with(bad_gateway(b'{"error": "upstream"}'))
        self.assertFalse(error.unanswered)
        self.assertEqual(error.shape, "502")

    def test_a_timeout_is_not_an_outage(self):
        error = self.call_with(TimeoutError())
        self.assertFalse(error.unanswered)
        self.assertEqual(error.shape, "timeout")

    def test_a_jsonrpc_error_prints_its_class_and_code_and_no_words(self):
        answer = json.dumps(
            {"jsonrpc": "2.0", "id": 2, "error": {"code": -32000, "message": "invalid: " + MARKER}}
        ).encode()
        error = self.call_with(FakeResponse(answer))
        self.assertEqual(error.shape, "jsonrpc error -32000")
        self.assertNotIn(MARKER, error.shape)
        self.assertNotIn("invalid", error.shape)

    def test_a_tool_error_prints_its_class_and_no_words(self):
        result = json.dumps(
            {"jsonrpc": "2.0", "id": 2, "result": {"isError": True, "content": [{"type": "text", "text": "bad: " + MARKER}]}}
        ).encode()
        error = self.call_with(FakeResponse(result))
        self.assertEqual(error.shape, "tool error")
        self.assertNotIn(MARKER, error.shape)

    def test_an_http_reason_phrase_is_not_printed(self):
        error = self.call_with(bad_gateway(b"gateway page " + MARKER.encode(), reason=MARKER))
        self.assertEqual(error.shape, "502, non-JSON body")
        self.assertNotIn(MARKER, error.shape)

    def test_a_shape_is_bounded_whatever_the_fixture_put_in_it(self):
        error = check.AnswerError("x" * 1000)
        self.assertLessEqual(len(error.shape), check.SHAPE_LIMIT)

    def test_a_records_entry_can_carry_the_outage_shape(self):
        failure = check.AnswerError("502, non-JSON body", unanswered=True)
        failing, warnings = findings_of([("task", "A task", None, failure)])
        self.assertEqual(failing, ["unanswered\ttask\tA task\tanswer=502, non-JSON body"])


class TheThreshold(unittest.TestCase):
    def test_the_defaults_are_stated(self):
        self.assertEqual(check.DEFAULT_MAX_VALUE_CHARS, 1_000_000)
        self.assertEqual(check.DEFAULT_WARN_VALUE_CHARS, 500_000)
        self.assertEqual(check.MAX_VALUE_CHARS_ENV, "NESTED_CHECK_MAX_VALUE_CHARS")
        self.assertEqual(check.WARN_VALUE_CHARS_ENV, "NESTED_CHECK_WARN_VALUE_CHARS")

    def test_the_warning_sits_above_the_measured_healthy_population(self):
        """The live walk of 2026-12-24 measured 284,499 characters as the
        largest value in a healthy record; the warning at 250,000 sat below it
        and warned on that record. It must stay above it."""
        self.assertGreater(check.DEFAULT_WARN_VALUE_CHARS, 284_499)
        self.assertLess(check.DEFAULT_WARN_VALUE_CHARS, check.DEFAULT_MAX_VALUE_CHARS)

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


class TheWiring(unittest.TestCase):
    """The check is wired to something that runs it: a wrapper that sets the
    standing pace, and a user timer that runs it on a schedule."""

    WRAPPER = os.path.join(HERE, "run_nested_check.sh")
    TIMER = os.path.join(HERE, "nested-description-check.timer")
    SERVICE = os.path.join(HERE, "nested-description-check.service")
    DOC = os.path.join(ROOT, "docs", "OWNER-FLOORS.md")

    def test_the_wrapper_exists_and_sets_the_standing_pace(self):
        self.assertTrue(os.path.isfile(self.WRAPPER))
        self.assertTrue(os.access(self.WRAPPER, os.X_OK))
        with open(self.WRAPPER, encoding="utf-8") as handle:
            text = handle.read()
        self.assertIn("nested_description_check.py", text)
        self.assertIn("--delay-ms", text)

    def test_the_timer_runs_the_wrapper_on_a_schedule(self):
        with open(self.TIMER, encoding="utf-8") as handle:
            timer = handle.read()
        with open(self.SERVICE, encoding="utf-8") as handle:
            service = handle.read()
        self.assertIn("OnCalendar=", timer)
        self.assertIn("nested-description-check.service", timer)
        self.assertIn("run_nested_check.sh", service)
        self.assertIn("[Timer]", timer)
        self.assertIn("[Service]", service)

    def test_the_doc_names_the_check_its_schedule_and_its_cost(self):
        with open(self.DOC, encoding="utf-8") as handle:
            doc = handle.read()
        self.assertIn("nested_description_check.py", doc)
        self.assertIn("nested-description-check.timer", doc)
        self.assertIn("calls", doc)


if __name__ == "__main__":
    unittest.main()
