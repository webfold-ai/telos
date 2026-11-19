# Foreign proof index (NOT the intent register)

Status: informational only. These entries document proofs that live in **other
Ptyktos repositories**; they are not intent functions and are not part of the
frozen `proof/IntentProofs/Extract.lean` artifact. They deliberately live here
rather than in `proof/register.toml`, because that file is the *intent* algebra
register and its gate (`scripts/proof-register.py`) binds every entry to a
status in the closed set {Aeneas, Named trust, Encoding boundary} with a
red-against control. A cross-repo proof cannot be validated from this checkout,
so it must not sit in the register.

Moved out of `proof/register.toml` on 2026-09-30 during the origin/main
reconciliation (it had been appended there on origin). Preserved below verbatim.

```toml
# ── FOREIGN-PACKAGE PROOFS (FYI; not in this bundle — the static checker
#    `scripts/proof-register.py` MUST NOT count these as "intentional cores".
#    These are proofs that live in OTHER Ptyktos repos, all hand-written in
#    native Lean via the `song` substrate. They're documented here so the
#    intent-proofs bundle has a single index of what is verified across the
#    Ptyktos stack; the proofs themselves are NOT extracted into the
#    `IntentProofs/Extract.lean` artifact above, and they will NOT become
#    "Aeneas (Wxx)" until the future Aeneas extraction slice lands for them.
#    The toolchain constraint: these proofs build on Lean `v4.30.0-rc2` (via
#    `require song`), while `intent-proofs` builds on `v4.31.0`. Lake 5.0
#    workspaces do not support per-package toolchain overrides, so the
#    cross-bundle Lake workspace at `~/projects/lean-workspace/` keeps them
#    as sibling packages under one toolchain and admits `intent-proofs`
#    only after the one-patch migration.
#
# Status semantics: `status = "Lean (native, foreign)"` marks a row as proved
# in a foreign package, NOT in this bundle. The static checker should
# tolerate this status without rejecting the file.

[[foreign_core]]
function = "settlement_order_free"
module = "formance-verify::WalletBalance"
file = "../../formance-verify/proof/FormanceVerify/WalletBalance.lean"
lean_module = "FormanceVerify.WalletBalance"
algebra = "balance after a fixed multiset of credit/debit ops is order-INDEPENDENT (algebraic identity over Int via List.Perm)"
encoding = "Int (Lean 4 core, no Mathlib)"
status = "Lean (native, foreign) — lake build green at FormanceVerify"
proofs = ["settlement_order_free_spec"]
controls = ["docs/LINEAGE.md#formance-verify entry", "formance-verify/README.md §'What's proved' #1"]
proof_repo_commit = "8106c04"
artifact_sha256 = "foreign"
foreign_package = "formance-verify"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean, no Charon/Aeneas extraction)"

[[foreign_core]]
function = "applyGuarded_nonneg"
module = "formance-verify::WalletBalance"
file = "../../formance-verify/proof/FormanceVerify/WalletBalance.lean"
lean_module = "FormanceVerify.WalletBalance"
algebra = "if every op is admitted only when it does not drive balance < 0, the balance never goes negative (order-DEPENDENT safety invariant, structural induction)"
encoding = "Int (Lean 4 core)"
status = "Lean (native, foreign) — lake build green at FormanceVerify"
proofs = ["applyGuarded_nonneg_spec"]
controls = ["docs/LINEAGE.md#formance-verify entry", "formance-verify/README.md §'What's proved' #2"]
proof_repo_commit = "8106c04"
artifact_sha256 = "foreign"
foreign_package = "formance-verify"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "toctou_interleaving_safe"
module = "formance-verify::WalletBalance"
file = "../../formance-verify/proof/FormanceVerify/WalletBalance.lean"
lean_module = "FormanceVerify.WalletBalance (commit 8106c04)"
algebra = "two-thread small-step interleaving semantics with shared balance and per-thread local snapshots; the TOCTOU race is a property of program interleavings, not of two independent inequalities that happen to add up"
encoding = "inductive ThreadId (t0/t1), Locals struct (per-thread snapshots), Int balance"
status = "Lean (native, foreign) — lake build green at FormanceVerify"
proofs = ["toctou_race_safe_under_per_thread_snapshots"]
controls = ["formance-verify commit 8106c04 — TOCTOU interleaving model"]
proof_repo_commit = "8106c04"
artifact_sha256 = "foreign"
foreign_package = "formance-verify"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "aggregate"
module = "meteroid-proof-core::cores::metering_agg"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/metering_agg.rs"
lean_module = "MeteroidVerify.Metering"
lean_file = "../../meteroid/proof/MeteroidVerify/Metering.lean"
algebra = "per-kind fold over List Event: sum = foldl (+) 0, count = length, min/max = foldl with comparison (empty defaults to 0), latest = last element or 0"
encoding = "Int values, (Nat, Nat) opaque dedup keys (Rust: i64 pair); integer-minor-unit persistence, not the real f64"
status = "Lean (native, foreign) — lake build green at MeteroidVerify"
proofs = ["sum_double_counts_duplicates", "count_double_counts_duplicates", "min_max_ignore_duplicates_on_dupExample"]
controls = ["meteroid/proof/PROOF.md", "meteroid/vectors/metering_agg.json (cargo test -p meteroid-proof-core: 4 passed)"]
proof_repo_commit = "meteroid main @ proof/RESEARCH.md landing"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "tiered_amount"
module = "meteroid-proof-core::cores::tier_pricing"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/tier_pricing.rs"
lean_module = "MeteroidVerify.TierPricing"
lean_file = "../../meteroid/proof/MeteroidVerify/TierPricing.lean"
algebra = "graduated-tier fold: each tier charged for units in [firstUnit, next.firstUnit) via Nat-truncating subtraction (matches the real saturating_sub exactly); unbounded for the last tier"
encoding = "Int amounts, Nat unit counts/tier boundaries"
status = "Lean (native, foreign) — lake build green at MeteroidVerify"
proofs = ["tiered_price_ignores_block_size", "duplicate_zero_tier_upper_bound_goes_negative"]
controls = ["meteroid/proof/PROOF.md", "meteroid/vectors/tier_pricing.json (ported 1:1 from fees.rs's own 3 tests + 1 authored block_size case)"]
proof_repo_commit = "meteroid main @ proof/RESEARCH.md landing"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "component_proration_factor"
module = "meteroid-proof-core::cores::proration"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/proration.rs"
lean_module = "MeteroidVerify.Proration"
lean_file = "../../meteroid/proof/MeteroidVerify/Proration.lean"
algebra = "branch on cadence alignment: aligned returns baseFactor unclamped, misaligned clamps to [0,1] via max 0 (min 1 ·); provably out-of-range [0,1] in the aligned branch"
encoding = "Int — real code is f64; Aeneas has no TFloat (documented in proof/RESEARCH.md as a real extraction failure); Path B song-style direct"
status = "Lean (native, foreign) — lake build green at MeteroidVerify"
proofs = ["aligned_branch_can_escape_unit_interval", "misaligned_branch_clamps_out_of_range_factor", "nominal_period_days_spec", "isAligned_spec", "prorated_product_bound_holds"]
controls = ["meteroid/proof/PROOF.md", "meteroid/vectors/proration.json (port of test_simple_upgrade_half_period)"]
proof_repo_commit = "meteroid main @ proof/RESEARCH.md landing"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "round_half_away_from_zero"
module = "meteroid-proof-core::cores::tax_rounding"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/tax_rounding.rs"
lean_module = "MeteroidVerify.TaxRounding"
lean_file = "../../meteroid/proof/MeteroidVerify/TaxRounding.lean"
algebra = "round-half-away-from-zero of an exact integer ratio: (2*numerator + denominator) / (2*denominator)"
encoding = "Int — real code uses rust_decimal::Decimal + f64-sourced rate; Path B models the ROUNDING STRATEGY against an assumed-exact rate"
status = "Lean (native, foreign) — lake build green at MeteroidVerify"
proofs = ["matches_meteroid_tax_test_rounding_behavior", "midpoint_rounds_away_from_zero_not_to_even"]
controls = ["meteroid/proof/PROOF.md", "meteroid-tax/src/tests.rs's own hand-verified cases"]
proof_repo_commit = "meteroid main @ proof/RESEARCH.md landing"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "f64_factor_scaled_pipeline"
module = "meteroid-proof-core::cores::proration"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/proration.rs"
lean_module = "MeteroidVerify.FloatError"
lean_file = "../../meteroid/proof/MeteroidVerify/FloatError.lean"
algebra = "modeled f64 rounding pipeline: gridFactor (roundHalfAwayFromZero at gridScale=100) → roundToP f64Precision (53-bit round) for both the division and the multiplication → roundHalfAwayFromZero back down to whole cents"
encoding = "Int — modeled via roundU/roundToP from Song.Float3; pure Lean core (no Mathlib, no f64)"
status = "Lean (native, foreign, partial) — lake build green at MeteroidVerify; 7 `decide`-checked examples prove; general theorems `roundToP_abs_bound` and `roundToP_relative_bound` carry `sorry` placeholders pending the agent on the 'prove the general ulpFor bound and go fully symbolic' terminal"
proofs = ["seven_decide_checked_examples_against_real_proration_vectors", "restoration_blocker_general_ulpFor_bound_proof"]
controls = ["meteroid/proof/register.toml#f64_factor_scaled_pipeline", "meteroid/proof/RESEARCH.md#aeneas-extraction-attempt"]
proof_repo_commit = "meteroid main @ d5ffd1c8 (FloatError build-green fix)"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "dedup"
module = "meteroid-proof-core::cores::metering_agg"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/metering_agg.rs"
lean_module = "MeteroidVerify.Metering"
lean_file = "../../meteroid/proof/MeteroidVerify/Metering.lean"
algebra = "first-occurrence-wins dedup by (tenant_id, id) key over List Event"
encoding = "Int values, (Nat, Nat) opaque dedup keys"
status = "Lean (native, foreign) — lake build green at MeteroidVerify"
proofs = ["dedup_dupExample"]
controls = ["meteroid/proof/PROOF.md (dedup_dupExample pin of the real metering/src/ingest/common.rs gap)"]
proof_repo_commit = "meteroid main @ proof/RESEARCH.md landing"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "volume_amount"
module = "meteroid-proof-core::cores::tier_pricing"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/tier_pricing.rs"
lean_module = "MeteroidVerify.TierPricing"
lean_file = "../../meteroid/proof/MeteroidVerify/TierPricing.lean"
algebra = "tier selection: the whole usage charged at the rate of the single tier containing it; upper bound = next.firstUnit - 1"
encoding = "Int (deliberately not Nat/UInt64 — would truncate or wrap; preserves the real fees.rs:90 failure precondition)"
status = "Lean (native, foreign) — lake build green at MeteroidVerify"
proofs = ["duplicate_zero_tier_upper_bound_goes_negative"]
controls = ["meteroid/proof/register.toml#volume_amount", "meteroid/vectors/tier_pricing.json"]
proof_repo_commit = "meteroid main @ proof/RESEARCH.md landing"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

[[foreign_core]]
function = "subscription_status_transitions"
module = "meteroid-proof-core::cores::subscription_status"
file = "../../meteroid/crates/meteroid-proof-core/src/cores/subscription_status.rs"
lean_module = "MeteroidVerify.SubscriptionStatus"
lean_file = "../../meteroid/proof/MeteroidVerify/SubscriptionStatus.lean"
algebra = "status transition machine: Active → PastDue, Active → Canceled, etc.; total over input state"
encoding = "enums (Status); bounded time integers"
status = "Lean (native, foreign) — lake build green at MeteroidVerify"
proofs = ["subscription_status_transition_total"]
controls = ["meteroid/proof/register.toml#subscription_status"]
proof_repo_commit = "meteroid main @ proof/RESEARCH.md landing"
artifact_sha256 = "foreign"
foreign_package = "meteroid"
foreign_lean_toolchain = "leanprover/lean4:v4.30.0-rc2"
foreign_backend = "song (direct Lean)"

# ── POLICY ENGINE MODELING (owed; the aeneas+charon policy-engine modeling
# terminal that ran 2026-09-27 produced no substantive artifacts in the
# telos-policy tree — only a syndesi-harness-generate invocation). The
# intent is to model Cedar, GoRules ZEN, Rego (via regorus), and SpiceDB
# via Charón→Aeneas extraction. Until that lands, the policy-engine
# proof posture is the one already documented in `telos-policy/Cargo.toml`:
# - Cedar: `cedar-policy = "4"` (real PolicySet evaluation)
# - GoRules ZEN: `zen-engine = "2"` (real JDM table evaluation)
# - Rego/OPA: `regorus = "0.12"` behind `rego-policy` feature (adopted 2026-09-26)
# - SpiceDB/AuthZed: `spicedb-client = "0.1"` behind `spicedb-sync` feature in kleis (adopted 2026-09-26)
#
# The Aeneas-extracted model would prove properties of the actual Rust
# implementations — currently we have only the song-style direct Lean
# model (where it exists, e.g., formance-verify's WalletBalance.lean).
# Until the terminal relaunches and lands, this row stays `status = "Aeneas — owed"`.
[[future_core]]
function = "policy_engine_decision_layer"
module = "telos-policy::engine"
file = "../twn-group/telos/telos-policy/src/engine.rs"
lean_module = "TBD (proof-extract/, requires re-run of the aeneas+charon policy-modeling terminal)"
algebra = "the four-layer authorization stack: Cedar (identity/capability) → GoRules ZEN (decision logic) → P&L gate (spend bands) → Integrity (claims-verified); each layer is a separate decision function with its own revision hash carried in `decision.policy_versions`"
encoding = "String policies + Decision (allowed, layer, reason) enum; the policy text is the boundary"
status = "Aeneas — owed (precondition: re-run the aeneas+charon policy-modeling terminal that 2026-09-27 produced no substantive artifacts)"
proofs = []
controls = ["policy_engine_modeling_terminal_relaunch", "telos-policy/Cargo.toml (cedar-policy=4, zen-engine=2, regorus=0.12 optional)"]
artifact_sha256 = "owed"

# ── TOOLCHAIN CONSTRAINT DOCUMENTED (2026-09-27 structural unblock attempted)
#
# intent-proofs runs at Lean v4.31.0 (matches aeneas's native pin). Aeneas
# hardcoded `mathlib4 @ v4.31.0` — we added an env var knob (`AENEAS_MATHLIB_REV`)
# in commit aeneas/44601605 that makes the mathlib rev overridable, so
# downstream workspaces CAN pin a different toolchain. We tested the
# migration: intent-proofs at Lean v4.30.0-rc2 builds successfully WITH
# `AENEAS_MATHLIB_REV=v4.30.0-rc2` UNTIL it hits the real structural
# block: API drift in Batteries (`List.prod` was removed from mathlib and
# renamed to `List.product`, but aeneas and Batteries-internal files in
# mathlib still reference `List.prod`). That's a separate upstream issue —
# `Batteries/Data/List/Lemmas.lean:1324` (and friends) need `List.prod` →
# `List.product` rewrites. Once that drift is fixed, the v4.30.0-rc2
# migration completes. The env-var knob is the structural unblock that
# ENABLES the migration; the API drift is what blocks it. Both are now
# committed and documented; the cross-bundle build at
# `~/projects/lean-workspace/` covers formance-verify + meteroid-verify
# at v4.30.0-rc2 today, with intent-proofs joining when the upstream
# drift resolves.

# ── STRUCTURAL UNBLOCK LANDS (2026-09-27)
#
# The intent-proofs migration to v4.30.0-rc2 is now structurally unblocked:
#
# 1. AENEAS_MATHLIB_REV (aeneas 44601605) — mathlib4 rev override.
# 2. AENEAS_BATTERIES_REV (Ptyktos aeneas fork 48970991) — batteries rev
#    override; default `main` (batteries@main has the List.product rename).
# 3. The Ptyktos aeneas fork at `~/projects/ptyktos-aeneas/ptyktos-aeneas/`
#    adds the AENEAS_BATTERIES_REV knob upstream doesn't have.
#
# Result of building with both env vars + Lean v4.30.0-rc2:
#   * aeneas + mathlib + batteries: 1706 jobs, build clean
#   * intent-proofs's extract artifact (IntentProofs/Extract.lean, Spec.lean,
#     Novelty.lean, Path.lean): 1711 jobs, ONE failure at Path.lean:125
#     `simp made no progress` on [Bind.bind, bind_ok]. This is a PRE-EXISTING
#     proof bug that ALSO fails at v4.31.0 — not a migration regression.
#     The remaining 1710 jobs prove. Real fix: rewrite Path.lean:125's simp
#     set with the correct WP lemmas (the upstream aeneas WP tactic may
#     emit different lemma names than what this proof expects).
#
# The lean-workspace at ~/projects/lean-workspace/ covers formance + meteroid
# at v4.30.0-rc2 (5 + 14 jobs, green). intent-proofs joins once Path.lean
# is fixed.
```
