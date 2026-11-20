# W01 closure — real model loop

Status: **closed 2026-09-25** (merged as `2344ed6`). The harness runs a real model through one
tool pipeline with frozen exit codes, an event log that replays exactly, and a ten-task suite
archived five times.

## Merged commits

- **T0** `43edd1b` types-only snapshot · **T1** `60fb631` providers + credential resolver + retry
  classifier · **T2** `3884ede` mock loop · **T3** `28e7c79` approvals at the boundary ·
  **T4** `90dced4`+`6ce25e6` event log v0 · **T5** `7ac4a70` CLI contract · **T6** `a3c2bce`
  tiny suite (10 tasks).
- **Fix pass 1** (DeepSeek review): `45fba39` strict flags · `09c18cc` invalid model exit 2 ·
  `5a97ada` typed malformed SSE args · `f639005` cancel settles Cancelled · `79babd9` stale doc
  ref · `581e805` crashed trial scores 0 · `b0183a0` one EventLog, archives replayable ·
  `1a1b105` five-run archive · `cfefae0` narrowed `single_dispatch` gate · `4611e8c` TTFT.
- **Fix pass 2** (MiMo review): `df51e1c` unknown flags for every subcommand · `1455d3d` second
  execution stack deleted, scripted runner goes through the seam · `0cbe677` failure-safe cwd +
  always-write `eval.json` · `86b23e9` frozen wire validated · `9d3afc4` vendored expects removed ·
  `6fc0c78` `approvals::decide` register row · `c7d0b18` review evidence + amendment record.
- Merge resolution: `events.rs` deleted in favour of the one versioned `eventlog`; main's only
  edits to the conflicted files were the mechanical fmt repair the branch already carried.

## Controls and acceptance

- C-T1–C-T5 demonstrated red-on-removal (malformed SSE, golden transcript drift, guarded
  denial, dropped-event seq gap, tool-result append); `scripts/gates.py` 8/8 green with 11
  controls all red as required; fmt/clippy clean; **156 tests** passing (2 ignored: live
  provider tests).
- Acceptance: `runs/w01-acceptance/run-{1..5}` each `S = 1.0000 (10/10, 0 missing)`; transcripts
  replay through `eventlog::replay` to the archived `transcript.json` (regenerated run-1 is
  byte-identical).
- TTFT: `request.ttft_ms` relayed verbatim from the provider (deterministic mock), unknown
  timing omitted from the wire — never 0.

## Contract amendments (integrator-approved)

- Additive `EventKind::Request { ttft_ms, stream_ms }` for the comparison protocol; schema stays
  v0, W04's bump formalises it. Recorded in the wave brief.
- `scripts/gates.py` was touched despite the brief: scoped to the `single_dispatch` narrowing the
  review required (the old whitelist let a second execution stack pass).

## Vendor provenance

Local patches to `vendor/agent_loop` are listed in its README (Send-carrying trait futures; no
panics in `run_tool_batch`) for upstreaming. Original authorship remains Clay Townsend.

## Proof

`approvals::decide` registered as **Named trust** in `docs/PROOF.md` §2 (total 3×2 matrix; proven
as part of the W16 refinement). TRUST row #3 covers the named-trust listing.

## Reviews

- **DeepSeek** — approve-with-objections; all ten objections addressed in pass 1.
- **MiMo** — block; all findings addressed across passes 1–2 except the two explicitly deferred
  below. One finding was partly stale (the `agent` unknown-flag cases were fixed in pass 1); the
  residual `run`/`status`/`tui` gap it led to is fixed and tested.
- Review-lane exception not needed: two independent reviews landed; no waiting was required.

## Deferred (owned by later waves)

- Cancel → exit-code mapping (a user cancel currently surfaces as exit 1): W04 decides
  `Cancelled` semantics with the schema bump.
- Dropped *tail* event detection needs the W04 digest/hash-chain; `verify_seq` catches gaps only.
- Approval-bypass depth remains Named trust until W15/W16 (the gate bypass is closed; the
  boundary proof is W16's job).
- Live-provider round trip stays opt-in (`--ignored`); the suite uses the scripted policy and the
  loop uses recorded SSE.

## Budget

Within the wave's declared ceiling; the acceptance archives total ~1 MB.
