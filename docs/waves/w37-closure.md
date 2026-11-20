# W37 closure — budget reservations

Status: **closed 2026-10-04** (measured at `4387c2f`). Both control scripts green with both
seeds red by name; the static gates green; the file protocol is now `docs/TRUST.md` #20. Two
obligations stay open and are recorded below rather than dropped: the workspace test run and the
extraction of the three assessed cores.

## Merged commits

| Commit | Content |
|---|---|
| `55472c0` | `telos-runtime/src/budget.rs` (1127), `src/toml_io.rs` (531), `telos-runtime/tests/budget_state.rs` (929), one line in `src/lib.rs` — the account, the durable record and the `flock` lifecycle |
| `63a9aed` | `docs/waves/w37-budget-reservations.md` (141), `scripts/w37-controls.py` (399), the `justfile` wiring of that script |
| `3acaac0` | W37b, "no launch without a durable grant; Unknown is never zero": `src/budget_view.rs` (330), `src/fleet/budget_lease.rs` (329 as merged), `src/fleet/tick.rs`, `src/fleet_ledger.rs`, `telos-runtime/tests/budget_fleet.rs` (824 as merged), `scripts/w37b-controls.py` (371), plus the `fleet.rs` and `lib.rs` lines |
| `9535170` | INTENT-CONSOLIDATE later touched three of the W37b files (`telos-runtime/src/fleet/budget_lease.rs` +70,
`telos-runtime/src/fleet_ledger.rs` +132/−30,
`telos-runtime/tests/budget_fleet.rs` +3) for the deployment-authority fold. The W37 controls re-verified green over that merge, so the W37b claim is stated at `4387c2f`, not at `3acaac0` |

`telos-runtime/src/budget.rs` and `toml_io.rs` have not been touched since `55472c0`
(`git log --oneline -- <path>` at `4387c2f`).

## Controls

Both scripts run in their own scratch copy of `crates/`, each with a real `flock` on the shared
target, each comparing the copy's digests with the live tree before the first run and again at
exit. Every cargo invocation ran under
`/home/socol/oc-tmp/bin/build-slot --timeout 900 -- systemd-run --user --scope -p MemoryMax=3G -p
MemorySwapMax=0 --`.

### `python3 scripts/w37-controls.py` — `measured`, exit 0, 8.36 s

```
w37 source identity (live tree):
  4098bcd998d7e287ce85e961405a70b9660f2fec3ea04eafbc58d5cf7894e74c  telos-runtime/src/budget.rs
  b4e444eacb82d52618385b07a13dd6963b0f1d1e47b6499485495391f64cf7db  telos-runtime/src/toml_io.rs
  5975d01f7d284ce60e22a37da6891a4898f3bd304acf890230ad6d546e17e48e  telos-runtime/tests/budget_state.rs
ok   control[ctrl-w37-gate]: green — the module target is 14/14 green [test result: ok. 14 passed; 0 failed; …]
ok   control[ctrl-w37-race]: green — two supervisors with independent handles and a real flock: exactly one reserves the last allowance [test result: ok. 1 passed; … 13 filtered out …]
ok   control[ctrl-w37-unknown-usage]: green — settle(Usage::Unknown) moves nothing, holds the whole commitment and survives the crash [test result: ok. 1 passed; …]
ok   control[ctrl-w37-release-retains]: green — release with a drawn allowance outstanding returns nothing and leaves the row unresolved [test result: ok. 1 passed; …]
ok   seeded[seed-w37-stale-reread]: named control ctrl-w37-race red as required — … [panicked at telos-runtime/tests/budget_state.rs:158:9: | assertion `left == right` failed: exactly one supervisor may reserve the last allowance, round 0: [(0, Ok(Reservation { id: "r-00000001", task: "t-0", | left: 2 / right: 1; test result: FAILED. 0 passed; 1 failed; … 13 filtered out …]
     seeded[seed-w37-stale-reread]: restored byte-identically, sha256 4098bcd998d7e287 = live 4098bcd998d7e287; restored tree green [test result: ok. 1 passed; …]
ok   seeded[seed-w37-release-returns-held]: named control ctrl-w37-release-retains red as required — … [panicked at telos-runtime/tests/budget_state.rs:500:5: | assertion `left == right` failed | left: RetainedForReconciliation { held: MicroUsd(1000000), allocated: MicroUsd(0) } / right: Released { returned: MicroUsd(1000000) }; test result: FAILED. 0 passed; 1 failed; …]
     seeded[seed-w37-release-returns-held]: restored byte-identically, sha256 4098bcd998d7e287 = live 4098bcd998d7e287; restored tree green [test result: ok. 1 passed; …]
ok   identity: the live tree's three digests are unchanged
elapsed: 8.36s

controls: all W37 controls green, both seeds red by name and restored
```

The two named reds:

1. **`seed-w37-stale-reread`** — `reserve` trusts the caller's in-memory copy instead of
   re-reading the file under the lock. `budget_state_two_supervisors_race_for_the_last_allowance`
   panics at `telos-runtime/tests/budget_state.rs:158` with `left: 2 / right: 1`: both
   supervisors hold `r-00000001` at 9 000 000 µUSD against a 9 000 000 µUSD figure, an
   18 000 000 µUSD double-spend. `FAILED. 0 passed; 1 failed; 13 filtered out`.
2. **`seed-w37-release-returns-held`** — the drawn-allowance guard in `release` is inverted, so the
   two readings of T6 swap. `budget_state_retry_exhaustion_and_cancellation_release_per_the_contract`
   panics at `telos-runtime/tests/budget_state.rs:500` with `left: RetainedForReconciliation
   { held: MicroUsd(1000000), allocated: MicroUsd(0) } / right: Released { returned:
   MicroUsd(1000000) }`. `FAILED. 0 passed; 1 failed; 13 filtered out`.

Neither red is a compile error: both name the test, and both restore byte-identically against the
live digest before re-running green.

### `python3 scripts/w37b-controls.py` — `measured`, exit 0, 20.9 s of its 540 s budget

```
digests (live tree, and the copy verified against them):
  7a044b82520e148f  telos-runtime/src/budget_view.rs
  466785f66ea422ea  telos-runtime/src/fleet/budget_lease.rs
  fd0972f4e47e7659  telos-runtime/src/fleet/tick.rs
  48adab077e5462ba  telos-runtime/src/fleet_ledger.rs
  12af8e5fcf2c3231  telos-runtime/tests/budget_fleet.rs
ctrl-w37b-gate  ok   budget_fleet: 9/9 (exit 0)
ctrl-w37b-state ok   budget_state: 14/14 (exit 0)
ctrl-w37b-fleet ok   intent-cli fleet: 27 (exit 0)
ctrl-w37b-clone ok   budget_fleet_spendable_is_derived_from_four_provenanced_terms (exit 0)
seed-w37b-unknown-zero ok   budget_fleet_a_term_that_was_not_observed_is_unknown_never_zero must fail (exit 101, 0 passed)
seed-w37b-drop-reserve ok   budget_fleet_a_launch_the_account_cannot_afford_reaches_no_route must fail (exit 101, 0 passed)
PASS  ctrl-w37b-gate
PASS  ctrl-w37b-fleet
PASS  ctrl-w37b-clone
PASS  seed-w37b-unknown-zero
PASS  seed-w37b-drop-reserve
elapsed 20.9s; budget 540s
```

The script prints each seed's test name, exit and passed count but not the panic, so the two
attributable diagnostics were captured separately on the same warm scratch target and the copy was
restored and re-verified (`budget_fleet` 9/9 green, digests unchanged):

1. **`seed-w37b-unknown-zero`** — `BudgetState::spendable` answers `Known(ZERO)` for a term that
   was not observed. `budget_fleet_a_term_that_was_not_observed_is_unknown_never_zero` panics at
   `telos-runtime/tests/budget_fleet.rs:221` with
   `assertion left == right failed: Unknown, not Some(0)` / `left: Some(MicroUsd(0)) / right: None`.
2. **`seed-w37b-drop-reserve`** — the launch path reaches the route before reserving.
   `budget_fleet_a_launch_the_account_cannot_afford_reaches_no_route` panics at
   `telos-runtime/tests/budget_fleet.rs:665` with
   `assertion left == right failed: no route is reached without a reservation` / `left: 1 / right: 0`.

Neither W37 script has an entry in `crates/intent-cli/src/tooling/control_catalog.json` (the
catalogue's twenty-four groups are w01…w45-*; `justfile` line 62 names w37 and w37b among the
groups with no catalogue entry), so the Python consumer is the only route for these two groups and
both are wired into the `controls` recipe at `justfile` lines 138–139.

## Gates

Every command below ran in the worktree `/home/socol/oc-tmp/intent-w37close`, pinned at `4387c2f`,
with `docs/waves/w37-closure.md`, `docs/waves/w37-budget-reservations.md` and `docs/TRUST.md` as the
only edited files. The live tree's HEAD was `4387c2f` when the worktree was cut and had advanced to
`11c9a54` by the end of this lane; `git diff --stat 4387c2f 11c9a54` over `crates/intent-runtime`,
both control scripts, the W37 brief and `docs/TRUST.md` is empty, so the numbers below describe the
same W37 source at either commit.

| Gate | Command | Exit |
|---|---|---|
| static gates (Rust) | `./target/debug/intent check --root .` | 0 — `gates: green`, 14 checks `ok` |
| static gates (Python twin) | `python3 scripts/gates.py` | 0 — `gates: green` |
| lint | `cargo clippy --locked -p intent-runtime --all-targets -- -D warnings` | 0 |
| format | `cargo fmt -p intent-runtime -- --check` | 0 |
| module targets | `ctrl-w37-gate` / `ctrl-w37b-gate` above | 0 |

`cargo fmt -p intent-runtime -- --check` now exits 0 across the crate, including the two files the
brief recorded as red (`fleet.rs`, `fleet_ledger.rs`); the brief's note is stale on that point. The
six W37/W37b source and test files are also rustfmt-clean individually
(`rustfmt --edition 2021 --check` per file, exit 0 each).

### The docs-edit control

A seeded bad citation in `docs/TRUST.md` #20 reddens `docs_paths`, and the restore is
byte-identical:

- seeded a citation naming the file `w37-budget-reservations-owed.md` under docs/waves — the
  directory split off here, so this record's own prose is not itself a citation the gate must
  resolve — in place of `telos-runtime/src/budget.rs:747` →
  `./target/debug/intent check --root .` exit 1, `FAIL docs_paths` /
  `docs/TRUST.md: reference <the seeded path> does not exist under the repository root, the only base a citation is read from (failure #8)`;
  `python3 scripts/gates.py` exit 1, `FAIL docs_paths`.
- restored → sha256 of `docs/TRUST.md` equals the seeded-run digest (`f276b8a88af353d1…`), and both
  gates return to exit 0 with `ok   docs_paths`.

The row's own citations resolve at `4387c2f`: `telos-runtime/src/budget.rs`,
`telos-runtime/src/toml_io.rs`, `telos-runtime/tests/budget_state.rs` and
`scripts/w37-controls.py` are the four paths it names, and both named seeds are the two entries
`scripts/w37-controls.py` prints and reddens above.

## Proof rows — assessed, owed

No W37 row exists in `proof/register.toml` and none is owed by the `proof_register` gate, because no
W37 file carries a `#[pure_core]` attribute (`rg pure_core` over `budget.rs`, `toml_io.rs`,
`budget_view.rs`, `fleet/budget_lease.rs` returns nothing). The register rule is one row per
attribute, so whoever extracts adds the attribute and the row in the same task; adding the attribute
alone fails `proof_register`.

Three cores are **assessed, owed** — each is a pure integer decision over the closed
`Disposition` set and each is a candidate for the next extraction pass:

1. **The identity closure** — `Account::ledger` (`telos-runtime/src/budget.rs:548`) and
   `Ledger::balanced` (`:361`): `limit = settled + reserved + protected + spendable` with
   `reserved = Σ (held + allocated)`, and an underflow refused as `Refusal::Overspent`. Exercised
   at every state of all 14 module tests; not extracted.
2. **`RateCard::charge`** (`telos-runtime/src/budget.rs:164`) — the frozen price and usage
   to a charge, `None` where the price or the usage is unknown, which is what makes unknown
   unpriceable rather than zero. Exercised by the price-freeze and unknown-usage legs; not
   extracted.
3. **The reserve/allocate/settle machine** over the closed `Disposition` set — `reserve` (`:828`),
   `allocate` (`:899`), `settle` (`:956`), `release` (`:998`), the row-id generation (maximum over
   the file plus one) and the four-term spendable derivation in
   `telos-runtime/src/budget_view.rs`. This is the state machine the W37 acceptance rests
   on, so it is the largest of the three. Not extracted.

Also assessed, owed, and lower priority: the `settled` recomputation fold in `compact`
(`telos-runtime/src/budget.rs:1027`).

The `flock`, the atomic rename and the TOML reader are the impure boundary, stay adapter, and are
now `docs/TRUST.md` #20. The natural statement for the identity refines
`telos-core/src/cores/schedule.rs:17` (`clamp_budget`, proved at W15), which is a three-arm
clamp rather than accounting; an extraction would state the four-term identity, not reuse that row.

**Grade: `tested`.** No Aeneas theorem covers W37, and nothing here is labelled proved.

## Decisions

1. **T6, the drawn-allowance disposition — integrator verdict, recorded at closure.** `release` with
   a drawn allowance outstanding returns **nothing** and marks the row `Unresolved { held,
   allocated }`, surfaced as `ReleaseOutcome::RetainedForReconciliation { held: 1_899_000,
   allocated: 101_000 }`. The looser reading — return the never-allocated `held` remainder and keep
   only `allocated` outstanding — is refused. A supervisor saying the task will make no further
   request is not a statement that the requests already made were free, and a provider may charge
   more than was allocated. The refusal is carried by `seed-w37-release-returns-held`, quoted above:
   inverting the guard is red by name with the two outcomes swapped.
2. **`docs/TRUST.md` #20** is the file-protocol row the brief's Proof section owed: `flock` +
   temp → `fsync` → `rename` → directory `fsync` + the strict TOML reader, failure mode a lost or
   double-settled commitment across crash, with both seeded reds named. Status **Named trust**,
   not Aeneas, `tested` on the 14 module tests.
3. **No CLI surface.** W37 lands as a library the integrator declares, as the brief's Entry
   section specified; W38 owns the request-side cap and W40 the planning and the surfaces.

## Budget actuals

| Item | Budget | Measured |
|---|---|---|
| `scripts/w37-controls.py` | 540 s registered control-group ceiling; 900 s `build-slot` timeout | 8.36 s, exit 0 |
| `scripts/w37b-controls.py` | 540 s internal whole-invocation budget (the script refuses itself above it) | 20.9 s, exit 0 |
| scratch pre-warm for the W37b target (one cold `cargo test --no-run` of `budget_fleet`, `budget_state`, `intent-cli --test fleet`) | 900 s | 21.65 s |
| `cargo build --locked -p intent-cli` (gate binary) | 900 s | 18.10 s |
| `cargo clippy --locked -p intent-runtime --all-targets -- -D warnings` | 900 s | 14.58 s cold, exit 0 |
| `./target/debug/intent check --root .` | — | 3.10 s, exit 0 |
| `python3 scripts/gates.py` | — | 0.25 s, exit 0 |
| per-file Rust cap (`budget` gate, `MAX_FILE_LINES`) | 1200 lines | 1127 `budget.rs`, 531 `toml_io.rs`, 929 `budget_state.rs`, 330 `budget_view.rs`, 395 `fleet/budget_lease.rs`, 827 `budget_fleet.rs` — all under |

The wave brief declares no token or cost ceiling, so there is no wave spend to report against one.

## Deferred

1. **The workspace test run.** The brief records `cargo test --locked --workspace --all-targets`
   passing 755 tests over 53 of 54 targets and then exceeding a 300 s bound inside
   `crates/intent-cli/tests/tooling_prototype.rs::warm_reuse_cycle_is_measured_and_route_classified`
   (pre-existing inference-prototype coverage, unrelated to this wave). **Not re-run at closure** —
   this record's evidence is the module target, the crate-level clippy and this wave's two control
   scripts. The workspace run stays open on that CLI test.
2. **The three assessed-owed cores** (identity closure, `RateCard::charge`, the
   reserve/allocate/settle machine) are unproved. Whoever extracts adds the `#[pure_core]`
   attribute and the `proof/register.toml` row in the same task, and an `Aeneas` item ships a
   mutation control that reddens the refinement.
3. **No catalogue entry for `w37`/`w37b`.** The Rust group runner cannot execute these two groups,
   so `intent controls --group w37` cannot be the route; the two Python consumers are wired into
   `just controls` (`justfile` lines 138–139) and are the only route. Registering them is the
   W06R migration's business.
4. **Forecast accuracy is unmeasured.** The claim here is that the bound is respected and cannot be
   double-spent, not that a chosen allowance matches actual spend.
5. **The W37b slice has no filed brief of its own.** It landed under `3acaac0` as the launch-side
   half of the same goal ("reserved atomically before a launch"), and `scripts/w37b-controls.py`'s
   docstring is the only written contract for it. It is recorded here as part of W37; whether that
   satisfies `docs/ROADMAP.md` §1's filed-brief rule is the integrator's call, not this record's.

## Reproduce

```sh
git worktree add /home/socol/oc-tmp/intent-w37close 4387c2f
cd /home/socol/oc-tmp/intent-w37close
/home/socol/oc-tmp/bin/build-slot --timeout 900 -- systemd-run --user --scope \
    -p MemoryMax=3G -p MemorySwapMax=0 -- python3 scripts/w37-controls.py
/home/socol/oc-tmp/bin/build-slot --timeout 900 -- systemd-run --user --scope \
    -p MemoryMax=3G -p MemorySwapMax=0 -- python3 scripts/w37b-controls.py
cargo build --locked -p intent-cli
./target/debug/intent check --root .
python3 scripts/gates.py
```

The W37b scratch target must be warm for the run to fit its own 540 s budget: one
`cargo test --locked -p intent-runtime --test budget_fleet --test budget_state -p intent-cli
--test fleet --no-run` with `CARGO_TARGET_DIR=/home/socol/oc-tmp/int-budget-control/target` in a
tree laid out as the script lays it out (`crates/` plus `Cargo.toml`, `Cargo.lock`, `justfile`)
pays the cold build once — 21.65 s here. A stale tree at that path (extra crates, a nested
`telos-agent/intent-agent`) makes `cargo --locked` demand a lock update and the script
refuses.