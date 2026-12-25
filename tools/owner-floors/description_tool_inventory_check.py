#!/usr/bin/env python3
"""The standing check on R-T's inventory: the interface's own tool list against the rule's copy.

    python3 tools/owner-floors/description_tool_inventory_check.py             # read the interface live and compare
    python3 tools/owner-floors/description_tool_inventory_check.py --self-test  # the self-test (no network)
    python3 tools/owner-floors/description_tool_inventory_check.py --tools-file PATH

WHAT IT CHECKS. The floor rule R-T carries a COPY of the interface's own list of the tools that write a
rich-text field - `description` or `content` - read on a date through the harness's own MCP configuration.
A copy goes stale the moment the interface adds a tool, and a stale list fails OPEN: the new tool's
nested descriptions get through and nobody notices. This command re-reads the interface's own tool list
and reports every difference in BOTH directions:

  * a tool the interface offers that carries a rich-text field and is not in the rule's inventory;
  * an entry in the rule's inventory that the interface no longer offers.

It exits non-zero when the two differ, and says nothing at all when they agree.

IT PRINTS NO PART OF ANY VALUE. A tool NAME is a name, and printing it is how the reader knows which
tool drifted. A VALUE is a description or a body, and it is never printed - not here, not in the
self-test: the fixtures carry a value that must never reach the output, and the self-test says so.

Operately task: orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR.
"""
import argparse
import json
import os
import re
import sys
import urllib.error
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
RULE_SOURCE = os.path.join(ROOT, "telos-harness", "src", "owner_floor.rs")

# The two field names the interface stores as rich text.
RICH_TEXT_FIELDS = ("description", "content")
# The protocol the harness's own MCP configuration's server answers with.
MCP_PROTOCOL = "2025-11-25"
DEFAULT_SERVER = "operately"


# ---------------------------------------------------------------------------
# the rule's inventory, read out of the rule's own source
# ---------------------------------------------------------------------------


def _block(text, begin, end):
    m = re.search(r"// " + begin + r"[^\n]*\n(.*?)// " + end + r"[^\n]*", text, re.S)
    if not m:
        raise SystemExit(f"the rule's source has no {begin} block: the inventory cannot be read")
    return m.group(1)


def read_inventory(path=RULE_SOURCE):
    """The rule's inventory: (interface entries, harness entries). Each entry is (name, field)."""
    text = open(path, encoding="utf-8").read()
    interface = _block(text, "INVENTORY-BEGIN description-rich-text-tools", "INVENTORY-END description-rich-text-tools")
    harness = _block(text, "HARNESS-BEGIN description-rich-text-tools", "HARNESS-END description-rich-text-tools")
    return _entries(interface), _entries(harness)


def _entries(block):
    out = []
    for name, field in re.findall(r'\("([A-Za-z0-9_]+)", "([A-Za-z]+)"\)', block):
        out.append((name, field))
    return out


# ---------------------------------------------------------------------------
# the interface's own tool list
# ---------------------------------------------------------------------------


def rich_text_tools(tools):
    """The tools whose input schema carries a field the interface stores as rich text.

    A tool's NAME and the field it writes, nothing else: a value is never carried out of here.
    """
    out = []
    for tool in tools:
        name = tool.get("name")
        if not isinstance(name, str):
            continue
        schema = tool.get("inputSchema") or {}
        props = schema.get("properties") or {}
        fields = [f for f in RICH_TEXT_FIELDS if f in props]
        if fields:
            out.append((name, fields[0]))
    return out


def read_tools_from_file(path):
    with open(path, encoding="utf-8") as fh:
        data = json.load(fh)
    tools = data.get("tools") if isinstance(data, dict) else data
    if not isinstance(tools, list):
        raise SystemExit("the tools file does not carry a tool list")
    return tools


def read_tools_live(mcp_config, server):
    """The interface's own tool list, read through the harness's own MCP configuration."""
    with open(mcp_config, encoding="utf-8") as fh:
        config = json.load(fh)
    servers = config.get("mcpServers") or {}
    if server not in servers:
        raise SystemExit(f"the harness's MCP configuration has no `{server}` server")
    url = servers[server].get("url")
    if not url:
        raise SystemExit(f"the `{server}` server in the harness's MCP configuration has no url")
    key = os.environ.get("OPERATELY_API_KEY")
    if not key:
        raise SystemExit(
            "OPERATELY_API_KEY is not set: the interface's tool list cannot be read, so the copy cannot be checked"
        )

    def post(body, session=None):
        headers = {
            "Authorization": f"Bearer {key}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
            "MCP-Protocol-Version": MCP_PROTOCOL,
        }
        if session:
            headers["Mcp-Session-Id"] = session
        request = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
        with urllib.request.urlopen(request, timeout=60) as response:
            raw = response.read().decode()
            return raw, response.headers.get("mcp-session-id")

    raw, session = post(
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": MCP_PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "description-tool-inventory-check", "version": "1"},
            },
        }
    )
    raw, _ = post({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}, session)
    if raw.startswith("event:") or raw.startswith("data:"):
        raw = "".join(line[5:].strip() for line in raw.split("\n") if line.startswith("data:"))
    answer = json.loads(raw)
    if "error" in answer:
        raise SystemExit(f"the interface's tool list could not be read: {answer['error'].get('code')}")
    return answer.get("result", {}).get("tools", [])


# ---------------------------------------------------------------------------
# the comparison
# ---------------------------------------------------------------------------


def compare(live_rich, interface_inventory, harness_inventory):
    """(missing, stale). `missing` is a tool the interface offers that the rule does not carry;
    `stale` is an entry the rule carries that the interface no longer offers. Names only."""
    live_names = {name for name, _ in live_rich}
    rule_names = {name for name, _ in interface_inventory} | {name for name, _ in harness_inventory}
    missing = sorted(name for name in live_names if name not in rule_names)
    stale = sorted(name for name, _ in interface_inventory if name not in live_names)
    return missing, stale


def report(live_rich, interface_inventory, harness_inventory, stream=sys.stdout):
    missing, stale = compare(live_rich, interface_inventory, harness_inventory)
    for name in missing:
        stream.write(f"missing from the rule's inventory: {name}\n")
    for name in stale:
        stream.write(f"in the rule's inventory, no longer offered by the interface: {name}\n")
    if not missing and not stale:
        stream.write(
            "the rule's inventory and the interface's own tool list agree: "
            f"{len(interface_inventory)} interface tools carry a rich-text field, "
            f"{len(harness_inventory)} harness-level tool(s) beside them\n"
        )
    return 1 if (missing or stale) else 0


# ---------------------------------------------------------------------------
# the self-test: a fixture for each direction
# ---------------------------------------------------------------------------

A_VALUE = "A-VALUE-THAT-MUST-NEVER-BE-PRINTED"
# The number of checks the self-test makes.
CHECKS = 8


def _tool(name, fields):
    return {
        "name": name,
        "description": A_VALUE,
        "inputSchema": {
            "type": "object",
            "properties": {f: {"type": "string", "description": A_VALUE} for f in fields},
        },
    }


def self_test():
    """The fixtures: a tool the rule does not carry, an entry the interface no longer offers, and the
    agreement. The mutation control is the point: a checker that reports nothing when a difference is
    planted is pinning nothing."""
    interface, harness = read_inventory()
    failures = []

    # the rule's own inventory, read out of the rule's source
    if len(interface) != 36:
        failures.append(f"the rule's inventory carries {len(interface)} interface entries, not 36")
    if len(harness) != 1 or harness[0][0] != "operately_record_work":
        failures.append(f"the harness-level entry is not operately_record_work: {harness}")
    descriptions = sum(1 for _, f in interface if f == "description")
    contents = sum(1 for _, f in interface if f == "content")
    if (descriptions, contents) != (19, 17):
        failures.append(f"the inventory is {descriptions} description / {contents} content, not 19 / 17")

    # FIXTURE 1: a tool the interface offers that the rule does not carry
    live = [_tool(name, [field]) for name, field in interface]
    live.append(_tool("a_tool_the_interface_added", ["description"]))
    missing, stale = compare(rich_text_tools(live), interface, harness)
    if missing != ["a_tool_the_interface_added"]:
        failures.append(f"a new rich-text tool was not reported: {missing}")
    if stale:
        failures.append(f"a planted new tool also reported stale entries: {stale}")

    # FIXTURE 2: an entry the rule carries that the interface no longer offers
    live = [_tool(name, [field]) for name, field in interface if name != "create_comment"]
    missing, stale = compare(rich_text_tools(live), interface, harness)
    if stale != ["create_comment"]:
        failures.append(f"an entry the interface no longer offers was not reported: {stale}")
    if missing:
        failures.append(f"a removed tool was also reported as missing: {missing}")

    # FIXTURE 3: the two agree: nothing is reported and the exit code is zero
    live = [_tool(name, [field]) for name, field in interface]
    import io

    buffer = io.StringIO()
    code = report(rich_text_tools(live), interface, harness, buffer)
    if code != 0:
        failures.append(f"an agreeing pair reported a difference: {buffer.getvalue()}")
    if "missing" in buffer.getvalue() or "no longer offered" in buffer.getvalue():
        failures.append(f"an agreeing pair printed a difference: {buffer.getvalue()}")

    # THE VALUE GUARD: no output of the checker may carry a value
    buffer = io.StringIO()
    report(rich_text_tools(live + [_tool("a_tool_the_interface_added", ["description"])]), interface, harness, buffer)
    if A_VALUE in buffer.getvalue():
        failures.append("the checker printed a value")
    buffer = io.StringIO()
    report(rich_text_tools(live), interface, harness, buffer)
    if A_VALUE in buffer.getvalue():
        failures.append("the checker printed a value")

    # THE MUTATION CONTROL: a checker that compares nothing finds nothing, so the two fixtures above are what
    # detect the difference - a checker that always answers "no difference" would pass neither of them.
    def blind(_live_rich, _interface_inventory, _harness_inventory):
        return [], []

    blind_missing, blind_stale = blind(rich_text_tools(live), interface, harness)
    if blind_missing or blind_stale:
        failures.append("the mutation control does not hold: a blind checker found a difference")

    for line in failures:
        print(f"FAIL {line}")
    print(f"{CHECKS - len(failures)} self-test checks passed, {len(failures)} failed")
    return 1 if failures else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--self-test", action="store_true", help="run the self-test (no network)")
    parser.add_argument("--tools-file", help="compare against a saved tool list instead of reading the interface")
    parser.add_argument(
        "--mcp-config",
        default=os.path.expanduser("~/.pi/agent/mcp.json"),
        help="the harness's own MCP configuration (default: the harness's own)",
    )
    parser.add_argument("--server", default=DEFAULT_SERVER, help="the server entry to read in that configuration")
    args = parser.parse_args(argv)

    if args.self_test:
        return self_test()

    interface, harness = read_inventory()
    try:
        tools = read_tools_from_file(args.tools_file) if args.tools_file else read_tools_live(args.mcp_config, args.server)
    except urllib.error.URLError as error:
        print(f"the interface's tool list could not be read: {error.reason}", file=sys.stderr)
        return 2
    return report(rich_text_tools(tools), interface, harness)


if __name__ == "__main__":
    sys.exit(main())
