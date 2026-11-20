# I-W01 — Real model loop (wave brief)

Status: ready for dispatch. Parent: `docs/ROADMAP.md` W01. Normative language: RFC 2119/8174
(`docs/RFC-KEYWORDS.md`). Dispatch plan: `docs/SWARM.md` §3 (Phase 0/1).

## Goal

`intent agent -p "task"` runs a real model through the single tool pipeline — against a mock
provider first, then a real one — with the event log, approvals and exit codes frozen.

## Entry condition (MUST be committed before any T1+ work)

`I-W01-T0`: a **types-only interface snapshot** in `intent-agent`:

- `ApprovalMode = Sovereign | Guarded | Plan`
- `Event` (enum + payload structs, serde, explicit `v` field)
- `ToolSpec` (name, description, params schema, toolset)
- `TurnInput` and the host boundary trait

Changing those types after dispatch is a wave violation. T0 compiles (`cargo check`) and carries
no behavior.

**Amendment 2026-09-25 (integrator, after review).** `EventKind::Request` with optional
`ttft_ms`/`stream_ms` was added additively to the frozen event schema for the comparison bar
(`docs/study/comparison-protocol.md`); the schema version stays v0, unknown timing is omitted
from the wire (never 0), and W04's schema bump formalises it. This is the only post-T0 type
change and it was required by the TTFT item of the counted review.

## Files owned

`telos-agent/**`, `domains/tiny/**` (fixtures), `docs/waves/w01-*`. Additive only in
`crates/intent-core`; MUST NOT touch `intent-tui`, `scripts/gates.py`, or normative docs.

## Tasks

- **T1 — providers.** `deepseek`, `google` (Vertex), `xiaomi` + credential resolver (explicit
  opt-in, provenance logged) and the **single** retry classifier. Tests: model-ref parse, auth
  precedence, SSE chunk parse. Control: malformed chunk fixture must fail the parse test.
- **T2 — mock loop.** Tool-call loop against a mock provider, no provider quirks inside:
  random chunk splits of one recorded SSE stream → identical transcript; parallel tool calls in
  one response; mid-stream error/retry after a partial append; cancel mid-tool; **every
  `tool_use` gets exactly one result** (never-orphan). Control: omit `tool_use` handling → the
  golden transcript drifts.
- **T3 — approvals.** `Sovereign | Guarded | Plan` asserted at the execution boundary. Tests:
  denied path under Guarded. Control: switch the fixture to Sovereign → the denial test reddens.
- **T4 — event log v0.** Versioned JSONL; replay produces an identical transcript; torn/partial
  line handling. Control: drop an event → replay mismatch.
- **T5 — CLI.** `intent agent -p`: exit codes + stdout contract. Control: remove the tool-result
  append → the golden transcript drifts.
- **T6 — fixtures.** Author/complete the 10-task tiny suite in `domains/tiny` if absent
  (programmatic tasks + shell verifiers), the recorded SSE fixtures, and the transcript archive
  path.

## Acceptance

≥7/10 tiny-suite tasks pass in **3 of 5 runs**, each run archived as a transcript; every control
red-on-removal; `just ci` green; two adversarial reviews (different model families) recorded in
`reviews/w01-*.md`.

## Proof

None at W01. `policy::decide` and `path_jail` remain **Named trust** until the dispatch seam
actually calls them (W15/W16); their register rows already exist in `docs/PROOF.md`.

## Out of scope

Compaction/prefix work (W05), store/resume (W04), streams/subagents beyond a spawn stub (W26),
TUI (W03), Evolver (W06), any provider-specific behavior inside the loop.

## Amendments

- **Additive event `EventKind::Request` — integrator-approved.** The provider loop relays
  provider-measured request timing as `request.ttft_ms` / `request.stream_ms`
  (`docs/DIAGNOSTICS.md` §1/§2) via `RequestEvent { turn, attempt, ttft_ms, stream_ms }`;
  unmeasured timing is omitted, never zero. This is the one sanctioned addition to the T0 event
  union: event *kinds* may be added additively without a version bump; adding or changing
  payload *fields* of existing events still requires the W04 `v0 → v1` bump.

