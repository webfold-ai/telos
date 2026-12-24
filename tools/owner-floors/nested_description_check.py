#!/usr/bin/env python3
"""The standing check for nested rich-text descriptions and bodies.

A record's description - a task's, a project's, a goal's, a milestone's, a
check-in's, a template's; a discussion's message or body; a document's content;
a comment's content - is stored as a rich-text wrapper: a JSON object with a
`content` array whose first element has a `content` array whose first element
has a `text`. That is the interface's ordinary shape, so a value carrying one
such layer with plain text beneath it is FLAT. A value is NESTED when the text
beneath a layer is itself a wrapper: an agent appended by writing back the value
it had just read, so every append wrapped the one before it and the value grew
until the interface stopped answering the record.

Layers are counted by peeling one at a time. At each layer the text is the layer
below as a JSON value followed by whatever was appended at that layer, so the
text is split at the end of the JSON value and the tail is kept; the record's
plain text is the innermost text plus every tail, in the order the layers were
added. A layer carried as a JSON string rather than as a wrapper is peeled
through without counting as a layer of its own.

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
                           does not fail the gate (default 250000, or
                           NESTED_CHECK_WARN_VALUE_CHARS)
    --limit N              stop after N records (a bounded, partial walk)
    --delay-ms N           pause between interface calls (the interface answers
                           429 when it is pushed; the check backs off and stops
                           rather than call that a record's fault)
    --verbose              walk counts and per-record notes on stderr

    environment:
      OPERATELY_URL                  the interface's MCP endpoint (a live walk);
                                      without it the endpoint the harness's own
                                      MCP configuration names is used
      OPERATELY_API_KEY              the interface's own key (a live walk)
      NESTED_CHECK_MAX_VALUE_CHARS   the failing size threshold, in characters
      NESTED_CHECK_WARN_VALUE_CHARS  the warning size threshold, in characters

    exit status: 0 no failing finding (warnings may have been printed on
    stderr), 1 at least one failing finding, 2 the check could not walk (no
    interface, an unknown space, a walk that inspected nothing)

A finding is one tab-separated line: the finding, the record's kind, the
record's name, then the fields that finding carries. Lengths are stored
characters.

    nested               layers=<n> value_len=<chars> plain_len=<chars>   fails
    oversize             value_len=<chars> max_value_chars=<n>            fails
    oversize             answer=<the shape of the failing answer>         fails
    oversize-warn        value_len=<chars> warn_value_chars=<n>           warns
    unreadable           answer=<the shape of the failing answer>         fails
    unreadable-listing   answer=<the shape of the failing answer>         fails

`unreadable` is a record whose value could not be read and
`unreadable-listing` a listing that failed, which hides every record in it:
both are findings, because a record the check could not read is not a record
the check has passed.

A read that answers a plain-text Bad Gateway body, or whose response is
terminated, is reported as `oversize` and not as `unreadable`: that is the
shape the oversize fault was measured to take, and a size comparison alone
cannot see it, because the value never arrives.
"""
import argparse
import http.client
import json
import os
import sys
import time
import urllib.error
import urllib.request

# The size thresholds, in stored characters. Both are CHOSEN, not measured, and
# they rest on one measurement: the threshold lane wrote descriptions of
# increasing size and reads answered at every size up to and including
# 16,000,000 characters; at that size two reads answered a plain-text Bad
# Gateway body and a terminated response while six others answered, so the size
# at which reads always fail lies above 16,000,000 and was not measured (the
# brief forbids writing past the first failing read). The failing threshold
# sits far below that cliff and far above the healthy population the 65536-byte
# placeholder cried wolf on (twelve records, 66346 to 285643 bytes); the
# warning sits lower still.
DEFAULT_MAX_VALUE_CHARS = 1_000_000
DEFAULT_WARN_VALUE_CHARS = 250_000
MAX_VALUE_CHARS_ENV = "NESTED_CHECK_MAX_VALUE_CHARS"
WARN_VALUE_CHARS_ENV = "NESTED_CHECK_WARN_VALUE_CHARS"

# One layer is the interface's own document wrapper around the record's text;
# a value is nested when the text beneath a layer is itself a wrapper.
NESTED_LAYERS = 2

PROTOCOL = "2025-11-25"
TIMEOUT_SECONDS = 30.0
RETRIES = 5
BACKOFF_SECONDS = (2.0, 5.0, 15.0, 30.0, 60.0)
NAME_LIMIT = 200

# The field each kind's check reads, in order of preference.
VALUE_FIELDS = {
    "task": ("description",),
    "project": ("description",),
    "goal": ("description",),
    "milestone": ("description",),
    "project-template": ("description",),
    "check-in": ("description", "content"),
    "discussion": ("message", "body", "content"),
    "comment": ("content", "message", "body"),
    "document": ("content", "body"),
    "link": ("description",),
    "file": ("description",),
}
KINDS = tuple(VALUE_FIELDS)

USAGE = (
    "nested_description_check.py [--records FILE|-] [--space ID]... [--kind KIND]...\n"
    "                            [--read record|list] [--max-value-chars N] [--warn-value-chars N]\n"
    "                            [--limit N] [--delay-ms N] [--verbose]"
)


class AnswerError(Exception):
    """An interface call that did not answer with a value."""

    def __init__(self, shape, *, fatal=False, rate_limited=False, oversize=False):
        super().__init__(shape)
        self.shape = shape
        self.fatal = fatal  # the credential or the endpoint itself, not a record
        self.rate_limited = rate_limited  # the check's own pace, not a record's fault
        self.oversize = oversize  # the shape the oversize fault takes


class WalkAborted(Exception):
    """The walk could not go on; the check has not seen the organisation."""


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


def squash(text):
    return " ".join(str(text).split())


def first_text(obj):
    """The text of a wrapper: content[0].content[0].text, or None."""
    if not isinstance(obj, dict):
        return None
    content = obj.get("content")
    if not isinstance(content, list) or not content:
        return None
    first = content[0]
    if not isinstance(first, dict):
        return None
    inner = first.get("content")
    if not isinstance(inner, list) or not inner:
        return None
    leaf = inner[0]
    if not isinstance(leaf, dict):
        return None
    text = leaf.get("text")
    return text if isinstance(text, str) else None


_DECODER = json.JSONDecoder()


def peel(value):
    """Peel wrapper layers off a stored value.

    Returns (layers, tails, bottom): how many wrappers were peeled, the text
    appended at each layer (outermost first) and the text beneath the last one.
    """
    layers = 0
    tails = []
    cur = value
    while isinstance(cur, str):
        stripped = cur.lstrip()
        if not stripped or stripped[0] not in '{"':
            break
        try:
            obj, end = _DECODER.raw_decode(stripped)
        except ValueError:
            break
        lead = len(cur) - len(stripped)
        tail = cur[:lead] + stripped[end:]
        text = first_text(obj)
        if text is not None:
            layers += 1
            tails.append(tail)
            cur = text
            continue
        if isinstance(obj, str):
            # The layer below, carried as a JSON string rather than as a
            # wrapper: no layer of its own, but the value beneath it is that
            # string, so keep peeling through it.
            tails.append(tail)
            cur = obj
            continue
        break
    return layers, tails, cur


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
    layers, tails, bottom = peeled if peeled is not None else peel(value)
    if layers >= NESTED_LAYERS:
        plain = plain_text(tails, bottom)
        findings.append(
            Finding(
                "nested",
                kind,
                name,
                ["layers=%d" % layers, "value_len=%d" % size, "plain_len=%d" % char_len(plain)],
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


def gateway_shape(status, reason, body):
    """The shape of an answer that is the oversize fault rather than a record's own error, or None.

    The fault was measured to answer a plain-text Bad Gateway body; an answer
    that is JSON is the interface's own, whatever it says. Only the head of the
    body is looked at, and none of it is printed.
    """
    head = body[:BODY_HEAD]
    if head.lstrip()[:1] in ("{", "["):
        return None
    if status in GATEWAY_STATUSES or "bad gateway" in head.lower():
        return "%s %s, non-JSON body" % (status, reason) if status else "non-JSON Bad Gateway body"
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
            raise AnswerError(
                "jsonrpc %s: %s" % (error.get("code"), squash(message)[:80]),
                rate_limited="rate limit" in message.lower(),
            )
        result = answer.get("result") if isinstance(answer, dict) else None
        if not isinstance(result, dict):
            raise AnswerError("answer without a result")
        text = "\n".join(
            part.get("text", "") for part in result.get("content") or [] if isinstance(part, dict)
        )
        if result.get("isError"):
            shape = gateway_shape(None, None, text)
            if shape:
                raise AnswerError(shape, oversize=True)
            raise AnswerError("tool error: %s" % squash(text)[:80], rate_limited="rate limit" in text.lower())
        try:
            return json.loads(text)
        except ValueError:
            shape = gateway_shape(None, None, text)
            raise AnswerError(shape or "unparsed answer", oversize=bool(shape))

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
            raise AnswerError("initialize: %s" % squash(answer["error"].get("message", ""))[:80], fatal=True)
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
                shape = gateway_shape(error.code, error.reason, body)
                failure = AnswerError(
                    shape or "%s %s" % (error.code, error.reason),
                    fatal=error.code in (401, 403),
                    rate_limited=error.code == 429,
                    oversize=shape is not None,
                )
                if failure.rate_limited and attempt + 1 < RETRIES:
                    time.sleep(BACKOFF_SECONDS[attempt])
                    continue
                raise failure
            except urllib.error.URLError as error:
                raise AnswerError("unreachable: %s" % squash(error.reason)[:80], fatal=True)
            except TERMINATED:
                raise AnswerError("response terminated", oversize=True)
            except TimeoutError:
                raise AnswerError("timeout")
            except http.client.HTTPException as error:
                raise AnswerError("unreadable answer: %s" % type(error).__name__)
            except OSError as error:
                raise AnswerError("connection dropped: %s" % squash(error)[:80])
            if raw.startswith("event:") or raw.startswith("data:"):
                raw = "".join(line[5:].strip() for line in raw.splitlines() if line.startswith("data:"))
            if not raw.strip():
                return None
            try:
                return json.loads(raw)
            except ValueError:
                shape = gateway_shape(200, "OK", raw)
                raise AnswerError(shape or "unparsed answer", oversize=bool(shape))
        raise AnswerError("rate limited", rate_limited=True)


class FixtureInterface:
    """An interface answered from a fixture: `{tool [arg=value]...}` -> answer.

    An answer of `{"__error__": "502 Bad Gateway"}` fails the way the interface
    fails; `{"__error__": {"shape": "...", "oversize": true}}` fails in the
    shape the oversize fault takes.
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
                            str(failure.get("shape") or "unreadable"), oversize=bool(failure.get("oversize"))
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
        """The entries of one listing; a listing that fails is a finding.

        A container listing (the spaces' projects and goals) is always made:
        the records inside it are found through it even when the container's
        own record is not wanted.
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
                    "oversize" if error.oversize else "unreadable-listing",
                    kind + "-list",
                    scope,
                    ["answer=%s" % error.shape],
                )
            )
            return []
        if not isinstance(answer, dict):
            return []
        for key in keys:
            if isinstance(answer.get(key), list):
                return answer[key]
        return []

    def _read(self, get, rid):
        """One record on its own: (the record, None), or (None, the failure)."""
        tool, arg, key = get
        try:
            answer = self._call(tool, {arg: rid})
        except AnswerError as error:
            if self._fatal(error):
                raise WalkAborted("%s %s: %s" % (tool, rid, error.shape))
            return None, error
        if isinstance(answer, dict) and isinstance(answer.get(key), dict):
            return answer[key], None
        return (answer if isinstance(answer, dict) else None), None

    def _inspect(self, kind, entry, get=None):
        """Read one record's value and report what it carries."""
        if not isinstance(entry, dict) or not self._wanted(kind):
            return None
        rid = entry.get("id")
        if (kind, rid) in self.seen:
            return None
        self.seen.add((kind, rid))
        if self.limit is not None and self.inspected >= self.limit:
            raise StopWalk()
        name = record_name(entry)
        record = entry
        if get and self.read == "record":
            read, failure = self._read(get, rid)
            if failure is not None:
                self.inspected += 1
                self.counts[kind] = self.counts.get(kind, 0) + 1
                self.log("%s %s: unreadable (%s)" % (kind, rid, failure.shape))
                self._report(
                    Finding(
                        "oversize" if failure.oversize else "unreadable",
                        kind,
                        name,
                        ["answer=%s" % failure.shape],
                    )
                )
                return None
            record = read if isinstance(read, dict) else entry
        self.inspected += 1
        self.counts[kind] = self.counts.get(kind, 0) + 1
        value = first_present(record, VALUE_FIELDS.get(kind, ("description", "body", "content", "message")))
        if value is None:
            self.log("%s %s: no value field" % (kind, rid))
            return record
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
        for discussion in self._entries(tool, {arg: parent_id}, ("discussions",), "discussion", parent_name):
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
                    "oversize" if error.oversize else "unreadable-listing",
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
            self._inspect(kind, inner if isinstance(inner, dict) and inner.get("id") else node)

    def _templates(self, space_id, scope):
        for template in self._entries(
            "list_project_templates", {"space_id": space_id}, ("project_templates", "templates"), "project-template", scope
        ):
            self._inspect("project-template", template, get=("get_project_template", "template_id", "project_template"))

    def run(self):
        """Walk every space the interface lists. Raises WalkAborted when it cannot."""
        self.listings += 1
        try:
            answer = self._call("list_spaces", {})
        except AnswerError as error:
            raise WalkAborted("list_spaces: %s" % error.shape)
        spaces = answer.get("spaces") if isinstance(answer, dict) else None
        listed = {space.get("id") for space in spaces or [] if isinstance(space, dict)}
        missing = [sid for sid in (self.spaces or []) if sid not in listed]
        if missing:
            raise WalkAborted("no space %s in the interface's listing" % ", ".join(sorted(missing)))
        for space in spaces or []:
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
    `error` given as {"shape": ..., "oversize": true} fails in the shape the
    oversize fault takes.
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
                failure = AnswerError(str(error.get("shape") or "unreadable"), oversize=bool(error.get("oversize")))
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
                    "oversize" if failure.oversize else "unreadable",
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
    parser.add_argument("--limit", metavar="N", type=int, help="stop after N records (a bounded, partial walk)")
    parser.add_argument("--delay-ms", metavar="N", type=int, default=0, help="pause between interface calls")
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
        check_records(records, emit, thresholds=thresholds)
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
    return 1 if walk.findings else 0


if __name__ == "__main__":
    sys.exit(main())
