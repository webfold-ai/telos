# W32 — Knowledge

Status: filed, **blocked on W09/W10** (the memory store, provenance model and policy gate it
audits). Design: `design/knowledge-design.md` is the authoritative spec; this brief is the
contract. Parent: `docs/ROADMAP.md` W32. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

The operator's audit and override console over the W10 memory store — the agent stays the primary
writer — that answers "why does the agent know this?" from provenance and lets the operator curate
safely: supersede and tombstone with receipts, never hard deletes, plus the companion recall
surface.

## Entry

W09 (companion daemon) and W10 (memory store, provenance, policy gate) merged; W20 for priced
recall; W26 for the companion recall surface; W03′ shell for the plate. Do not start before W10's
record model and store API are frozen.

## Files owned

A new `knowledge/**` module under `crates/intent-tui/src/`, the additive `memory` tool surface and
`memory_use` event in `telos-agent/**` (coordinate: W10 owns the store), tests, a new
`w32-controls.py` under `scripts/`, `design/keymap.md` + pins if any key is added.

## Tasks

- **T1 Record rendering.** One searchable list over the W10 store: `class chip · body excerpt ·
  scope · age · status`, expand-in-place, no tables; `class`/`origin` derived from the write path,
  never writer-supplied; live updates from the event log (new memory appends, supersession
  re-renders the chain, retraction dims the row).
- **T2 Search matches provenance.** Filtering by body, tags, source session, author, class, scope
  and time returns exactly the indexed set (K8).
- **T3 Provenance detail ("why does the agent know this?").** Source-session join from the event
  log; imported memories show their import receipt (path + content hash + tool version); a missing
  session renders `source unavailable`, a broken evidence reference `evidence unavailable`, a
  missing chain link as a gap — never hidden, bridged or fabricated (K1/K5/K9).
- **T4 Curation flows, each receipted.** Edit → a new record with `supersedes` and a changed
  `body_hash`; retract → a tombstone naming target and reason (agent MAY retract its own
  `agent-authored` records; operator-only for `human`); promote to human → operator-only with
  `promoted_by` + receipt (K2); scope widen → operator-only (K6); purge → operator-only, explicit
  confirmation, receipt names the count; import → dry-run diff then copy (no in-place incumbent
  edit).
- **T5 Chain and class integrity.** The supersedes chain renders oldest → newest with exactly one
  active head; `class` and `origin` are immutable in place (K3/K4).
- **T6 Recall surface.** Companion recall names the memories used with a `memory_use` event; a
  memory write that changes the prefix is priced through the existing `prompt_block`/cache-break
  path (K7), one pricing path only.
- **T7 Calm integration.** `:knowledge` is a summoned plate; expand-in-place; no tables, rails or
  panels; any added key amends `design/keymap.md` and its pins.

## Controls (K1–K9, seeded)

Implemented as seeded red-on-removal fixtures in a new `w32-controls.py` under `scripts/`:
provenance required (K1), no silent promotion (K2), class immutability (K3), supersedes integrity
(K4), evidence honesty (K5), scope gate (K6), recall is priced (K7), search matches provenance
(K8), import provenance (K9). Every control restores the tree in `finally`.

## Acceptance

No memory renders without class + author + session + time; no hard delete exists; every curation
appears in the Log with a receipt; search is index-exact; recall is priced; `cargo
fmt/clippy/test --workspace`, `python3 scripts/gates.py`, the W32 control script and the design
controls are green.

## Proof

None claimed: this is a store/UI wave. If a pure decision function emerges (supersedes-chain
validity as a finite predicate), register it as a `#[pure_core]` candidate; no Aeneas claim
without extraction.

## Out of scope

Vector databases or embeddings before a measured recall gap; auto-promotion; cloud memory; a
memory marketplace; editing incumbent stores in place; a second permissions model.

## Closure notes (2026-10-04)

Closure record: `docs/waves/w32-closure.md`. All seven tasks are merged (`53f08fc`, `bb8bd94`,
`a5e2d01`, `e71811b`, `5ed6dab`, `7f90252`, `250aa6d`, `390dca8`, `32d63dc`, `8ad92aa`, `d7892b3`,
`245f7b0`), the 51 acceptance legs are green and the 28 seeded defects red their named leg
(`controls: all W32 controls green`, exit 0), and the static checks are green.

The wave is **not** closed. Three obligations in the record are open: no W32 review exists on either
family (an explicit exception under the no-wait rule), `chain_view`/`chain_views` owe a
`docs/PROOF.md` §2 row, and K7 (recall is priced) has no red-on-removal leg in `w32-controls.py`.
Proof: none claimed, as this brief states.
