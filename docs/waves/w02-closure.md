# W02 closure — tools + pipeline

Status: **closed 2026-09-25** (merged as `739667f`). Seven tasks, seven controls
red-on-removal, M1 floor archived. Review exception recorded (MiMo dispatched fire-and-forget;
Gemini lane quota-dead; integrator verification stands per the no-wait policy).

## Merged commits

`b2cb5f6` core file tools behind the one funnel · `50fb105` content-hash edit anchors with
stale rejection · `f20cfc4` output spill store with pointer-only events · `1c2e7c5` MCP catalog
v0 · `c5ca43b` read-only LSP diagnostics · `b926dcc` subagent spawn stub through the seam ·
`88cbc76` explicit one-pipeline stages with the sandbox transform · `33a3e46` acceptance
archive + controls wiring · `80d26a5` content-hash anchors advertised in the wire schemas.

## Deliverables

- Registry `read/write/edit/patch/glob/grep/lsp_diagnostics/shell/think/spawn`; native `grep`
  and `patch`; byte-path jail (absolute + symlink fixtures).
- **One hash vocabulary** (`tools::hash::content_hash`, lowercase hex SHA-256) shared with the
  W31 Notes model; `read` emits the anchor; `edit`/`patch` verify it and reject drift typed.
- Spill >16 KiB to `.intent/spill/<sha256>.txt`; events carry preview + pointer, never payload.
- MCP catalog with `server_tool` namespacing, registration-time validation and fail-closed
  mutating danger (execution is a deterministic stub until W26).
- Read-only LSP allow-list; sandbox stages `validate → policy → execute{sandbox → execute} →
  record` with `Namespace` (bwrap + `INTENT_SANDBOX` marker) and fail-closed
  `Landlock`/`Seatbelt`.

## Controls and acceptance

Seven controls via `scripts/w02-controls.py` (wired into the justfile's `controls` recipe;
`gates.py` untouched): tool-negative, stale-anchor, spill-bypass, MCP-namespace, LSP-write,
spawn-seam, approval-bypass. M1 floor: five archived runs, `S = 1.0000 (10/10, 0 missing)`
each. On merged `main`: 263 tests / 0 failed; fmt, clippy, gates, gates-controls,
W02-controls, and all design controls green.

## Judgment calls accepted (recorded)

1. `shell` advertised; `bash` kept as a registry alias so W01's recorded fixtures and scripted
   suite still pass.
2. The edit resolver accepts the legacy `old`/`new` form without an anchor (scripted-suite
   compatibility); anchor enforcement is unconditional when present.
3. Spawn tool named `spawn`; `task_start`/`DispatchSpec` remain W26's.
4. Spill threshold 16 KiB replaces the ad-hoc 4000-char log cap (errors keep 2000).
5. **Residual gate limitation:** `single_dispatch` keys on `ToolRunner::` call sites. A path
   that bypasses `run_tool_once` *without naming* `ToolRunner::` (e.g. calling the vendored
   dispatcher directly) is not caught today. W26 (which extends the dispatch seam) and W19
   (control automation) MUST close this; until then the funnel invariant is gate-enforced only
   for the `ToolRunner::` shape.
6. MCP execution is an acknowledgment stub; registration/pipeline/policy are what is tested.
7. Extra files touched (`seam.rs`, `approvals.rs`, `lib.rs`, `Cargo.*`, `justfile`,
   `scripts/w02-controls.py`, `runs/w02-acceptance/**`) are reported and justified;
   `types.rs`, `intent-core`, `intent-tui`, `scripts/gates.py` and normative docs untouched.
8. Writes to `/tmp` during the wave cleaned its own artifacts only.

**Ledger addendum (2026-09-25, W26 fix pass).** The dispatch seam gains one additive extension:
`seam::settle_requested_cancelled` (cancel acceptance recorded and delegated to the single drain
site; `dispatch` itself unchanged). Recorded here per residual 5's audit requirement; the single
consumer is `orchestrate::engine::terminate`. The `single_dispatch` gate limitation stays W19's.

## Proof

None owed: tools and pipeline are not algebra; the path jail and policy remain `Named trust`
until W15/W16.

## Budget

Within the wave's ceiling; the five-run archive is the largest artifact.

## Addendum 2026-09-25 (integration)

Under concurrent wave builds the control harness can report `restored tree is not green`
spuriously (cargo contention on the shared target/lock); a serialized re-run is green.
**W19 MUST serialize (or lock) control-harness execution** so the gate is not flaky under load.

## Post-merge review disposition (MiMo, block)

Two MUST violations fixed on `w02-fix-pass2`: the edit anchor is no longer opt-in (synthesized in
the scripted path and required on the wire; the acceptance archive regenerates with real anchors),
and spill retrieval is contained through the path jail (traversal form returns the pointer, never
the payload) with `ctrl-w02-spill-escape`. Hardening: executors `pub(crate)` (the structural
`run_tool_once` funnel check stays W15's), MCP duplicate wire-name rejection with the missing
uniqueness test, and malformed LSP responses as typed errors. Review file:
`design/reviews/w02-xiaomi.md`.

### Fix-pass commits (post-merge)

`df3a37a` required anchors + scripted synthesis · `a130e91` spill containment · `ca3cbac`
executors `pub(crate)` + cleanups · `7979027` MCP native-name rejection + `specs_are_unique` ·
`7947363` malformed LSP typed error · `5cd43fd` archive regenerated with real anchors. New
controls: `ctrl-w02-edit-anchor`, `ctrl-w02-spill-escape`, `ctrl-w02-mcp-native-collision`,
`ctrl-w02-lsp-malformed` (11 total). Structural `single_dispatch` strengthening and the vendored
`Permissions::allows_path` second-containment rule are recorded for W15. Known flake:
`openai_compat::streams_over_http_with_split_tcp_segments` (TCP port race under load) — W19 to
stabilise.

## Recheck (MiMo, 2026-09-25): **unblock**

Both blocking findings verified fixed with live evidence (anchors required and synthesized, archive
carries matching `sha256:` anchors, un-anchored edit refused; spill retrieval contained, traversal
and `spill-evil` forms return the pointer, genuine retrieval works), plus the hardening
(`pub(crate)` executors, MCP native-name rejection with a working uniqueness test, LSP malformed
vs transport-down split). Residuals, all non-blocking: (R1) `new_string` is optional in parse while
the schema says required — the same drift shape one field over; (R2) the uniqueness test is blind
to one register-level duplicate shape; (R3/R4) the non-`ToolRunner` dispatch blind spot and the
vendored `allows_path` second layer remain W15's (recorded); (R5) the `spill-evil` fixture exists
at the predicate only; (R6) commit-count nit. Review: `design/reviews/w02-xiaomi-recheck.md`.
