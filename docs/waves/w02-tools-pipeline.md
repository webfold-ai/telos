# I-W02 — Tools + pipeline (wave brief)

Status: filed, not dispatched. Parent: `docs/ROADMAP.md` W02. Normative language: RFC 2119/8174
(`docs/RFC-KEYWORDS.md`). Entry dependency: W01 (merged, `b382c90`).

## Goal

`intent agent` executes `read`/`write`/`edit`/`patch`/`glob`/`grep`/`shell`, content-hash
edits, MCP tools (namespaced `server_tool`), read-only LSP diagnostics and a subagent spawn
through the one pipeline — validate → policy → sandbox → execute → record — with output spill
and stale-anchor rejection.

## Entry condition (MUST be merged before T1)

- W01: frozen `ApprovalMode`/`Event`/`ToolSpec`/`TurnInput`, event schema v0, CLI exit codes,
  the single `run_tool_once` funnel (`telos-agent/src/host.rs`) and
  `crate::seam::dispatch` (`docs/waves/w01-real-model-loop.md`).
- The one dispatch stack of `docs/ARCHITECTURE.md` §1.3; W02 MUST widen the toolset *behind*
  the seam and MUST NOT introduce a parallel dispatch path.
- W02 MUST NOT change the W01 frozen types; event *kinds* MAY be added additively only
  (`docs/waves/w01-real-model-loop.md` amendment).

## Files owned

- `telos-agent/src/tools/**` — registry, per-tool implementations, content-hash
  anchors, spill store, MCP catalog, read-only LSP client, subagent spawn.
- `telos-agent/src/host.rs` — tool-registry wiring behind `run_tool_once`.
- `domains/tiny/**` — per-tool happy and negative fixtures.
- MUST NOT touch `intent-core`, `intent-tui`, `scripts/gates.py`, or any normative doc.

## Tasks

- **I-W02-T1 — core file tools.** `read`, `write`, `edit`, `patch`, `glob`, `grep`, `shell`
  (the W01 `bash` vocabulary kept as the shell tool) — `docs/ROADMAP.md` W02,
  `docs/ARCHITECTURE.md` §3 workspace toolset. TDD: per-tool negative fixtures (missing file,
  non-UTF-8, glob no-match, invalid pattern, non-zero shell exit, edit no-match). Control
  `ctrl-w02-tool-negative`: delete a tool's negative handler → its fixture test reddens.
- **I-W02-T2 — content-hash edit anchors.** `edit`/`patch` anchors are content hashes; a stale
  anchor MUST be rejected with a typed error, never fuzzy-applied (`docs/ROADMAP.md` W02
  "content-hash edit anchors with stale-anchor rejection"). TDD: apply-after-concurrent-write,
  anchor drift, identical-content no-op. Control `ctrl-w02-stale-anchor`: disable the anchor
  comparison → the stale-edit test reddens.
- **I-W02-T3 — output spill.** Tool output over the threshold MUST go to a spill store; the
  event carries a pointer, not the bytes (`docs/ARCHITECTURE.md` §6 "output truncation to a
  spill store"). TDD: boundary sizes, spill retrieval, truncation marker. Control
  `ctrl-w02-spill-bypass`: raise the threshold to ∞ → the spill golden reddens.
- **I-W02-T4 — MCP catalog v0.** Namespaced `server_tool` names, schema validation at
  registration, one shared registry with native tools (`docs/ROADMAP.md` W02 "MCP catalog v0
  (namespaced `server_tool`)"). TDD: name collision, malformed MCP schema, unknown server.
  Control `ctrl-w02-mcp-namespace`: drop the `server_` prefix → the collision test reddens.
- **I-W02-T5 — read-only LSP diagnostics.** Diagnostics only; code actions and writes MUST be
  refused (`docs/ROADMAP.md` W02 "read-only LSP diagnostics"). TDD: diagnostic parse,
  server-down degradation, write-request refusal. Control `ctrl-w02-lsp-write`: enable a
  code-action request → the read-only refusal test reddens.
- **I-W02-T6 — subagent spawn (stub).** Spawn a child session through the seam and return a
  receipt; non-blocking scheduling is W26 (`docs/waves/w01-real-model-loop.md` out-of-scope).
  TDD: child session created, parent continues, receipt recorded. Control `ctrl-w02-spawn-seam`:
  spawn outside `run_tool_once` → the `single_dispatch` gate reddens.
- **I-W02-T7 — one pipeline.** validate → policy → sandbox → execute → record for every tool,
  native/MCP/skill/subagent alike (`docs/ARCHITECTURE.md` §1.3). TDD: stage ordering, denial
  reason is data, sandbox transform applied before execute. Control `ctrl-w02-approval-bypass`
  (`docs/ROADMAP.md` W02): force `allow_all` at the boundary → the denied-path e2e reddens.

## Falsifiable controls (one per task)

`ctrl-w02-tool-negative`, `ctrl-w02-stale-anchor`, `ctrl-w02-spill-bypass`,
`ctrl-w02-mcp-namespace`, `ctrl-w02-lsp-write`, `ctrl-w02-spawn-seam`,
`ctrl-w02-approval-bypass`.

## Acceptance

- The M1 floor holds: ≥7/10 tiny-suite tasks pass in 3 of 5 runs (`docs/ROADMAP.md` §7).
- Every control above is red-on-removal; `just controls` runs all of them.
- `cargo fmt` + `clippy -D warnings` + tests green; `python3 scripts/gates.py` green;
  `single_dispatch` still reports exactly one `ToolRunner::` call site.

## Proof

None at W02. `path_jail` stays **Named trust** until the dispatch refinement (W15);
`approvals::decide` stays **Named trust (W01)** (`docs/PROOF.md` §2). W02 MUST NOT claim
Aeneas; escape fixtures (absolute path, symlink) are the evidence per `docs/PROOF.md` §1.

## Out of scope

Non-blocking dispatch/cancel/digests (W26); TUI (W03′); store/resume (W04); compaction/prefix
(W05); full LSP writes (YAGNI, `docs/ARCHITECTURE.md` §9); every provider quirk inside the loop.
