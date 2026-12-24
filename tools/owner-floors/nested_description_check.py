#!/usr/bin/env python3
"""The standing check for nested rich-text descriptions and bodies.

A record's description - a task's, a project's, a goal's, a milestone's, a
check-in's, a template's; a discussion's message or body; a document's content;
a comment's content - is stored as a rich-text wrapper: a JSON object with a
`content` array whose first element has a `content` array whose first element
has a `text`. That is the interface's ordinary shape, so a value carrying one
such layer with plain text beneath it is FLAT. A value is NESTED when a text
leaf beneath a layer carries a copy of another value: an agent appended by
writing back the value it had just read, so every append wrapped the one before
it and the value grew until the interface stopped answering the record.

A carried copy takes one of three shapes, and the finding says which:

  document          a carried document object that parses - repaired by a
                    flatten, because the copy is a well-formed wrapper whose
                    text is the value beneath;
  document-unparsed a carried document that does not parse - a string the
                    platform's mention handling left unterminated, or a comma
                    missing where one belongs. A flatten cannot repair it: the
                    inner document has to be rebuilt first;
  array             a carried rich-text array - the carried text is a JSON
                    array of nodes (`doc>rich`) rather than a document object.
                    Also repaired by a node-tree rebuild, not a flatten.

When several copies with different shapes are carried, the finding carries all
of them, joined with `+`.

Layers are counted by peeling one layer at a time, and a carried value counts
in EVERY text leaf, not only the first leaf of the first node: the first leaf
is routinely an empty paragraph, a mention or a link, and the copy then sits in
a later leaf. At each layer the carried text is the layer below as a JSON value
followed by whatever was appended at that layer, so the text is split at the end
of the JSON value and the tail is kept; the record's plain text is the innermost
text plus every tail, in the order the layers were added. For an unparsed blob
or an array the innermost text is the blob itself, so `plain_len` is the length
of the blob plus the tails and not a plain-text length - the shape on the
finding says so. A layer carried as a JSON string rather than as a wrapper is
peeled through without counting as a layer of its own.

Not every text that opens with a brace, a quote or a bracket is a carried copy:
an empty object, a JSON object that is not a document, a bracket in prose and a
quoted string are none of them carried, and 86 records of the walk this
threshold comes from open one of those ways without being nested.

The check walks the organisation's records through the interface, reports every
record whose description or body is nested, and exits non-zero when it finds
one, so it can be used as a gate. It prints one line per failing finding and
nothing else - the values themselves never reach its output. A warning is
printed on stderr and does not change the exit status.

    usage: nested_description_check.py [--records FILE|-] [--space ID]...
                                       [--kind KIND]... [--read record|list]
                                       [--max-value-chars N] [--warn-value-chars N]
                                       [--limit N] [--delay-ms N] [--verbose]

    --records FILE|-       classify records read from a JSON file (or stdin)
                           instead of walking the interface
    --space ID             walk only this space (repeatable)
    --kind KIND            walk only this kind (repeatable): task, project,
                           goal, milestone, project-template, check-in,
                           discussion, comment, document, link, file
    --read record|list     read every record on its own (default) or trust the
                           value the listing already carried
    --max-value-chars N    a stored value longer than this fails the gate
                           (default 1000000, or NESTED_CHECK_MAX_VALUE_CHARS)
    --warn-value-chars N   a stored value longer than this is a warning, which
                           does not fail the gate (default 500000, or
                           NESTED_CHECK_WARN_VALUE_CHARS)
    --limit N              stop after N records (a bounded, partial walk: it
                           exits 2 when it found nothing, because a walk that
                           stopped early has not earned a pass)
    --delay-ms N           pause between interface calls (default 500: the
                           standing pace, which leaves the key's other users
                           room; the interface answers 429 when it is pushed,
                           and the check backs off and stops rather than call
                           that a record's fault)
    --verbose              walk counts and per-record notes on stderr

    environment:
      OPERATELY_URL                  the interface's MCP endpoint (a live walk);
                                      without it the endpoint the harness's own
                                      MCP configuration names is used
      OPERATELY_API_KEY              the interface's own key (a live walk)
      NESTED_CHECK_MAX_VALUE_CHARS   the failing size threshold, in characters
      NESTED_CHECK_WARN_VALUE_CHARS  the warning size threshold, in characters

    exit status: 0 no failing finding (warnings may have been printed on
    stderr), 1 at least one failing finding, 2 the check could not walk, or
    did not walk the whole organisation: no interface, an unknown space, a
    walk that inspected nothing, a walk stopped by --limit with no finding,
    or a crash inside the walk

A finding is one tab-separated line: the finding, the record's kind, the
record's name, then the fields that finding carries. Lengths are stored
characters. The name is the only content-bearing field, and the check prints
it by design; every other field is a count, a key name or a status code.

    nested               layers=<n> shape=<s> value_len=<chars>
                         plain_len=<chars>                             fails
    oversize             value_len=<chars> max_value_chars=<n>          fails
    oversize-warn        value_len=<chars> warn_value_chars=<n>         warns
    unanswered           answer=<the shape of the outage-shaped answer> fails
    unreadable           answer=<the shape of the failing answer>       fails
    unreadable-listing   answer=<the shape of the failing answer>       fails

`unreadable` is a record whose value could not be read and `unreadable-listing`
a listing that failed or answered a shape the walk does not recognise: both are
findings, because a record the check could not read is not a record the check
has passed, and no such record is counted among the records inspected. The
shapes a read or a listing may print are structural: a key name, a status code,
an exception class - an error answer's own text is never printed, so a value
cannot reach the output through it.

`unanswered` is an answer in the shape of an outage: a plain-text Bad Gateway
body, a terminated response, a connection reset. The oversize fault was
measured to answer exactly this shape - a value too big for the interface to
return answers with a gateway body, because the value never arrives - but so
does an interface that is merely down, and "too big" and "not answering" are
different faults. The finding says what was seen (no answer); whether the
record behind it is oversize is a property the size of its neighbours may
suggest, and the walk of the same record after the interface is back is what
settles it. A value that ARRIVES and is longer than the failing threshold is
`oversize`, measured, not inferred.

A record is counted as inspected only when a value was read from it. A read
that answers without the record (an empty object, a null record, the record
under a key the walk does not know, a bare list), and a record that carries
none of the value fields the walk knows, are unreadable findings. A known
value field present but null is a record read and empty: it is inspected and
flat. Documents, links and files are read on their own (`get_document`,
`get_link`, `get_file`), not classified from their listing node.
"""
import argparse
import http.client
import json
import os
import re
import sys
import time
import urllib.error
import urllib.request

# The size thresholds, in stored characters. Both are CHOSEN, not measured, and
# they rest on two measurements. The threshold lane wrote descriptions of
# increasing size and reads answered at every size up to and including
# 16,000,000 characters; at that size two reads answered a plain-text Bad
# Gateway body and a terminated response while six others answered, so the size
# at which reads always fail lies above 16,000,000 and was not measured (the
# brief forbids writing past the first failing read). The check's own live walk
# (2026-12-24) measured the healthy population: the largest value in a healthy
# record was 284,499 characters - the same record the pull request's evidence
# carries as 285,643 bytes; the thresholds count stored characters, which is
# Python's len of the text, and that record is the unit bridge between the two
# measurements.
#
# The failing threshold sits 16x below the 16,000,000-character first failing
# read and 3.50x above the largest healthy value. The warning sits ABOVE the
# healthy population - 1.76x above its largest value - so a warning marks a
# value larger than anything the organisation has shown to be healthy. An
# earlier warning at 250,000 sat BELOW that largest value (0.88x of it) and
# warned on a healthy record; a warning inside the healthy range teaches people
# to ignore it, which is the same fault as a gate that cries wolf.
DEFAULT_MAX_VALUE_CHARS = 1_000_000
DEFAULT_WARN_VALUE_CHARS = 500_000
MAX_VALUE_CHARS_ENV = "NESTED_CHECK_MAX_VALUE_CHARS"
WARN_VALUE_CHARS_ENV = "NESTED_CHECK_WARN_VALUE_CHARS"

# One layer is the interface's own document wrapper around the record's text;
# a value is nested when a text leaf beneath a layer carries another value.
NESTED_LAYERS = 2

# The standing pace. The live walk is about 6,000 calls; at a new connection
# per call each costs about 290 ms of the interface's own time, so at this
# pause a full walk is about 6,600 calls in roughly an hour and a half - about
# a third of the pace that refused an unrelated user of the same key while the
# review's walk ran. A schedule that runs the check says its own cost beside it.
DEFAULT_DELAY_MS = 500

PROTOCOL = "2025-11-25"
TIMEOUT_SECONDS = 30.0
RETRIES = 5
BACKOFF_SECONDS = (2.0, 5.0, 15.0, 30.0, 60.0)
NAME_LIMIT = 200
SHAPE_LIMIT = 160

# The field each kind's check reads, in order of preference. These are the
# fields the interface actually uses: a goal check-in carries its body under
# `message` (all of them, on the walk this was measured on), a document its
# body under `content`, a link or a file its description.
VALUE_FIELDS = {
    "task": ("description",),
    "project": ("description",),
    "goal": ("description",),
    "milestone": ("description",),
    "project-template": ("description",),
    "check-in": ("description", "content", "message"),
    "discussion": ("message", "body", "content"),
    "comment": ("content", "message", "body"),
    "document": ("content", "body"),
    "link": ("description",),
    "file": ("description",),
}
KINDS = tuple(VALUE_FIELDS)

# The record each kind's read answers with. A read that answers without this
# key - an empty object, a null record, the record under another key, a bare
# list - is an unreadable record, not an empty one. `get_project_template`
# answers under `template`; the walk accepts the name it was written against
# as well.
RECORD_KEYS = {
    "project-template": ("template", "project_template"),
}

USAGE = (
    "nested_description_check.py [--records FILE|-] [--space ID]... [--kind KIND]...\n"
    "                            [--read record|list] [--max-value-chars N] [--warn-value-chars N]\n"
    "                            [--limit N] [--delay-ms N] [--verbose]"
)


def squash(text):
    return " ".join(str(text).split())


class AnswerError(Exception):
    """An interface call that did not answer with a value."""

    def __init__(self, shape, *, fatal=False, rate_limited=False, unanswered=False):
        super().__init__(shape)
        # A shape is structural: a key name, a status code, an exception class.
        # No answer's own text reaches it, and the bound below is a second lid
        # on anything a fixture or an interface puts in one.
        self.shape = squash(shape)[:SHAPE_LIMIT]
        self.fatal = fatal  # the credential or the endpoint itself, not a record
        self.rate_limited = rate_limited  # the check's own pace, not a record's fault
        self.unanswered = unanswered  # the shape of an outage, not of an error


class WalkAborted(Exception):
    """The walk could not go on; the check has not seen the organisation."""

    def __init__(self, message):
        super().__init__(message)
        self.message = squash(message)[:240]

    def __str__(self):
        return self.message


class StopWalk(Exception):
    """--limit reached."""


class Finding:
    __slots__ = ("cls", "kind", "name", "fields", "failing")

    def __init__(self, cls, kind, name, fields, failing=True):
        self.cls = cls
        self.kind = kind
        self.name = name
        self.fields = fields
        self.failing = failing  # a warning is printed on stderr and does not fail the gate

    def line(self):
        name = " ".join(str(self.name).split())
        if len(name) > NAME_LIMIT:
            name = name[: NAME_LIMIT - 1] + "\u2026"
        return "\t".join([self.cls, self.kind, name] + list(self.fields))


def text_leaves(obj):
    """Every text leaf of a decoded document, in document order.

    A text leaf is any dict's `text` string, wherever the document carries it:
    the first paragraph, a later paragraph, a node inside a list, a leaf after
    a mention or a link. A copy can sit in any of them.
    """
    out = []
    stack = [obj]
    while stack:
        node = stack.pop()
        if isinstance(node, dict):
            text = node.get("text")
            if isinstance(text, str):
                out.append(text)
            for key, value in reversed(list(node.items())):
                if key != "text" and isinstance(value, (dict, list)):
                    stack.append(value)
        elif isinstance(node, list):
            stack.extend(reversed(node))
    return out


def _wrapper(obj):
    """A document wrapper: a dict whose `content` is a list."""
    return isinstance(obj, dict) and isinstance(obj.get("content"), list)


def _node_array(obj):
    """A rich-text body carried as an array of nodes: a list of dicts, every
    one carrying a `type`."""
    return (
        isinstance(obj, list)
        and bool(obj)
        and all(isinstance(node, dict) and isinstance(node.get("type"), str) for node in obj)
    )


_CARRIED_DOCUMENT_HEAD = re.compile(r'\{\s*"content"')
_CARRIED_ARRAY_HEAD = re.compile(r'\[\s*\{\s*"type"')
_DECODER = json.JSONDecoder()


def carried(text):
    """What a carried leaf text is: (shape, decoded), or (None, None).

    Shapes: "document" - a document object that parses and carries a text
    leaf; "document-unparsed" - text that opens like a document object and
    does not parse; "array" - a rich-text array of nodes, parseable or not.
    Anything else - an empty object, a JSON object that is not a document, a
    bracket in prose, a quoted string, prose that only mentions the shape - is
    not a carried value.
    """
    stripped = text.lstrip()
    if not stripped:
        return None, None
    first = stripped[0]
    if first == "{":
        try:
            obj, _end = _DECODER.raw_decode(stripped)
        except ValueError:
            if _CARRIED_DOCUMENT_HEAD.match(stripped):
                return "document-unparsed", None
            return None, None
        if _wrapper(obj) and text_leaves(obj):
            return "document", obj
        return None, None
    if first == "[":
        try:
            obj, _end = _DECODER.raw_decode(stripped)
        except ValueError:
            if _CARRIED_ARRAY_HEAD.match(stripped):
                return "array", None
            return None, None
        if _node_array(obj):
            return "array", obj
        return None, None
    return None, None


def peel(value):
    """Peel wrapper layers off a stored value.

    Returns (layers, tails, bottom, shapes): how many wrappers were peeled and
    carried copies counted, the text appended at each layer (outermost first),
    the text at the bottom of the layers, and the shape of every carried copy
    found, in the order found. A copy counts in every text leaf, not only the
    first leaf of the first node; the first copy found is followed deeper, a
    further copy in another leaf counts one layer of its own.
    """
    layers = 0
    tails = []
    shapes = []
    bottom = value
    cur = value
    while isinstance(cur, str):
        stripped = cur.lstrip()
        if not stripped:
            break
        first = stripped[0]
        lead = len(cur) - len(stripped)
        if first == '"':
            # A layer carried as a JSON string rather than as a wrapper: no
            # layer of its own, but the value beneath it is that string.
            try:
                obj, end = _DECODER.raw_decode(stripped)
            except ValueError:
                break
            if not isinstance(obj, str):
                break
            tails.append(cur[:lead] + stripped[end:])
            cur = obj
            continue
        if first not in "{[":
            break
        try:
            obj, end = _DECODER.raw_decode(stripped)
        except ValueError:
            if first == "{" and _CARRIED_DOCUMENT_HEAD.match(stripped):
                # The stored text itself opens like a document and does not
                # parse: one layer, and nothing beneath it to peel.
                layers += 1
                shapes.append("document-unparsed")
                bottom = cur
            break
        tail = cur[:lead] + stripped[end:]
        if isinstance(obj, str):
            tails.append(tail)
            cur = obj
            continue
        if _wrapper(obj):
            container = obj
        elif first == "[" and _node_array(obj):
            # The record's value stored as a node array instead of a wrapper:
            # it takes the wrapper's place as one layer, and its leaves are
            # scanned the same way.
            container = obj
        else:
            break
        layers += 1
        tails.append(tail)
        leaves = text_leaves(container)
        found = []
        for leaf in leaves:
            shape, _decoded = carried(leaf)
            if shape is not None:
                found.append((shape, leaf))
        if not found:
            # Plain text beneath: the interface's ordinary shape.
            bottom = leaves[0] if leaves else ""
            break
        for shape, _leaf in found[1:]:
            # A further carried copy in another leaf: one layer each.
            layers += 1
            shapes.append(shape)
        shape, leaf = found[0]
        shapes.append(shape)
        if shape == "document":
            cur = leaf
            continue
        # An unparseable document or a node array: it counts the layer it was
        # carried at, and there is nothing beneath it to peel.
        layers += 1
        bottom = leaf
        break
    return layers, tails, bottom, shapes


def plain_text(tails, bottom):
    """The record's plain text: the innermost text plus every tail, oldest first."""
    return bottom + "".join(reversed(tails))


def char_len(text):
    """Stored characters: the unit the threshold lane measured in."""
    return len(text)


def classify(kind, name, value, thresholds=(DEFAULT_MAX_VALUE_CHARS, DEFAULT_WARN_VALUE_CHARS), peeled=None):
    """Every finding one stored value carries. `peeled` is peel(value), when the caller has it."""
    failing_at, warning_at = thresholds
    findings = []
    size = char_len(value)
    layers, tails, bottom, shapes = peeled if peeled is not None else peel(value)
    if layers >= NESTED_LAYERS:
        plain = plain_text(tails, bottom)
        findings.append(
            Finding(
                "nested",
                kind,
                name,
                [
                    "layers=%d" % layers,
                    "shape=%s" % "+".join(sorted(set(shapes))),
                    "value_len=%d" % size,
                    "plain_len=%d" % char_len(plain),
                ],
            )
        )
    if size > failing_at:
        findings.append(
            Finding("oversize", kind, name, ["value_len=%d" % size, "max_value_chars=%d" % failing_at])
        )
    elif size > warning_at:
        findings.append(
            Finding(
                "oversize-warn",
                kind,
                name,
                ["value_len=%d" % size, "warn_value_chars=%d" % warning_at],
                failing=False,
            )
        )
    return findings


def first_present(record, fields):
    if not isinstance(record, dict):
        return None
    for field in fields:
        if record.get(field) is not None:
            return record[field]
    return None


def record_name(entry):
    if not isinstance(entry, dict):
        return "?"
    return entry.get("name") or entry.get("title") or entry.get("id") or "?"


BODY_HEAD = 512
GATEWAY_STATUSES = (502, 504)
TERMINATED = (
    http.client.IncompleteRead,
    http.client.RemoteDisconnected,
    http.client.BadStatusLine,
    ConnectionResetError,
    ConnectionAbortedError,
    BrokenPipeError,
)


def gateway_shape(status, body):
    """The shape of an answer that is an outage rather than the interface's own error, or None.

    The oversize fault was measured to answer a plain-text Bad Gateway body,
    and an ordinary outage answers the same shape, so the finding is
    `unanswered` - what was seen is that no answer came. An answer that is JSON
    is the interface's own, whatever it says. Only the head of the body is
    looked at, and none of it is printed: the shape carries the status code
    and no words of the answer's own.
    """
    head = body[:BODY_HEAD]
    if head.lstrip()[:1] in ("{", "["):
        return None
    if status in GATEWAY_STATUSES or "bad gateway" in head.lower():
        return "%s, non-JSON body" % status if status else "non-JSON Bad Gateway body"
    return None


class McpInterface:
    """The interface: MCP over streamable HTTP, with the key it already has."""

    def __init__(self, url, key, *, timeout=TIMEOUT_SECONDS, delay=0.0):
        self.url = url
        self.key = key
        self.timeout = timeout
        self.delay = delay
        self.session = None
        self.ready = False
        self.next_id = 0

    def call(self, tool, args):
        self._open()
        if self.delay:
            time.sleep(self.delay)
        answer = self._post(
            {"jsonrpc": "2.0", "id": self._id(), "method": "tools/call", "params": {"name": tool, "arguments": args}}
        )
        if isinstance(answer, dict) and answer.get("error"):
            error = answer["error"]
            message = str(error.get("message", ""))
            # The error's own text is never printed: the shape carries the
            # error's class and code, and nothing of what it says.
            raise AnswerError("jsonrpc error %s" % error.get("code"), rate_limited="rate limit" in message.lower())
        result = answer.get("result") if isinstance(answer, dict) else None
        if not isinstance(result, dict):
            raise AnswerError("answer without a result")
        text = "\n".join(
            part.get("text", "") for part in result.get("content") or [] if isinstance(part, dict)
        )
        if result.get("isError"):
            shape = gateway_shape(None, text)
            if shape:
                raise AnswerError(shape, unanswered=True)
            # A tool error's own text is never printed either, for the same
            # reason; the rate limit is read from it but not shown.
            raise AnswerError("tool error", rate_limited="rate limit" in text.lower())
        try:
            return json.loads(text)
        except ValueError:
            shape = gateway_shape(None, text)
            raise AnswerError(shape or "unparsed answer", unanswered=bool(shape))

    def _open(self):
        if self.ready:
            return
        try:
            answer = self._post(
                {
                    "jsonrpc": "2.0",
                    "id": self._id(),
                    "method": "initialize",
                    "params": {
                        "protocolVersion": PROTOCOL,
                        "capabilities": {},
                        "clientInfo": {"name": "nested-description-check", "version": "1"},
                    },
                }
            )
        except AnswerError as error:
            raise AnswerError("initialize: %s" % error.shape, fatal=True)
        if isinstance(answer, dict) and answer.get("error"):
            raise AnswerError("initialize: jsonrpc error %s" % answer["error"].get("code"), fatal=True)
        self.ready = True

    def _id(self):
        self.next_id += 1
        return self.next_id

    def _post(self, body):
        data = json.dumps(body).encode("utf-8")
        for attempt in range(RETRIES):
            request = urllib.request.Request(self.url, data=data, method="POST")
            request.add_header("Authorization", "Bearer " + self.key)
            request.add_header("Content-Type", "application/json")
            request.add_header("Accept", "application/json, text/event-stream")
            request.add_header("MCP-Protocol-Version", PROTOCOL)
            if self.session:
                request.add_header("Mcp-Session-Id", self.session)
            try:
                with urllib.request.urlopen(request, timeout=self.timeout) as response:
                    session = response.headers.get("Mcp-Session-Id")
                    if session and not self.session:
                        self.session = session
                    raw = response.read().decode("utf-8", "replace")
            except urllib.error.HTTPError as error:
                body = ""
                try:
                    body = error.read(BODY_HEAD).decode("utf-8", "replace")
                except (OSError, ValueError, AttributeError, http.client.HTTPException):
                    body = ""
                shape = gateway_shape(error.code, body)
                failure = AnswerError(
                    shape or "%s" % error.code,
                    fatal=error.code in (401, 403),
                    rate_limited=error.code == 429,
                    unanswered=shape is not None,
                )
                if failure.rate_limited and attempt + 1 < RETRIES:
                    time.sleep(BACKOFF_SECONDS[attempt])
                    continue
                raise failure
            except urllib.error.URLError as error:
                raise AnswerError("unreachable: %s" % type(error.reason).__name__, fatal=True)
            except TERMINATED:
                raise AnswerError("response terminated", unanswered=True)
            except TimeoutError:
                raise AnswerError("timeout")
            except http.client.HTTPException as error:
                raise AnswerError("unreadable answer: %s" % type(error).__name__)
            except OSError as error:
                raise AnswerError("connection dropped: %s" % type(error).__name__)
            if raw.startswith("event:") or raw.startswith("data:"):
                raw = "".join(line[5:].strip() for line in raw.splitlines() if line.startswith("data:"))
            if not raw.strip():
                return None
            try:
                return json.loads(raw)
            except ValueError:
                shape = gateway_shape(200, raw)
                raise AnswerError(shape or "unparsed answer", unanswered=bool(shape))
        raise AnswerError("rate limited", rate_limited=True)


class FixtureInterface:
    """An interface answered from a fixture: `{tool [arg=value]...}` -> answer.

    An answer of `{"__error__": "503"}` fails the way the interface fails;
    `{"__error__": {"shape": "...", "unanswered": true}}` fails in the shape an
    outage answers - which is also the shape the oversize fault takes.
    """

    def __init__(self, answers):
        self.answers = answers
        self.calls = []

    def call(self, tool, args):
        self.calls.append((tool, dict(args)))
        keys = [tool + " " + " ".join("%s=%s" % (k, v) for k, v in sorted(args.items()))]
        keys += ["%s %s=%s" % (tool, k, v) for k, v in sorted(args.items())]
        keys.append(tool)
        for key in keys:
            if key in self.answers:
                answer = self.answers[key]
                if isinstance(answer, dict) and "__error__" in answer:
                    failure = answer["__error__"]
                    if isinstance(failure, dict):
                        raise AnswerError(
                            str(failure.get("shape") or "unreadable"), unanswered=bool(failure.get("unanswered"))
                        )
                    raise AnswerError(str(failure))
                return answer
        raise AnswerError("no fixture answer for %s" % keys[0])


class Walk:
    """Every record the interface will give, read and classified."""

    def __init__(
        self,
        interface,
        emit,
        *,
        read="record",
        kinds=None,
        spaces=None,
        limit=None,
        thresholds=(DEFAULT_MAX_VALUE_CHARS, DEFAULT_WARN_VALUE_CHARS),
        log=None,
    ):
        self.interface = interface
        self.emit = emit
        self.read = read
        self.kinds = set(kinds) if kinds else None
        self.spaces = set(spaces) if spaces else None
        self.limit = limit
        self.thresholds = thresholds
        self.log = log or (lambda message: None)
        self.seen = set()
        self.inspected = 0
        self.listings = 0
        self.calls = 0
        self.counts = {}
        self.findings = 0
        self.warnings = 0

    # -- plumbing ---------------------------------------------------------
    def _report(self, finding):
        if finding.failing:
            self.findings += 1
        else:
            self.warnings += 1
        self.emit(finding)

    def _wanted(self, kind):
        return self.kinds is None or kind in self.kinds

    def _call(self, tool, args):
        self.calls += 1
        return self.interface.call(tool, args)

    def _fatal(self, error):
        return error.fatal or error.rate_limited

    def _entries(self, tool, args, keys, kind, scope, *, container=False):
        """The entries of one listing; a listing that fails, or that answers a
        shape the walk does not recognise, is a finding.

        A container listing (the spaces' projects and goals) is always made:
        the records inside it are found through it even when the container's
        own record is not wanted. Every recognised list key is walked - a space
        discussion listing also carries the space's drafts - and at least one
        recognised key must hold a list, empty or not: an answer without one is
        an unreadable listing, not an empty one.
        """
        if not container and not self._wanted(kind):
            return []
        self.listings += 1
        try:
            answer = self._call(tool, args)
        except AnswerError as error:
            if self._fatal(error):
                raise WalkAborted("%s %s: %s" % (tool, args, error.shape))
            self._report(
                Finding(
                    "unanswered" if error.unanswered else "unreadable-listing",
                    kind + "-list",
                    scope,
                    ["answer=%s" % error.shape],
                )
            )
            return []
        lists = [answer[key] for key in keys if isinstance(answer, dict) and isinstance(answer.get(key), list)]
        if not lists:
            self._report(
                Finding(
                    "unreadable-listing",
                    kind + "-list",
                    scope,
                    ["answer=no %s in the answer" % " or ".join(keys)],
                )
            )
            return []
        return [entry for listing in lists for entry in listing]

    def _read(self, get, rid):
        """One record on its own: (the record, None), or (None, the failure).

        The record must sit under the key the interface answers it with. An
        answer that carries no record - an empty object, a null record, the
        record under a key the walk does not know, a bare list - is an
        unreadable record, not an empty one, and never a record passed.
        """
        tool, arg, keys = get
        keyset = keys if isinstance(keys, tuple) else (keys,)
        try:
            answer = self._call(tool, {arg: rid})
        except AnswerError as error:
            if self._fatal(error):
                raise WalkAborted("%s %s: %s" % (tool, rid, error.shape))
            return None, error
        if isinstance(answer, dict):
            for key in keyset:
                record = answer.get(key)
                if isinstance(record, dict):
                    return record, None
        return None, AnswerError("no %s in the answer" % " or ".join(keyset))

    def _inspect(self, kind, entry, get=None):
        """Read one record's value and report what it carries.

        A record counts as inspected only when a value was read from it. A
        read that answers without the record, and a record that carries none of
        the value fields the walk knows, are unreadable findings - not records
        passed, and not counted. A known value field present but null is a
        record read and empty: inspected, and flat.
        """
        if not isinstance(entry, dict) or not self._wanted(kind):
            return None
        rid = entry.get("id")
        # A record without an id cannot be told apart from another record of
        # its kind without one, so none of them is skipped: each entry is
        # inspected on its own, from the entry the interface gave - there is
        # no id to read it with.
        if rid is not None:
            if (kind, rid) in self.seen:
                return None
            self.seen.add((kind, rid))
        if self.limit is not None and self.inspected >= self.limit:
            raise StopWalk()
        name = record_name(entry)
        fields = VALUE_FIELDS.get(kind, ("description", "body", "content", "message"))
        record = entry
        if get and self.read == "record" and rid is not None:
            read, failure = self._read(get, rid)
            if failure is not None:
                self.log("%s %s: unreadable (%s)" % (kind, rid, failure.shape))
                self._report(
                    Finding(
                        "unanswered" if failure.unanswered else "unreadable",
                        kind,
                        name,
                        ["answer=%s" % failure.shape],
                    )
                )
                return None
            record = read if isinstance(read, dict) else entry
        value = first_present(record, fields)
        if value is None:
            if not any(field in record for field in fields):
                self.log("%s %s: no value field (one of %s)" % (kind, rid, ", ".join(fields)))
                self._report(
                    Finding(
                        "unreadable",
                        kind,
                        name,
                        ["answer=no value field (one of %s)" % ", ".join(fields)],
                    )
                )
                return None
            value = ""
        self.inspected += 1
        self.counts[kind] = self.counts.get(kind, 0) + 1
        if not isinstance(value, str):
            value = json.dumps(value, separators=(",", ":"))
        peeled = peel(value)
        self.log("%s %s: %d characters, %d layers" % (kind, rid, char_len(value), peeled[0]))
        for finding in classify(kind, name, value, self.thresholds, peeled=peeled):
            self._report(finding)
        return record

    def _comments(self, record):
        if not isinstance(record, dict) or not self._wanted("comment"):
            return
        for comment in record.get("comments") or []:
            if isinstance(comment, dict):
                self._inspect("comment", comment)

    # -- the walk ---------------------------------------------------------
    def _tasks(self, args, scope):
        for task in self._entries("list_tasks", args, ("tasks",), "task", scope):
            self._inspect("task", task, get=("get_task", "task_id", "task"))

    def _discussions(self, scope, parent_id, parent_name):
        tool, arg, get = {
            "project": (
                "list_project_discussions",
                "project_id",
                ("get_project_discussion", "discussion_id", "discussion"),
            ),
            "goal": ("list_goal_discussions", "goal_id", None),
            "space": (
                "list_space_discussions",
                "space_id",
                ("get_space_discussion", "discussion_id", "discussion"),
            ),
        }[scope]
        keys = ("discussions", "my_drafts") if scope == "space" else ("discussions",)
        for discussion in self._entries(tool, {arg: parent_id}, keys, "discussion", parent_name):
            self._comments(self._inspect("discussion", discussion, get=get))

    def _check_ins(self, scope, parent_id, parent_name):
        tool, arg, get = {
            "project": (
                "list_project_check_ins",
                "project_id",
                ("get_project_check_in", "check_in_id", "check_in"),
            ),
            "goal": ("list_goal_check_ins", "goal_id", ("get_goal_check_in", "check_in_id", "check_in")),
        }[scope]
        for check_in in self._entries(tool, {arg: parent_id}, ("check_ins", "checkins"), "check-in", parent_name):
            self._comments(self._inspect("check-in", check_in, get=get))

    def _milestones(self, project, scope):
        if not isinstance(project, dict) or not self._wanted("milestone"):
            return
        milestones = project.get("milestones")
        if not isinstance(milestones, list):
            return
        for milestone in milestones:
            if isinstance(milestone, dict):
                self._inspect("milestone", milestone, get=("get_milestone", "milestone_id", "milestone"))

    def _documents(self, args, scope, depth=0):
        if depth > 20 or not any(self._wanted(kind) for kind in ("document", "link", "file")):
            return
        self.listings += 1
        try:
            answer = self._call("list_docs_and_files", args)
        except AnswerError as error:
            if self._fatal(error):
                raise WalkAborted("list_docs_and_files %s: %s" % (args, error.shape))
            self._report(
                Finding(
                    "unanswered" if error.unanswered else "unreadable-listing",
                    "document-list",
                    scope,
                    ["answer=%s" % error.shape],
                )
            )
            return
        nodes = []
        if isinstance(answer, dict):
            for key in ("nodes", "draft_nodes"):
                if isinstance(answer.get(key), list):
                    nodes.extend(answer[key])
        # Documents, links and files are read on their own, not classified from
        # the listing's node: a node that carries no content is a record the
        # walk has not read, not a record it has passed.
        get_by_kind = {
            "document": ("get_document", "document_id", "document"),
            "link": ("get_link", "link_id", "link"),
            "file": ("get_file", "file_id", "file"),
        }
        for node in nodes:
            if not isinstance(node, dict):
                continue
            kind = node.get("type")
            if kind == "folder":
                self._documents({"folder_id": node.get("id")}, scope, depth + 1)
                continue
            if kind not in ("document", "link", "file") or not self._wanted(kind):
                continue
            inner = node.get(kind)
            entry = inner if isinstance(inner, dict) and inner.get("id") else node
            self._inspect(kind, entry, get=get_by_kind[kind])

    def _templates(self, space_id, scope):
        for template in self._entries(
            "list_project_templates", {"space_id": space_id}, ("project_templates", "templates"), "project-template", scope
        ):
            self._inspect(
                "project-template",
                template,
                get=("get_project_template", "template_id", RECORD_KEYS["project-template"]),
            )

    def run(self):
        """Walk every space the interface lists. Raises WalkAborted when it cannot."""
        self.listings += 1
        try:
            answer = self._call("list_spaces", {})
        except AnswerError as error:
            raise WalkAborted("list_spaces: %s" % error.shape)
        spaces = answer.get("spaces") if isinstance(answer, dict) else None
        if not isinstance(spaces, list):
            raise WalkAborted("list_spaces: no spaces in the answer")
        listed = {space.get("id") for space in spaces if isinstance(space, dict)}
        missing = [sid for sid in (self.spaces or []) if sid not in listed]
        if missing:
            raise WalkAborted("no space %s in the interface's listing" % ", ".join(sorted(missing)))
        for space in spaces:
            if not isinstance(space, dict):
                continue
            sid = space.get("id")
            sname = record_name(space)
            if self.spaces is not None and sid not in self.spaces:
                continue
            self._tasks({"space_id": sid}, sname)
            for project in self._entries("list_projects", {"space_id": sid}, ("projects",), "project", sname, container=True):
                pid = project.get("id")
                pname = record_name(project)
                record = self._inspect("project", project, get=("get_project", "project_id", "project"))
                if record is None and self._wanted("milestone") and self.read == "record":
                    record = self._read(("get_project", "project_id", "project"), pid)[0]
                self._milestones(record if isinstance(record, dict) else project, pname)
                self._tasks({"project_id": pid}, pname)
                self._discussions("project", pid, pname)
                self._check_ins("project", pid, pname)
                self._documents({"project_id": pid}, pname)
            for goal in self._entries("list_goals", {"space_id": sid}, ("goals",), "goal", sname, container=True):
                gid = goal.get("id")
                gname = record_name(goal)
                self._inspect("goal", goal, get=("get_goal", "goal_id", "goal"))
                self._discussions("goal", gid, gname)
                self._check_ins("goal", gid, gname)
                self._documents({"goal_id": gid}, gname)
            self._discussions("space", sid, sname)
            self._documents({"space_id": sid}, sname)
            self._templates(sid, sname)


def load_records(source):
    """Records from a JSON file or stdin: a list, or {"records": [...]}.

    Each record is {"kind", "name", "value"} or {"kind", "name", "error"}; a
    `value` given as an object is taken as its compact JSON text, and an
    `error` given as {"shape": ..., "unanswered": true} fails in the shape an
    outage answers.
    """
    if source == "-":
        text = sys.stdin.read()
    else:
        with open(source, encoding="utf-8") as handle:
            text = handle.read()
    try:
        data = json.loads(text)
    except ValueError:
        data = [json.loads(line) for line in text.splitlines() if line.strip()]
    if isinstance(data, dict):
        data = data.get("records", [])
    if not isinstance(data, list):
        raise ValueError("records must be a list or an object with a records list")
    records = []
    for entry in data:
        if not isinstance(entry, dict):
            raise ValueError("a record must be an object")
        kind = str(entry.get("kind") or "record")
        name = entry.get("name") or entry.get("id") or "?"
        if entry.get("error"):
            error = entry["error"]
            if isinstance(error, dict):
                failure = AnswerError(str(error.get("shape") or "unreadable"), unanswered=bool(error.get("unanswered")))
            else:
                failure = AnswerError(str(error))
            records.append((kind, name, None, failure))
            continue
        value = entry.get("value")
        if isinstance(value, (dict, list)):
            value = json.dumps(value, separators=(",", ":"))
        if not isinstance(value, str):
            raise ValueError("record %r has no value and no error" % name)
        records.append((kind, name, value, None))
    return records


def check_records(records, emit, *, thresholds=(DEFAULT_MAX_VALUE_CHARS, DEFAULT_WARN_VALUE_CHARS)):
    """Classify records that were read elsewhere; returns how many findings it emitted."""
    findings = 0
    for kind, name, value, failure in records:
        if failure is not None:
            findings += 1
            emit(
                Finding(
                    "unanswered" if failure.unanswered else "unreadable",
                    kind,
                    name,
                    ["answer=%s" % failure.shape],
                )
            )
            continue
        for finding in classify(kind, name, value, thresholds):
            findings += 1
            emit(finding)
    return findings


def resolve_thresholds(max_flag, warn_flag):
    """The failing and the warning threshold, in stored characters."""

    def one(flag, env, default):
        raw = flag if flag is not None else os.environ.get(env, default)
        try:
            value = int(raw)
        except (TypeError, ValueError):
            raise ValueError("a size threshold must be a whole number of characters, not %r" % (raw,))
        if value < 0:
            raise ValueError("a size threshold cannot be negative")
        return value

    failing = one(max_flag, MAX_VALUE_CHARS_ENV, DEFAULT_MAX_VALUE_CHARS)
    warning = one(warn_flag, WARN_VALUE_CHARS_ENV, DEFAULT_WARN_VALUE_CHARS)
    if warning > failing:
        raise ValueError("the warning threshold (%d) is above the failing threshold (%d)" % (warning, failing))
    return failing, warning


def interface_url():
    """The interface's endpoint: OPERATELY_URL, else the endpoint the harness's
    own MCP configuration already names. No endpoint is compiled in here."""
    url = os.environ.get("OPERATELY_URL")
    if url:
        return url
    try:
        with open(os.path.expanduser("~/.pi/agent/mcp.json"), encoding="utf-8") as handle:
            config = json.load(handle)
    except (OSError, ValueError):
        return None
    servers = config.get("mcpServers") if isinstance(config, dict) else None
    server = servers.get("operately") if isinstance(servers, dict) else None
    if isinstance(server, dict) and isinstance(server.get("url"), str):
        return server["url"]
    return None


def main(argv=None):
    parser = argparse.ArgumentParser(prog="nested_description_check.py", usage=USAGE, add_help=True)
    parser.add_argument("--records", metavar="FILE", help="classify records from a JSON file (or - for stdin) instead of walking")
    parser.add_argument("--space", metavar="ID", action="append", default=[], help="walk only this space (repeatable)")
    parser.add_argument("--kind", metavar="KIND", action="append", default=[], help="walk only this kind (repeatable): " + ", ".join(KINDS))
    parser.add_argument("--read", choices=("record", "list"), default="record", help="read every record on its own (default) or trust the listing's value")
    parser.add_argument("--max-value-chars", metavar="N", help="a stored value longer than this fails the gate (default %d, or %s)" % (DEFAULT_MAX_VALUE_CHARS, MAX_VALUE_CHARS_ENV))
    parser.add_argument("--warn-value-chars", metavar="N", help="a stored value longer than this is a warning (default %d, or %s)" % (DEFAULT_WARN_VALUE_CHARS, WARN_VALUE_CHARS_ENV))
    parser.add_argument("--limit", metavar="N", type=int, help="stop after N records (a bounded, partial walk: it exits 2 when it found nothing)")
    parser.add_argument("--delay-ms", metavar="N", type=int, default=DEFAULT_DELAY_MS, help="pause between interface calls (default %d, the standing pace)" % DEFAULT_DELAY_MS)
    parser.add_argument("--verbose", action="store_true", help="walk counts and per-record notes on stderr")
    args = parser.parse_args(argv)

    def note(message):
        if args.verbose:
            print(message, file=sys.stderr)

    tally = {"failing": 0, "warnings": 0}

    def emit(finding):
        if finding.failing:
            tally["failing"] += 1
            sys.stdout.write(finding.line() + "\n")
        else:
            tally["warnings"] += 1
            sys.stderr.write(finding.line() + "\n")

    try:
        thresholds = resolve_thresholds(args.max_value_chars, args.warn_value_chars)
    except ValueError as error:
        print("nested_description_check: %s" % error, file=sys.stderr)
        return 2
    for kind in args.kind:
        if kind not in KINDS:
            print("nested_description_check: unknown kind %r (one of %s)" % (kind, ", ".join(KINDS)), file=sys.stderr)
            return 2

    if args.records is not None:
        try:
            records = load_records(args.records)
        except (OSError, ValueError) as error:
            print("nested_description_check: %s" % error, file=sys.stderr)
            return 2
        except Exception as error:
            print(
                "nested_description_check: the check failed reading the records (%s)" % type(error).__name__,
                file=sys.stderr,
            )
            return 2
        try:
            check_records(records, emit, thresholds=thresholds)
        except Exception as error:
            print(
                "nested_description_check: the check failed classifying the records (%s)" % type(error).__name__,
                file=sys.stderr,
            )
            return 2
        note(
            "records=%d failing=%d warnings=%d max_value_chars=%d warn_value_chars=%d"
            % ((len(records), tally["failing"], tally["warnings"]) + thresholds)
        )
        if not records:
            print("nested_description_check: no record was read; that is not a pass", file=sys.stderr)
            return 2
        return 1 if tally["failing"] else 0

    url = interface_url()
    key = os.environ.get("OPERATELY_API_KEY")
    if not url or not key:
        print(
            "nested_description_check: a live walk needs the interface's endpoint (OPERATELY_URL, or the "
            "operately server in the harness's MCP configuration) and its own key (OPERATELY_API_KEY); "
            "nothing was walked",
            file=sys.stderr,
        )
        return 2
    interface = McpInterface(url, key, delay=max(0, args.delay_ms) / 1000.0)
    walk = Walk(
        interface,
        emit,
        read=args.read,
        kinds=args.kind or None,
        spaces=args.space or None,
        limit=args.limit,
        thresholds=thresholds,
        log=note,
    )
    partial = False
    try:
        walk.run()
    except StopWalk:
        partial = True
    except WalkAborted as error:
        print(
            "nested_description_check: the walk stopped at %s, after %d records and %d calls; "
            "the organisation has not been walked" % (error, walk.inspected, walk.calls),
            file=sys.stderr,
        )
        return 2
    except AnswerError as error:
        print("nested_description_check: the interface failed: %s" % error.shape, file=sys.stderr)
        return 2
    except Exception as error:
        # A crash inside the walk is not a finding: the fail-closed status is
        # the walk's own, and only the exception's class is named, because an
        # exception's message can quote the value that broke it.
        print(
            "nested_description_check: the check failed inside the walk (%s), after %d records and %d calls; "
            "the organisation has not been walked" % (type(error).__name__, walk.inspected, walk.calls),
            file=sys.stderr,
        )
        return 2
    if partial:
        print(
            "nested_description_check: the walk stopped at --limit %d after %d records; "
            "the organisation has not been fully walked" % (args.limit, walk.inspected),
            file=sys.stderr,
        )
    note(
        "records=%d listings=%d calls=%d failing=%d warnings=%d max_value_chars=%d warn_value_chars=%d%s"
        % (
            walk.inspected,
            walk.listings,
            walk.calls,
            walk.findings,
            walk.warnings,
            thresholds[0],
            thresholds[1],
            " (partial: --limit reached)" if partial else "",
        )
    )
    note("per kind: " + ", ".join("%s=%d" % (kind, walk.counts[kind]) for kind in sorted(walk.counts)))
    if walk.inspected == 0 and walk.findings == 0:
        print("nested_description_check: the walk inspected no record; that is not a pass", file=sys.stderr)
        return 2
    if partial and walk.findings == 0:
        return 2
    return 1 if walk.findings else 0


if __name__ == "__main__":
    sys.exit(main())
