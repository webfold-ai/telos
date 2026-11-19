# W25 — Model switching + role registry

Status: filed, dispatchable. Parent: `docs/ROADMAP.md` W25. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal
Models are chosen per role from config and switched through one admission path, priced through the
break classifier and refused while an evaluation job is running.

## Entry
W01 (providers), W04 (store), W30 (config `model.roles.*` registry) merged. W20 (break pricing)
runs concurrently: define a `BreakPricer` trait in your module and provide a minimal local
implementation; W20 implements the real one behind it.

## Files owned
a new `model_switch.rs` under `telos-agent/src/`, additive `telos-agent/src/types.rs`
payload fields (no renames), additive `telos-core/src/settings/**` role resolution,
tightly scoped `telos-agent/src/seam.rs` refusal, tests, a new `w25-controls.py` under `scripts/`.

## Tasks
- **T1 Role registry.** Roles (`policy`, `critic`, `analyst`, `proposer`, …) resolve to
  `provider/model` from config; an unknown role is a typed error with the known list.
- **T2 `TurnInput::ModelSwitch`.** Admitted through the one loop; the switch is an event with
  old/new model and the reason; mid-turn switches happen only at step boundaries.
- **T3 Eval freeze.** While an evaluation job is active the policy model MUST be frozen at the
  dispatch seam: a switch is refused with a typed error naming the job. Control: remove the freeze
  ⇒ the refusal test reddens.
- **T4 Priced switch.** A switch that changes the prefix is priced via `BreakPricer` and the price
  is attached to the switch event. Control: remove break pricing ⇒ the priced-break assertion red.
- **T5 Surfaces.** `intent model list|switch` CLI; no TUI edits (W30 overlays own that).

## Controls
Freeze removal red; break-pricing removal red; unknown role typed; switch event recorded with
old/new/reason; a switch mid-eval is refused with the job named.

## Acceptance
Controls red-on-removal; two models exercised in one session through the one seam; a switch during
an eval job is impossible; the switch price is recomputable from the event.

## Proof
Role resolution is a pure finite map — register as a `#[pure_core]` candidate (owed); no Aeneas
claim without extraction.
