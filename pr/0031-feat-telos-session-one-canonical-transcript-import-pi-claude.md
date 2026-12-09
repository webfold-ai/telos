# PR #31: feat(telos-session): one canonical transcript — import pi / Claude Code / opencode, export back

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-27T02:01:46Z
- Merged: 2026-11-27T02:29:14Z
- Closed: 2026-11-27T02:29:14Z
- URL: https://github.com/webfold-ai/telos/pull/31
- Head: yokoszn/telos-session @ 7064e6a2897e881e282fe0e966a91d6ef913c394
- Base: main

## Body

Three harnesses keep a session store and none can read the others. pi: JSONL tree of `{type: message|compaction|model_change}` with `id`/`parentId`. Claude Code: JSONL of `{type: user|assistant}` with `uuid`/`parentUuid`. opencode: one JSON file per message under `storage/message/<ses>/`, content in `storage/part/<msg>/`. A conversation started in one is invisible to the next — so no shared context can exist across them.

`telos-session` maps all three onto one record and back.

```
telos-session discover                                   # every session the three stores hold
telos-session import --from pi|claude-code|opencode (--file F | --dir D) [--out O]
telos-session export --to pi|claude-code --file F [--out O] [--session-id S]
telos-session find   --file F <needle>
```

Record (`telos.session.v1`): flat, with the provenance that keeps it honest — `source`, `source_path`, `session`, `id`, `parent`, `ts`, `cwd`, `model`, plus `role`/`kind` (`text`, `tool_call`, `tool_result`, `compaction`, `meta`), `tool_name`, `call_id`, `args`.

**Not the event log, deliberately.** The event log is digest-chained and typed; an imported pi turn did not happen under telos's supervision, and writing it in would claim provenance it does not have. The canonical transcript carries `source`/`source_path` per record instead.

## Measured on real sessions

| check | result |
|---|---|
| sessions discovered on this machine | **1,737** across pi / Claude Code / opencode |
| a real pi session (`01a12554`, webfold au-map) | **451 records imported** |
| pi → canonical → Claude Code shape → canonical | **449 vs 449 records, payload-identical** (meta frames deliberately not exported) |
| Claude Code → pi shape → canonical | round-trips, tool calls included |
| `find au-map` over that transcript | 226 hits |

Three defects the real data caught, each now a test:
1. an empty assistant frame is not a transcript line (pi emits them for aborted turns);
2. pi writes a tool result's payload as a `text` block — the message role must win over the block type, or a tool output re-imports as an assistant sentence;
3. a tool-role record must export as a `tool_result` block, or the role is lost on the way back (that was the one divergence in the first round trip).

Tests: **10 pass** on the box (three importers, both exporters, the round trip, ms→ISO, the opencode part reader, unknown source/target as errors).

## Why it matters

This is the wire a shared context rides on. Any harness's transcript becomes canonical here; a cross-harness relay (hcom, an MCP server, a file, a shared directory) only has to carry `telos.session.v1` records, and the receiving harness exports into its own store. No harness needs to learn another's format.

Refs: `caretaker-x-entireio-the-BhNS3POjQZeiyiXjCzTwcJ`

## Reviews (0)

## Review comments (0)

## Issue comments (0)
