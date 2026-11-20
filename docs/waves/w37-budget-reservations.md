# W37 — Budget reservations

Status: **closed 2026-10-04** — see `docs/waves/w37-closure.md` for the merges, the control runs,
the gates, the PROOF dispositions, the T6 verdict and the budget actuals. The account module and
the W37b launch-side slice are landed and gated; the accounting decision cores are **not**
extracted, and three of them are recorded assessed-owed in the closure record. Design:
`docs/DIAGNOSTICS.md` §7.4 is the authoritative envelope; this brief is the contract. Parent:
`docs/ROADMAP.md` W37. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`).

## Goal

One budget account per month, spent under a reservation. `spendable = monthly_limit − settled −
outstanding_commitments − protected_reserve` in micro-USD integers, all four terms checked;
reserved atomically before a launch, allocated before each provider request, settled with the
unused part released, and durable across crash, retry, cancellation and compaction. Two
supervisors that both read the same affordable allowance MUST NOT both reserve it.

## Entry

The diagnostics envelope (`docs/DIAGNOSTICS.md` §7.4) and W36's trust vocabulary. The
reserve/allocate/settle calls sit inside the runtime crate, not on a provider request: W38 owns
the request-side cap and W40 the planning and the surfaces, so W37 lands as a library the
integrator declares and no CLI surface is produced this pass.

## Files owned

`telos-runtime/src/budget.rs` — the accounting, the durable record and the
`flock`-serialised lifecycle. `telos-runtime/src/toml_io.rs` — its reader and renderer,
`#[path]`-included from `budget.rs` and unreachable alone; a second file because
`crates/intent-cli/src/tooling/gates.rs` caps a Rust file at 1200 lines (1127 + 531 + 929 pass).
`telos-runtime/tests/budget_state.rs` — the 14 tests. `scripts/w37-controls.py` — the
controls. `telos-runtime/src/lib.rs` carried the integrator's line (`pub mod budget;`) and
now does: the test target compiles the module by `#[path]` either way, and the landed tree builds
it inside the crate as well (`cargo clippy --locked -p intent-runtime --all-targets -- -D
warnings` exit 0; `cargo test --locked -p intent-runtime` exit 0, 73 tests across the targets).

## Tasks

- **T1 The identity.** `limit = settled + reserved + protected + spendable` closes at every state,
  `reserved = Σ (held + allocated)` over the rows, and an underflow is `Refusal::Overspent` with
  no spendable figure handed to the caller at all. Every state in every test asserts the identity
  through `Ledger::balanced`.
- **T2 The lifecycle.** `reserve` → `allocate` → `settle` → `release`, then `compact`. Each
  mutation acquires the account's `flock`, re-reads the file under it, checks authority, and
  writes temp → write → `fsync` → `rename` → directory `fsync`. The reservation row is the
  durable record: it survives the process that made it.
- **T3 The refusals, each attributable.** `InsufficientSpendable` names the requested figure and
  the spendable figure observed under the lock; `ChargeExceedsAllocated`, `DuplicateId`,
  `AllowanceExhausted`, `PriceUnknown`, `PriceChanged`, `NotAuthoritative`, `OpenReservation` and
  the overspent case each name a task, a row id or a 1-based line. An instance registry file is
  discovery only and is never independently spendable.
- **T4 Price freeze and identity of generations.** A reservation is worth what it was reserved at:
  a caller quoting a changed card is refused rather than re-valued, and a new reservation freezes
  the new card. The row id generation is the maximum over the file plus one, so a retry cannot
  overwrite the attempt before it and a row outside the `r-<digits>` form is refused instead of
  colliding.
- **T5 Unknown is not zero.** A missing price or a missing usage is `Unknown` and is refused or
  held, never priced at nothing; `settle(Usage::Unknown)` moves nothing, marks the row
  `unresolved` and leaves the whole commitment standing until the figure arrives through a
  second `settle`.
- **T6 The contract decision, recorded.** `release` with a drawn allowance outstanding returns
  **nothing** and marks the row `Unresolved { held, allocated }`. Retry exhaustion and
  cancellation say the task will make no further request; that is not a statement that the
  requests already made were free, and a provider may charge more than was allocated. The looser
  reading — return the never-allocated `held` remainder and keep only `allocated` outstanding — is
  one branch in `release` and reddens
  `budget_state_retry_exhaustion_and_cancellation_release_per_the_contract`; it is a contract
  question for the integrator, not an implementation detail.

## Controls

`scripts/w37-controls.py` replays four legs against the module target in a scratch copy of
`crates/`, so no control writes the live tree:

- **The gate leg** — `cargo test -p intent-runtime --test budget_state`, 14 passed.
- **The race leg** — `budget_state_two_supervisors_race_for_the_last_allowance`: two threads, two
  independently loaded `Account` handles, a real `flock` and a `Barrier(2)`, both asking for the
  full 9 000 000 µUSD spendable figure. Exactly one `Ok`, one
  `InsufficientSpendable { requested: 9000000, spendable: 0 }`, four rounds, and the reopen leg
  showing one row at `(10000000, 0, 9000000, 1000000, 0)`.
- **The Unknown-usage leg** — `budget_state_missing_usage_leaves_the_commitment_outstanding`:
  nothing moves at `(10 000 000, 0, 3 000_000, 1 000_000, 6 000_000)`, still unresolved after the
  reopen, and reconciled to `(10 000_000, 44_000, 0, 1 000_000, 8 956_000)`.
- **The release leg** — `budget_state_retry_exhaustion_and_cancellation_release_per_the_contract`:
  nothing drawn returns the whole allowance; 101 000 drawn under a 2 000 000 reservation returns
  nothing (`RetainedForReconciliation { held: 1_899_000, allocated: 101_000 }`) and survives the
  crash still reserved.

Two seeded mutations, each red by name and each restored byte-identical:

- **`seed-w37-stale-reread`** — `reserve` trusts the caller's stale in-memory copy instead of
  re-reading under the lock. The race test fails by name at
  `telos-runtime/tests/budget_state.rs:158` with `left: 2 / right: 1`: both supervisors
  hold `r-00000001` at 9 000 000 µUSD, an 18 000 000 µUSD double-spend against a 9 000 000 µUSD
  figure. 13 passed / 1 failed on the full target; the control quotes the filtered leg.
- **`seed-w37-release-returns-held`** — the drawn-allowance guard in `release` is inverted, so the
  two readings of T6 swap. The release test fails by name with
  `left: RetainedForReconciliation { held: MicroUsd(1000000), allocated: MicroUsd(0) } /
  right: Released { returned: MicroUsd(1000000) }`.

A compile error is not an attributable red: each seeded leg requires the named test to run and
fail. The script binds every run to the source digests it copied, refuses a copy whose digests
differ from the live tree, and re-checks the live tree's digests at exit.

## Acceptance

The identity closes at every state; the last affordable allowance yields exactly one reservation
under two competing supervisors; unknown price or usage is never zero; a changed price never
re-values an existing reservation; a cancelled turn with a drawn allowance keeps its commitment;
an instance record never spends; `cargo test -p intent-runtime --test budget_state`, `cargo
clippy -p intent-runtime --all-targets` and `scripts/w37-controls.py` are green. `cargo fmt -p
intent-runtime -- --check` is red on `telos-runtime/src/fleet.rs` and
`telos-runtime/src/fleet_ledger.rs`, neither of them this wave's; the three files above are
rustfmt-clean at `rustfmt --edition 2021 --check`.

Workspace-scope `cargo test --locked` was **open** through this wave's authoring: the receipt
attributes it to an E0004 match over `OverlayKind` in `crates/intent-tui/src/input.rs`, proved
independent of W37 by removing all three W37 files and reproducing the same error. That blocker is
discharged — `cargo check --locked -p intent-tui` exits 0 after `d7892b3`. The workspace run itself
does not complete: `cargo test --locked --workspace --all-targets` compiles every target and passes
755 tests over 53 of its 54 targets, then exceeds a 300 s bound inside
`crates/intent-cli/tests/tooling_prototype.rs::warm_reuse_cycle_is_measured_and_route_classified`
(pre-existing inference-prototype coverage, unrelated to this wave). W37 closes on the module
target, the crate target and this wave's controls; the workspace run is open on that CLI test.

## Proof

None claimed. Grade `tested`: the algebra is exercised by the module target, not extracted.

Extraction candidates, not done and not registered: the identity's closure, `RateCard::charge`,
the reserve/allocate/settle machine over the closed `Disposition` set, and the `settled`
recomputation fold. The `flock`, the atomic rename and the TOML reader are the impure boundary and
stay adapter (`docs/PROOF.md`). The natural statement refines
`telos-core/src/cores/schedule.rs:17` (`clamp_budget`), the only budget-shaped algebra in
the tree, and that is a three-arm clamp rather than accounting. Whoever extracts adds the
`#[pure_core]` attribute and the `proof/register.toml` row in the same task; no attribute is
written, so no register row is owed yet.

## Closure notes (2026-10-04)

Recorded here so the brief reads with what was later measured; the closure record
(`docs/waves/w37-closure.md`) carries the evidence.

- **Files landed beyond this brief's set.** The W37b slice (`3acaac0`:
  `telos-runtime/src/budget_view.rs`, `telos-runtime/src/fleet/budget_lease.rs`, `telos-runtime/src/fleet/tick.rs`,
  `telos-runtime/src/fleet_ledger.rs`, `telos-runtime/tests/budget_fleet.rs`,
  `scripts/w37b-controls.py`) is the launch-side half of this brief's goal and had no brief of its
  own; it is recorded as part of W37 by `docs/waves/w37-closure.md`. `telos-runtime/src/fleet.rs` and
  `src/lib.rs` each carried one integrator line.
- **`cargo fmt -p intent-runtime -- --check` is no longer red** on `fleet.rs` and `fleet_ledger.rs`;
  it exits 0 across the crate at `4387c2f`. The Acceptance paragraph below predates that.
- **The workspace run was not re-run at closure.** The blocker recorded above — 300 s exceeded
  inside `crates/intent-cli/tests/tooling_prototype.rs::warm_reuse_cycle_is_measured_and_route_classified` —
  stands, and closure rests on the module target, crate-level clippy and the two control scripts.
- **Both control scripts green at `4387c2f`**: `scripts/w37-controls.py` 8.36 s, exit 0, both seeds
  red by name and restored byte-identically; `scripts/w37b-controls.py` 20.9 s of its own 540 s
  budget, exit 0, both seeds red by name.
- **The `flock` / rename / TOML reader row is now written**: `docs/TRUST.md` #20, status Named
  trust, `tested` on the 14 module tests, with `seed-w37-stale-reread` and
  `seed-w37-release-returns-held` named as the two reds. The Proof section's "stay adapter" claim
  and this row are the same statement in two files.
- **T6 disposition settled as the integrator's verdict**: `RetainedForReconciliation`, the loose
  reading refused, carried by `seed-w37-release-returns-held`.
- **The three assessed-owed cores** — the identity closure (`Account::ledger` / `Ledger::balanced`),
  `RateCard::charge`, and the reserve/allocate/settle machine over the closed `Disposition` set —
  are named with their line anchors in the closure record. No `#[pure_core]` attribute and no
  `proof/register.toml` row exist, so nothing is owed by the `proof_register` gate today.
- **`w37` and `w37b` have no `control_catalog.json` entry**, so `intent controls --group w37` is not
  a route for them; the two Python consumers wired at `justfile` lines 138–139 are.

## Out of scope

The request-side output cap and bounded retry accounting (W38); admission integration, planning
and the surfaces (W40); purchasing credits; auto-increasing an envelope; and any claim that a
chosen allowance matches actual spend — forecast accuracy is unmeasured here, and the only claim
is that the bound is respected and cannot be double-spent.