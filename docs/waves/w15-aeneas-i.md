# W15 — Aeneas I: the first refined cores

Status: filed, dispatchable (toolchain installed and verified, `docs/PROOF.md` §2). Parent:
`docs/ROADMAP.md` W15. Normative language: RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).
Authority: `docs/PROOF.md` §1–§2 (fragment/encoding law, register rule, proof–control pairing),
`docs/TRUST.md` (named-trust rows), `docs/ARCHITECTURE.md` §4.

## 1. Goal

Refine the first four pure cores — `edit_budget`, `novelty`, `path_jail`, `prune_set`/stall —
through Charon/Aeneas into Lean, prove their stated properties on the frozen proof artifact, and
land the machine-readable register plus its gate.

## 2. Entry condition

- Toolchain installed and verified (`docs/PROOF.md` §2: opam 2.6.0, OCaml 5.3.0, Charon at
  `62585970`, Aeneas `557f7a15`, Lean `v4.31.0` + mathlib, `lake build Aeneas` 1 704 jobs).
- W01/W02 merged: the Rust functions exist (`telos-core/src/{schedule,components,history}.rs`,
  `telos-agent/src/tools/path_jail.rs`), and the dispatch seam calls `path_jail`.
- Env: `~/.local/share/intent-toolchain/env.sh`.

## 3. Files owned

- **The proof project, in-repo**: `proof/` in this repository — a Lean project depending on the
  local Aeneas library (`~/Workspace/aeneas/backends/lean`), with the refined artifact frozen by
  content hash in `proof/register.toml` per `docs/PROOF.md` §1. **No satellite repositories: the
  single `intent` repo is the workspace** (owner decision 2026-09-25).
- In this repo: `proof/register.toml`, a minimal `#[pure_core]` marker (a no-op attribute via a
  small macro crate, or the least-surface alternative that keeps the register rule), the
  `proof_register` gate (a new `proof-register.py` script under `scripts/`, plus a **scoped, integrator-authorized**
  `scripts/gates.py` addition calling it), `docs/TRUST.md` rows for the refined items, and W15
  brief/closure files under `docs/waves/`.
- MUST NOT touch other crates' behaviour beyond adding the marker and any integer-encoding
  adjustments needed to bring the functions into the fragment (each adjustment is behaviour-
  preserving and test-pinned).

## 4. Tasks

- **T1 — Pipeline smoke.** One first-party function end-to-end: Charon → Aeneas → generated Lean
  → `lake build`, with the commands recorded in the proof repo's README. Control: break the
  extraction (e.g. feed a float field) → the pipeline refuses typed.
- **T2 — `edit_budget`.** Integer table lookup with `b_min ≤ b_t ≤ b_max` and monotonicity where
  the schedule specifies it; encode the cosine generator at the boundary if it is float-based
  (encoding boundary + property tests). Proof: endpoints, monotonicity.
- **T3 — `novelty`.** Count of structural components not yet in a winning edit over an integer
  set; prove `0 ≤ ν ≤ |components|` and dedup soundness.
- **T4 — `path_jail`.** Byte-slice containment predicate: prove that an admitted path is inside
  the root for the encoded fragment (no `..` traversal, no absolute escape, symlink handling is
  at the encoding boundary and property-tested). Differentially test against the escape fixtures.
- **T5 — `prune_set`/stall.** Windowed integer set ops: prove the window inclusion property and
  that a stalled flag is stable under the window it consumes.
- **T6 — Register and gate.** `proof/register.toml` rows (function, module, algebra, encoding,
  status, proof-repo hash, controls); `#[pure_core]` markers on exactly the registered functions;
  `proof_register` gate reddens on a `#[pure_core]` function without a row and on a row without
  a proof artifact hash. Demonstrate red-on-removal.
- **T7 — Mutation controls.** For every proved property, a mutation that weakens the refinement
  or its differential fixture reddens a named control (proof–control pairing is mandatory).
- **T8 — W02 handoffs.** (a) Make the single-dispatch funnel structurally checkable beyond the
  `ToolRunner::` count (or record it as Named trust with the reason); (b) reconcile the vendored
  `Permissions::allows_path` second containment rule with `path_jail` (single owner or documented
  order).

## 5. Acceptance

- `lake build` green on the pinned toolchain for `proof/`; the refined artifact hash is
  recorded in `proof/register.toml` and in the closure.
- Every proved property has a red mutation control; the `proof_register` gate is green with the
  markers and red without a row.
- `docs/TRUST.md` rows updated: `path_jail` moves to proved-in-fragment (encoding boundary noted);
  the other three move from candidate to `Aeneas (W15)` with hashes.
- Differential fixtures against `~/Workspace/rrsi` for any numeric core (model-free guarantee).
- `cargo fmt/clippy/test`, `scripts/gates.py` and its controls stay green.

## 6. Out of scope

`cost_rule`/`judge`/`select_round`/`relative_cost_change` (W16); `aggregate` (W06/W15 split — the
estimator proof lands with W06); `classify_gap` (W24, now toolchain-enabled); floats anywhere in
the fragment.

## 7. Done

The `proof/` tree is committed, the register gate is wired, W15 closure records
the hashes, and `docs/PROOF.md` rows are updated from owed to their new status with controls.
