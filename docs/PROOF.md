# Intent — proof obligations (the algebra register)

Status: normative. Normative language: RFC 2119/8174 keywords (`docs/RFC-KEYWORDS.md`).

**The rule: every pure decision function in the algebra register MUST have exactly one of three
statuses — `Aeneas` (refined within Aeneas's fragment), `Named trust` (tested, reason stated,
listed in `docs/TRUST.md`), or `Encoding boundary` (converts floats/OS representations,
property-tested). No other status is permissible.** A function added to the algebra without a
register row MUST NOT merge.

Why this is not optional: Intent evolves its own harness. The acceptance predicate is therefore
the product's integrity boundary — an unproved selection core plus an evolvable harness is
Goodhart with a receipt. `docs/ARCHITECTURE.md` §4 (Evolver) and `docs/TRUST.md` #12 (self-
modification acceptance) are the normative consumers of this register.

## 1. Fragment and encoding law

- **In-fragment**: integers (`i64`/`i128`), named fixed-point scales, `bool`, enums, `Option`,
  fixed-size slices, bounded loops, pure arithmetic and comparisons.
- **Out-of-fragment**: `f64`/`f32`, regex, free strings, OS paths, clocks, I/O, allocations
  beyond the supported subset.
- Floats MUST exist only at the edges. Every float→fixed conversion MUST ship property tests
  (round-trip within scale, monotonicity, saturation) and MUST be registered as an encoding
  boundary; Aeneas MUST NOT see the float type.
- **Unknown is symbolic.** `Option<T>` in the spec is an explicit unknown constructor; rules
  MUST be total over unknowns. Acceptance MUST require the obligation to be *true*, never "not
  false": an unknown cost/estimate MUST NOT pass a branch that claims measured evidence. The one
  permitted exception — the within-band novelty branch of `cost_rule` — MUST itself be proved,
  including its boundedness condition (see W16).
- The refined artifact MUST be frozen under `proof/` **in this repository** and referenced by
  content hash in `proof/register.toml`; receipts/constitution records store that hash.
  "Frozen" means: once a hash is registered, the artifact it names MUST NOT be edited in
  place — a change is a new artifact with a new hash, and git history is the audit trail. A
  refinement that changes silently invalidates comparability. (Owner decision 2026-09-25: one
  workspace, one repository — no `intent-*` satellite repos.)
- **Proof–control pairing**: every `Aeneas` item MUST ship a mutation control that reddens the
  refinement or its differential fixture. A proof without a red control is a note.

## 2. The register

Columns: function · module · algebra · encoding · status (wave) · controls.

| Function | Module | Algebra | Encoding | Status | Controls |
|---|---|---|---|---|---|
| `relative_cost_change` | `selection` | `(C'−C)/C`; unknown distinct from zero | µ-USD `i128`; `Option` | **Aeneas (W16) — owed** | unknown fixture; zero-cost semantics fixture (F3) |
| `cost_rule` | `selection` | budget branch `ΔC ≤ β0+β1ΔS`; band branch `w_sΔS − w_cΔC + w_nν > 0`; unknown ⇒ budget false | basis points; scaled integer constants | **Aeneas (W16) — owed** | remove unknown-refusal → red; seam `δ±ε` fixture pinned; band boundedness fixture |
| `judge` | `selection` | floor ∧ cost ∧ guards ⇒ verdict enum | fixed-point; guard list symbolic | **Aeneas (W16) — owed** | floor mutation; guard mutation |
| `select_round` | `selection` | argmax `S` over admissible, deterministic tie rule | fixed-point compare | **Aeneas (W16) — owed** | argmax fixture; tie fixture |
| `novelty` | `components` | count of structural components not yet in a winning edit | integer set | **Aeneas (W15b)** — proved: exact first-occurrence count, `0 ≤ ν ≤ n`, `ν ≤ distinct ids` | dedup fixture (`ctrl-w15-novelty-dedup`); overcounting mutant reddens the proof (`ctrl-w15-novelty-core`) |
| `edit_budget` (anneal) | `schedule` | `b_t` from integer table; monotone; `b_min ≤ b_t ≤ b_max` | integer lookup (cosine generator tested) | **Aeneas (W15)** — clamp proved (band, endpoints, monotone) | endpoints; monotonicity (`ctrl-w15-clamp-band`, `ctrl-w15-clamp-mono`) |
| `family_factor_table` | `eval` | `a(m) = clamp(table[m], 1000, max_bound); m ≤ 1 ⇒ 1000; monotone` | u32 permille | **Aeneas (W06)** — proved (band, unit, monotone) | delta fixture (`ctrl-w06-c-g1-family-delta`); out-of-band mutant reddens the proof (`ctrl-w15-family-factor-core`) |
| `percentile` | `eval` | nearest-rank `ceil(q·n)`, 1-based, clamped `[1,n]`; the answer is always an observed sample; empty / `den=0` / `num=0` / `num>den` ⇒ `None` | `&[u64]` in, `Option<u64>` out; `div_ceil` not floor; allocates and sorts, so owed | **assessed-owed (W47)** — not extracted: the body allocates and sorts before reading the order statistic | mean-for-every-quantile mutant reddens `a_tail_sample_separates_mean_from_p50_and_p99`; floor instead of `div_ceil` reddens the same fixture |
| `median` | `eval` | lower middle `sorted[n/2−1]` even, `sorted[n/2]` odd; **provably identical to `percentile(x,50,100)`** | `&[u64]` in, `Option<u64>` out; integer only | **assessed-owed (W47)** — not extracted: same allocation-and-sort obstacle | the same fixture; the pre-existing `nearest_rank_percentile_and_lower_median` is MEAN-BLIND on both its median assertions and cannot catch the mean mutant |
| `stale_ratio_permille` | `memory::hygiene` | `ratio = stale * 1000 / live (live = 0 ⇒ 0); stale ≤ live ⇒ ratio ≤ 1000` | u64 counts, u32 permille | **Aeneas (W10)** — proved (zero on live=0, bound on stale≤live) | curation step (`ctrl-w10-curation-step`); nonzero mutant reddens the proof (`ctrl-w15-stale-ratio-core`) |
| `aggregate` (estimator) | `evaluate` | weighted `S`; missing trial = 0 with full denominator; `C` mean over measured only | integer weights/moments; rewards in bp | **Aeneas (W06) — owed; Trial contains f64, BTreeMap, String, Option outside Aeneas fragment** | destroying hard trials cannot raise `S`; weight fixture |
| `schedule_ready`, `admit_dispatch` | `orchestrate` | priority + caps ⇒ admitted set / typed error | integer priority; deque caps | **Aeneas (W26)** | ordering fixture; cap/`QueueFull` fixture |
| `classify_notification` | `orchestrate` | total map child-event × ctx → `{Silent,Digest,Steer,Interrupt}` | enums | **Aeneas (W26)** | table fixture; unknown event MUST be `Silent`/typed error, never panic |
| `classify_gap` | `time` | clock triad + steps → `{Active,Idle,Suspended,NotRunning,Unknown}` | integers | **Aeneas (W24) — owed** | wall-step fixture; suspend fixture |
| calibration counting + unknown rule | `calibration` | `n`, errors, unknown exclusion | integer counts | **Aeneas (W24) — owed** | unknown ≠ zero fixture |
| calibration scoring (`ln`/`exp`) | `calibration` | log-ratio, `typical_factor`, coverage | floats | **Named trust** | property tests only |
| retention / soft ratchet (if adopted, open decision 7) | `selection` | `M' = max(S, (1−α)M)`, α=0 ⇒ hard max | fixed-point | **Aeneas (W16)** | decay fixture; α=0 equivalence |
| `approvals::decide` | `approvals` | `(mode, tool danger) → Allow \| Deny(reason) \| Ask { rule } \| Propose { rule }`, a total 3×2 matrix | enums; reason is a free diagnostic string only | **Named trust (W01)** — reason stated: total pure decision, no proof owed before the dispatch refinement (W16); the dispatch seam does call it, at its one call site `telos-agent/src/seam.rs` (line 140), so the W16 Aeneas refinement of that core is owed there; the boundary is TRUST.md #3 | C-T3 fixtures: guarded denial, plan denial, sovereign allow, unknown-tool fail-closed; flipping `Guarded` to `Allow` reddens `guarded_denies_the_mutating_write_at_the_boundary` |
| `approvals::decide_core` | `approvals` | `(mode, danger) → Allow, Ask or Propose`: the total 3×2 boundary matrix | enums by value; no String, format!, allocation, iterator, map or IO in the body, so it is inside the extractable cone; `decide` is the encoding layer (`danger_for` + the rule text) | **Aeneas (W16) — owed**; reason: `approvals.rs` names `crate::types`, whose reachability closure is the whole `intent-agent` crate (99 unresolved names when added to the shim) | the matrix tests plus `approvals_boundary::guarded_denies_the_mutating_write_at_the_boundary`; flipping Guarded+Mutating to Allow reddens 33 tests |
| `approvals::mode_for_invocation` | `approvals` | `(recorded mode, named this invocation) → mode`: a named mode wins, and no name resolves to `Guarded` for every recorded mode, so neither a fresh run nor a reopen inherits authority from the record | enums; the grant is a `NamedMode` holding an `Option<ApprovalMode>` and is no event field and no `ModeProfile` field, so nothing reads it back | **Named trust (INT-LC-T2a)** — reason stated: total pure decision over a per-invocation grant, no proof owed before the dispatch refinement (W16); the boundary is TRUST.md #3 | C-T2a-inherit (the function returns the recorded mode) → `a_reopen_does_not_inherit_the_recorded_mode`; C-T2a-default (`#[default]` moved off `Guarded`) → `guarded_is_the_default_mode`; C-T2a-decide (`Guarded` mutating forced to `Allow`) → `guarded_asks_for_a_mutating_tool`; the entry rule also holds in `an_invocation_that_names_no_mode_runs_guarded` and `a_nameless_invocation_cannot_execute_a_write` (`telos-agent/tests/approval_mode.rs:105-187`) |
| `path_jail` | `tools` | byte-slice containment predicate | bytes/indices | **Aeneas (W15b)** — proved (`cores::path::stays_inside`: admitted ↔ contained — no `..` above root, no absolute reset; OS/symlink at the encoding boundary) | escape fixtures (symlink/absolute); `ctrl-w15-path-predicate`; out-of-band mutant reddens the proof (`ctrl-w15-stays-inside-core`) |
| `admit_frame` | `evaluation::frame_admission` | `Admitted ↔ outstanding = Some(id) ∧ tag`; every other input is a typed refusal (`Unsolicited`/`StaleId`/`Unauthenticated`) | enums + `u64` + `bool`; the Ring-2 authentication primitive is the encoding boundary | **Aeneas (evaluation)** — `frame_admission.admit_frame` extracted by Charon→Aeneas; `admit_frame_spec` proved in the closed cone | `evaluation::frame_admission::tests::admitted_iff_outstanding_matching_id_and_tag`; `dropping_the_authentication_conjunct_is_observably_wrong` |
| `choose_suffix_cut` | `agent::conversation` | on the admitted domain (`protected_prefix ≤ total_messages`, bitmap longer than `total_messages`, `CutSafe` at the prefix) the returned cut lies in `[protected_prefix, max(protected_prefix, total_messages − desired_keep)]`, is bitmap-safe, and is the **greatest** safe index through that target; each refusal negates exactly one premise | `usize` indices + a `&[bool]` boundary bitmap; the wire scanner that populates the bitmap is a named, tested trust boundary, not proved | **Aeneas (evaluation)** — `conversation.choose_suffix_cut` extracted by Charon→Aeneas; `choose_suffix_cut_loop_spec`, `choose_suffix_cut_spec`, three one-premise refusals and `choose_suffix_cut_checked_witness` proved in the closed cone | `w06_compaction::ctrl_w06_compaction_preserves_prefix_and_only_complete_tool_batches` |
| `terminal_code` | `evaluation::decision` | `verified ∧ ¬torn ∧ finish_count = 1 ∧ closed` routes the recognized pairs `(finish,outcome)` `(0,0)→0`, `(1,2)→1`, `(2,1)→2`, and every other pair to infrastructure failure `3`; each replay premise failing is a separate refusal | three `bool` + `u64` + `u8`; no float, no string | **Aeneas (evaluation)** — `decision.terminal_code` extracted by Charon→Aeneas; `terminal_completed`, `terminal_ceiling`, `terminal_cancelled`, `terminal_untrusted_infra`, `terminal_unrecognized_pair` proved in the closed cone | `evaluation_decisions::only_verified_single_closed_sessions_are_gradeable` |
| `score_step` | `evaluation::decision` | one accumulating step: `reward > 10⁶` refuses, each of the three `u64` checked adds refusing separately; on success `count+1`, `sum + (graded ? reward : 0)`, `missing + (graded ? 0 : 1)` — a destroyed trial contributes 0 to the numerator and full weight to the denominator | `u64` moments; the reward scale is the encoding boundary | **Aeneas (evaluation)** — `decision.score_step` extracted by Charon→Aeneas; `score_step_rejects_out_of_range`, `score_step_success_shape`, `score_step_accepts_when_adds_succeed` and the three overflow refusals proved in the closed cone | `evaluation_decisions::destruction_keeps_the_denominator_and_cannot_increase_score` |
| `selection_ready` | `evaluation::decision` | `= true` iff all five evidence axes (`identity`, `schedule`, `exposure`, `completion`, `calibration`) are `true`; a false axis is never a reason to proceed | five `bool` | **Aeneas (evaluation)** — `decision.selection_ready` extracted by Charon→Aeneas; `selection_ready_spec` proved in the closed cone | `evaluation_decisions::missing_selection_evidence_refuses` |
| `fixed_score_micros` | `evaluation::decision` | `total = 0` and `passed > total` refuse; otherwise the score is exactly `passed · 10⁶ / total` (floor) | `u32` counts, `u64` intermediate; the fixed denominators are the encoding boundary | **Aeneas (evaluation)** — `decision.fixed_score_micros` extracted by Charon→Aeneas; `fixed_score_rejects_empty`, `fixed_score_rejects_overcount`, `fixed_score_micros_floor` proved in the closed cone | `oracle_integrity::all_thirteen_reference_solutions_pass_the_fixed_denominators` |
| `prune_set`, stall flag | `history` | windowed set ops; reserved drafts | integer sets | **Aeneas (W15)** — `stall_at`/`in_window` proved | window fixture; stall fixture (`ctrl-w15-window-inclusion`, `ctrl-w15-stall-quantization`) |
| suite `guards` | `evaluate` | per-suite integer predicates | fixed-point | **Aeneas per guard once encoded; else Named trust with reason** | one control per guard |
| `classify_diff` regex tagging | `components` | regex classification | n/a | **Named trust** | tag fixtures |
| `diagnose` | `round::analyst` | panel `\ T_t` — the untried components, in panel order; `T_t` is measured-only | sets of free strings (out of the Aeneas fragment) | **Named trust (W07)** — reason: set subtraction over free-form component names, no integer decision core; analysed, not owed, until a name-interned encoding exists | `an_already_tried_component_is_not_re_proposed`; making the tried-conjunct `true` reddens it and its three siblings |
| `format_dur`, markers M1–M4 | `timeview` | formatting | n/a | **Named trust** | golden snapshots |
| receipt canonicalization / hash chain | `receipts` | f64 bit-hex, chain order | bytes | **Encoding boundary + tests** | round-trip; tampered sample refuses |
| provider parsers, compaction, TUI, runners | various | n/a | n/a | **Named trust (tests)** | per-module controls |
| `merge_effective` | `settings::merge` | layered precedence over typed leaves: scalars replace, maps merge key-by-key, lists replace unless `+=`, `null` unsets at a layer | string-keyed paths; TOML leaves (strings/floats out of fragment) | **Named trust (W30)** — reason: keys, paths and file I/O are outside the Aeneas fragment; the precedence decision itself is integer-encodable (layer index) and is a future Aeneas candidate | `merge_rules_scalars_maps_lists_null`; reversing layer order reddens `provenance_is_deterministic_and_shows_shadowed_values` |
| `edit_distance` / `nearest_key` | `settings::merge` | integer Levenshtein over normalised key names; nearest within distance 2 by (distance, lexicographic) | integers after normalisation | **Aeneas candidate (W30) — owed**; until refined, Named trust | unknown-key suggestion fixtures; removing the distance bound or the tie-break reddens `unknown_key_is_a_hard_error_with_a_suggestion` |
| `ConfigEdit` / `apply_edit` | `settings::edit` | editor text → text: set/append/unset one dotted key; every byte outside the edited key preserved | strings/TOML document | **Named trust (W30)** — reason: string and document transform, no integer decision core | `edit_preserves_comments_and_only_touches_the_key`; dropping comment preservation reddens it |

## 3. Non-provable surface (must stay listed in TRUST.md)

Platform clock mapping (#11), sandbox syscalls (#4), shell spawn (#5), provider HTTP (#6), model
output parsing (#7), apeiron tables (#10), regex classification, float scoring (`ln`/`exp`),
formatting, TOML parse/serialize and config file I/O (`settings`). Each MUST name a failure mode
and a test-only status; none may be described as "proved".

## 4. Wave binding and sequence

- **W06** — `evaluate::aggregate` (proof lands with the estimator; the Evolver depends on it).
- **W15** — `edit_budget`, `novelty`, `path_jail`, `prune_set`/stall; adds the machine-readable
  `proof/register.toml` and the `proof_register` gate (a function annotated `#[pure_core]`
  without a register row reddens; a row without a control reddens).
- **W16** — `cost_rule`, `judge`, `select_round`, `relative_cost_change`, soft-ratchet if
  adopted, `approvals::decide`; receipt/constitution stores the refined-spec hash.
- **W24** — `classify_gap`, calibration counting/unknown rule.
  **Status as of 2026-09-25:** the toolchain is installed and verified — opam 2.6.0, OCaml 5.3.0 switch `aeneas`, Charon at `62585970` (the `charon-pin`), Aeneas `557f7a15`; the Lean backend is pinned to `leanprover/lean4:v4.31.0` with mathlib. Installer: `scripts/install-aeneas-toolchain.sh`; env: `~/.local/share/intent-toolchain/env.sh`. **Evidence (2026-09-25):** mathlib cache fetched and `lake build Aeneas` completed 1,704 jobs, exit 0.
  **W15 evidence (2026-09-25):** `crate::cores` was extracted by Charon → Aeneas → Lean; the frozen artifact `proof/IntentProofs/Extract.lean` (sha256 `d57234c1c77672f6b6fec0ab0621b7bedd9b7420a23e1d7db6241058104260c7`) builds green with 1,708 jobs. Proved on the artifact: `clamp_budget` band/endpoints/monotonicity, `in_window` window inclusion, `stall_at` spec. `novelty_count` and `stays_inside` are extracted only; their universal theorems are **owed** (loop invariants). A float in the fragment is refused by Aeneas with a typed error. Register: `proof/register.toml` (static gate `scripts/proof-register.py`); mutation controls: `scripts/w15-controls.py`. W24 rows remain owed.
  **W15b evidence (2026-09-25):** the two owed universal theorems are proved and the artifact is re-frozen: `proof/IntentProofs/Extract.lean` (sha256 `2c9979dc14e81394372a0acd83c8547e85ddebc92e912d84a8b339546be86e03`, definitions identical to W15; the `Source:` references now match the committed sources), proof-repo commit `03b8e7fac65159d0327118d0f9d152a040aabc59` (history in `proof/intent-proofs.bundle`). Proved: `novelty_count_spec` (exact first-occurrence count; both loops via `loop.spec_decr_nat` invariants), `novelty_count_nonneg`, `novelty_count_le_len`, `novelty_count_le_distinct`; `stays_inside_spec` (`r = true ↔ contained`: at every prefix `#PARENT ≤ #NORMAL` and no absolute reset), `stays_inside_contained`, `stays_inside_admits_inside`. Explicit preconditions (`n ≤ i64::MAX` / `len(kinds) ≤ i64::MAX`) are stated in the theorems and the register `algebra`. Mutation controls `ctrl-w15-novelty-core` / `ctrl-w15-stays-inside-core` seed an overcounting / out-of-band mutant in the frozen artifact and redden `lake build` — the statements are false of the mutants, so no proof can exist. `lake build`: 1,710 jobs green.
  **W06/W10 evidence (2026-09-30, extraction fragment extended):** the pipeline added `--start-from 'crate::eval::family_factor_table'` and `--start-from 'crate::memory::hygiene::stale_ratio_permille'`; artifact re-frozen at `proof/IntentProofs/Extract.lean` (sha256 `7f09bc3952508d3549635bb18c25f6951a99e9644c36c26a4275b3a02d046935`), proof-repo commit `788c28b7e2305d1d894d98a4760b9032a26da959` (history in `proof/intent-proofs.bundle`). Proved: `family_factor_table_band` (within `[1000, max_bound]`), `family_factor_table_unit` (`m ≤ 1 ⇒ 1000‰`), `family_factor_table_mono` (monotone non-decreasing in `m`), `stale_ratio_permille_zero` (`live = 0 ⇒ 0`), `stale_ratio_permille_le` (`stale ≤ live ⇒ ratio ≤ 1000‰`). `aggregate` and `resolve_role` assessed as owed: non-fragment types (`f64`, `BTreeMap`, `String`, `Option`), struct slice context matching, and dynamic allocation. Mutation controls `ctrl-w15-family-factor-core` and `ctrl-w15-stale-ratio-core` seed mutants in the frozen artifact and redden `lake build`. `lake build`: 1,711 jobs green.
- **W26** — `schedule_ready`, `admit_dispatch`, `classify_notification`.
- **W30** — `merge_effective`, `edit_distance`/`nearest_key`, `ConfigEdit`/`apply_edit`.
  **Owed as of 2026-09-25:** the integer edit-distance core is an Aeneas candidate; until
  refined it is Named trust. Secrets-by-reference and literal-secret refusal are tested, not
  proved. Controls live in `scripts/w30-controls.py`.
- **W27** — `SplitTag` predicate is a data invariant (tested); no Aeneas claim.

Differential testing against `~/Workspace/rrsi` remains the model-free guarantee for every
numeric core (`ROADMAP.md` §5); a divergence between the refined core and the reference on a
shared fixture is an objection no model can waive.
