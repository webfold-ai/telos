# MIGRATION — telos = one fused core

Owner-fixed target shape: **telos is ONE fused core workspace**. `telos-core`
and `intent-core` do not survive as two cores; where they overlap the fused
core keeps **intent's trial/attempt model** and **telos's receipt/signature/proof
half**, and `verify/` (Lean) stays in telos.

Every row below is a path that moved, or a name that changed, in the step that
is named in the first column.

## Step (a) — intent-core / intent-pure-core / intent-runtime into telos

Source: `webfold-ai/peregrine-agent` master `390c51bb`, `crates/intent/` (the
nested workspace: 3,422 files, 7 members, its own `Cargo.lock`, excluded from
the peregrine-agent parent at `Cargo.toml` line 54).

| old path | new path |
|---|---|
| `peregrine-agent:crates/intent/crates/intent-core` | `telos:telos-core` |
| `peregrine-agent:crates/intent/crates/intent-pure-core` | `telos:telos-pure-core` |
| `peregrine-agent:crates/intent/crates/intent-agent` | `telos:telos-agent` |
| `peregrine-agent:crates/intent/crates/intent-runtime` | `telos:telos-runtime` |
| `peregrine-agent:crates/intent/crates/intent-agent/vendor/agent_loop` | `telos:telos-agent/vendor/agent_loop` |
| crate `intent-core` | crate `telos-core` (`telos_core::`) |
| crate `intent-pure-core` | crate `telos-pure-core` (`telos_pure_core::`) |
| crate `intent-agent` | crate `telos-agent` (`telos_agent::`) |
| crate `intent-runtime` | crate `telos-runtime` (`telos_runtime::`) |
| binary `intent-agent` | binary `telos-agent` |

### The overlap, and how it is resolved

Two cores answered "what happened" in two shapes:

| concern | before | after (the one core) |
|---|---|---|
| trial/attempt model | `intent-core::eval::Trial` (`Terminal`) | `telos-core::eval::Trial` — kept, intent's half |
| receipt shape + store seam | `telos-receipt::{DecisionReceipt, ReceiptStore, Drawer}` | `telos-core::{DecisionReceipt, ReceiptStore, Drawer}` — re-exported, telos's half, ONE name for the type |
| signature scanner | `telos-signature::{scan, SignatureFindings, …}` | `telos-core::{scan, SignatureFindings, …}` — re-exported |
| a returned task's receipt | `intent-core::payloads::FleetReceiptEvent { receipt: Option<String> /* a PATH */, detail: String /* prose */ }` | `telos-core::payloads::FleetReceiptEvent { receipt: Option<String> /* path, provenance */, integrity: Option<String> /* the artifact integrity column */, detail: String }` |
| the integrity column's value | — (no column existed) | `telos-core::receipt::receipt_integrity` — telos's own SHA3-256 content address over the receipt body (`telos_receipt::content_address`), never a second digest implementation |
| event-log chain digest | `intent-core::store::hash` (SHA-256, the log chain) | `telos-core::store::hash` — kept, it is the log chain over different bytes and neither replaces the other |
| Lean proofs | `telos:verify/` | `telos:verify/` — stays in telos, untouched |

The `integrity` column is the brief's rule made concrete: *"intent
artifacts/*.chain digest becomes the artifact integrity column, not a second
store"*. A fleet receipt row now carries an address a verifier can check next
to the path it was read from; a receipt whose body cannot be read gets **no**
address, because the address of unreadable bytes is not a claim anyone can
check.

### What the move had to repair (the source did not build)

The intent workspace at `peregrine-agent` master `390c51bb` **did not compile**:
`crates/intent` was a nested workspace that no CI ran and that had rotted.
Every repair below is listed because a reader must be able to tell "the move
broke it" from "it was already broken".

| what | where | what it was | what it is now |
|---|---|---|---|
| the memoryfold dependency | `telos-agent/Cargo.toml` | `git = "memoryfold (private)"` — that repository is GONE, and its manifest pinned `path = "../modelfold"`, `path = "../guardfold"`, `path = "../aim-core"`, which cannot resolve from a git dependency, so the crate could not resolve at all | `git = "iotadb (private)"`, `package = "memoryfold"` — memoryfold now lives inside the one store repo, same five taxonomy types, one home. The fresh resolve carries **no hashtrinity** (`cargo tree -i hashtrinity` is empty) |
| a duplicated re-export | `telos-runtime/src/fleet.rs` | `pub use fold::{check, fold, Cause, Finding, LeaseHold, Verdict};` appeared TWICE at module scope — `error[E0252]`, six errors, the crate did not compile | one re-export |
| the receipt number type | `telos-agent/src/orchestrate/receipt.rs` | `CanonicalF64` deserialised through `deserialize_any`, and serde_json's `arbitrary_precision` feature — ON here because zen-engine turns it on for `telos-policy` — hands `deserialize_any` a private one-entry MAP instead of a number, so `receipt_contract_fields_round_trip` failed the moment the core shared a workspace with the policy engine | deserialised through serde_json's own `Value`, which understands that representation; the contract (a float number OR a canonical bit-hex string) holds in both feature settings. **This is the negative control for the fusion**: put `deserialize_any` back and the receipt contract test goes red |
| the wake test's clock | `telos-runtime/src/wake.rs` | the test wrote a file twice and compared mtimes; on any filesystem whose clock ticks coarsely (this box included) both writes share one mtime and the test measured the filesystem, not the code | the test sets the mtime explicitly on both sides, so it measures the poller |
| the session id's epoch window | `telos-runtime/src/bin/intent-mcp/session_tools_tests.rs` | the window was measured AFTER the open, but the open connects the configured MCP servers (seconds on a loaded host), so the id was blamed for the connect's duration | the window is anchored at the CALL, which is when the id is minted |

### Build

```
cargo test --workspace
```

(run in `telos/`; the workspace is `telos-policy`, `telos-receipt`,
`telos-client`, `telos-injection`, `telos-signature`, `telos-workorder`,
`telos-core`, `telos-pure-core`, `telos-agent`, `telos-runtime`).

### Test counts

| | passed | failed | ignored |
|---|---|---|---|
| BASELINE — `telos` main `0c606b1`, before this step | 55 | 0 | 1 |
| AFTER — this branch | see the PR comment for the exact count | | |

The baseline is the named one: `cargo test --workspace` at `0c606b1` on the
same box, same target directory, same toolchain (rustc 1.96.1).

### What is NOT in this step

- `intent-cli`, `intent-tui`, `intent-harness` stay in peregrine-agent (step
  (b)); they are the surfaces, not the core.
- `intent-context`, `intent-ingest` — orphaned crates inside the tree (step
  (b) deletes it). Their home is an owner decision, recorded on the step (b)
  task.
- `intent-harness-adapters/pi` — moved OUT of the retiring tree to
  `peregrine-agent:extensions/` (`intent-governance.ts`, `intent-rules.ts`),
  with the other Pi extensions. The operating rules it injects are duplicated
  in `telos-runtime/src/orca.rs::worker_brief`, which is the canonical text:
  the completion contract comes from the task's own definition of done, never
  from a fixed checklist.
- The intent repo's non-crate content (`docs/`, `design/`, `proof/`,
  `artifacts/`, `domains/`, `AGENTS.md`, `justfile`) — an owner decision,
  recorded on the step (b) task.
- The caretaker engine crates (step (c)) and conduit's context-assembly half
  (step (d)).

## Consolidation (peregrine crates/intent into telos)

Source: `webfold-ai/peregrine-agent` at `455e5fff` (branch `wt-core-remove`),
`crates/intent/`. The Rust core under it was snapshotted by step (a) at
`390c51bb`, and no `.rs` or `.toml` under `crates/intent/` changed after that.
The only later change is `bfc7518d`, which touched three TypeScript files under
`crates/intent/crates/intent-harness-adapters/pi/` (`intent-governance.ts`,
`intent-governance.test.ts`, `rules.ts`). Those are TypeScript, out of scope for
this step, and have no home in telos. They are recoverable from `455e5fff`.

### Method

Each file under peregrine's `crates/intent/crates/{intent-core, intent-pure-core,
intent-agent, intent-runtime}` (not `target/`, not the nested `Cargo.lock`) was
compared with the telos file at the same relative path. Classes:

| class | meaning | action |
|---|---|---|
| IDENT | byte-identical | none |
| RENAME_ONLY | identical once the step (a) crate rename is applied (`intent_core`/`intent-core` to `telos_core`/`telos-core`, likewise for pure-core, agent, runtime) | none: the rename is the move |
| DIFFERS | different after the rename | decided per file below |
| TELOS_ONLY | in telos only | kept |
| PORTED | in peregrine only | copied into telos (below) |

Result, per crate (peregrine file count = sum of the classes):

| peregrine crate | telos crate | files | IDENT | RENAME_ONLY | DIFFERS | TELOS_ONLY | PORTED |
|---|---|---|---|---|---|---|---|
| `intent-core` | `telos-core` | 85 | 47 | 26 | 12 | 1 (`src/receipt.rs`) | 0 |
| `intent-pure-core` | `telos-pure-core` | 2 | 1 | 0 | 1 | 0 | 0 |
| `intent-agent` | `telos-agent` | 148 | 51 | 66 | 25 | 0 | 6 |
| `intent-runtime` | `telos-runtime` | 59 | 15 | 28 | 16 | 0 | 0 |
| **total** | | **294** | **114** | **120** | **54** | **1** | **6** |

**Why telos is the newer side on every DIFFERS file.** Peregrine's copy is the
step (a) input. Telos carries four kinds of change that peregrine does not, and
every DIFFERS file falls in one of them:

- **L, layout (telos kept).** Path strings in doc comments, `#[path]`, fixture
  and rates roots, and `target/` scratch roots. Peregrine's strings were written
  for the nested `crates/intent/` workspace, two levels deeper than telos. Telos's
  strings are correct for telos's depth.
- **R, repair (telos kept).** A failure in peregrine's copy that telos fixed:
  a duplicate `pub use fold::{...}` (`E0252`, six errors, the crate did not
  compile); a `deserialize_any` visitor that breaks when serde_json's
  `arbitrary_precision` is on (the receipt contract test; the same negative
  control step (a) records); a wake test that measured filesystem mtime
  granularity, not the poller; a session-id window measured after the MCP connect
  instead of at the call; a decision test whose wording depended on DNS
  behaviour.
- **F, fusion (telos kept).** The receipt integrity column and the re-exports
  that make the one core (`telos-core/src/receipt.rs`, `payloads.rs`, `lib.rs`,
  `fleet_ledger.rs`).
- **M, manifest (telos kept).** Telos's `[workspace.package]` carries no
  `rust-version`, so the crates state `version`, `edition` and `rust-version`
  explicitly. `telos-core` depends on `telos-receipt` and `telos-signature`.
  `telos-agent`'s `memoryfold` points at `webfold-ai/iotadb` (see step (a)).

No DIFFERS file drops a peregrine behaviour. One test assertion was widened on
purpose (see `inbound_mcp_decide.rs` below): it accepts either wording for an
unresolvable name, and still requires the `intent_decide: service_unreachable:`
prefix that names the refusal.

### DIFFERS, per file

| crate | file | class | decision |
|---|---|---|---|
| telos-core | `Cargo.toml` | M | telos adds `telos-receipt`, `telos-signature`; `rusqlite` 0.32 bundled (one `links = "sqlite3"` per graph, step (a)) |
| telos-core | `src/lib.rs` | F, L | `pub mod receipt`; re-exports `telos-receipt` and `telos-signature` as the one name for each |
| telos-core | `src/payloads.rs` | F | `FleetReceiptEvent.integrity` (the artifact integrity column) |
| telos-core | `src/round/critic.rs` | L | `CONSTITUTION_PATHS` and the test strings name telos paths. Still lists `crates/intent-cli/...` (see stale citations) |
| telos-core | `src/round/selection/tests.rs` | L | doc comment |
| telos-core | `src/selection.rs` | L | doc comment |
| telos-core | `src/selection/deployment.rs` | L | doc comment |
| telos-core | `src/stats/breaks.rs` | L | doc comment |
| telos-core | `src/stats/rates.rs` | L | fixture root `../rates` (telos has `rates/` at its root) |
| telos-core | `src/stats/request_cost.rs` | L | doc comment |
| telos-core | `tests/w45_replacement_axes.rs` | L | doc and `seeded_site` strings |
| telos-core | `tests/w45_replacement_protected.rs` | L | doc comment |
| telos-core | `src/receipt.rs` (TELOS_ONLY) | F | new: the integrity column is `telos_receipt::content_address` over the receipt body, never a second digest |
| telos-pure-core | `Cargo.toml` | M | explicit `version`/`edition`/`rust-version` (no inheritance from telos's `[workspace.package]`) |
| telos-agent | `Cargo.toml` | M, R | explicit versions; `memoryfold` repointed (step (a)) |
| telos-agent | `src/bin/intent-mcp-fixture-server.rs` | L | doc path |
| telos-agent | `src/emission/tokenizer.rs` | L | doc path |
| telos-agent | `src/model_loop_tests.rs` | L | fixture `../domains/tiny/fixtures/wire` |
| telos-agent | `src/orchestrate/engine.rs` | L | doc path |
| telos-agent | `src/orchestrate/receipt.rs` | R | `CanonicalF64` deserialises through `serde_json::Value`, not `deserialize_any`. This is the step (a) negative control: restore `deserialize_any` and the receipt contract test goes red |
| telos-agent | `src/tools/mcp/stdio.rs` | L | doc path |
| telos-agent | `src/tools/path_jail.rs` | L | doc path |
| telos-agent | `src/trace_emit.rs` | L | doc path |
| telos-agent | `tests/approvals_boundary.rs` | L | fixture `../domains/tiny/fixtures` |
| telos-agent | `tests/eventlog_replay.rs` | L | fixture root |
| telos-agent | `tests/lsp_diagnostics.rs` | L | fixture root |
| telos-agent | `tests/mock_loop.rs` | L | fixture root |
| telos-agent | `tests/providers_fixtures.rs` | L | fixture root |
| telos-agent | `tests/tools_core.rs` | L | fixture root |
| telos-agent | `tests/w10_controls.rs` | L | fixture root |
| telos-agent | `tests/w26_cancel.rs` | L | scratch root `../target/w26-tmp` |
| telos-agent | `tests/w26_dispatch.rs` | L | scratch root |
| telos-agent | `tests/w26_fork.rs` | L | scratch root |
| telos-agent | `tests/w26_harvest.rs` | L | scratch root |
| telos-agent | `tests/w26_lifecycle.rs` | L | scratch root |
| telos-agent | `tests/w26_notify.rs` | L | fixture `../domains/tiny/fixtures/stream/notifications.json` |
| telos-agent | `tests/w27_visibility.rs` | L | scratch root and fixture |
| telos-agent | `tests/w45_replacement_policy.rs` | L | doc and `seeded_site` strings |
| telos-agent | `tests/w45_replacement_seam.rs` | L | doc and `seeded_site` strings |
| telos-runtime | `Cargo.toml` | M | explicit versions |
| telos-runtime | `src/bin/intent-mcp/main.rs` | L | doc path |
| telos-runtime | `src/bin/intent-mcp/session_tools_tests.rs` | R | the session id's epoch window is anchored at the call, not at its end (the open connects MCP servers for seconds) |
| telos-runtime | `src/bin/intent-mcp/session_write.rs` | L | doc path |
| telos-runtime | `src/decision_endpoint_tests.rs` | L | `../docs/TRUST.md` |
| telos-runtime | `src/fleet.rs` | R | duplicate `pub use fold::{...}` removed (`E0252`) |
| telos-runtime | `src/fleet/tick.rs` | L | doc path |
| telos-runtime | `src/fleet_ledger.rs` | F | a receipt row carries the integrity column (`receipt_integrity_of_file`); a blocker row carries none |
| telos-runtime | `src/wake.rs` | R | the test sets the mtime explicitly on both writes; it no longer measures the filesystem's clock |
| telos-runtime | `tests/budget_state.rs` | L | doc path |
| telos-runtime | `tests/host_snapshot.rs` | L | doc path |
| telos-runtime | `tests/host_snapshot_fixture/mod.rs` | L | doc path |
| telos-runtime | `tests/inbound_mcp_decide.rs` | L, R | doc path. The unresolvable-name assertion accepts a `connect` failure as well as `resolve` (DNS wildcards turn one into the other), and still requires the `intent_decide: service_unreachable:` prefix |
| telos-runtime | `tests/launch_gate.rs` | L | doc path |
| telos-runtime | `tests/w43_deployment_controller.rs` | L | doc path |
| telos-runtime | `tests/w45_replacement_deployment.rs` | L | doc path |

Counts: telos-core 12 + telos-pure-core 1 + telos-agent 25 + telos-runtime 16 =
54 DIFFERS, plus one TELOS_ONLY (`telos-core/src/receipt.rs`).

### PORTED into telos

| peregrine (`crates/intent/crates/intent-agent/...`) | telos | why |
|---|---|---|
| `vendor/agent_loop/legacy/bench/agentbench_substr.log` | `telos-agent/vendor/agent_loop/legacy/bench/` | step (a) did not copy them. The likely cause is telos `.gitignore`, which has `*.log` ("Agent scratch - never commit"). Recorded bench output, read by nothing. Committed with `git add -f`; `.gitignore` is unchanged |
| `.../legacy/bench/evermembench_substr.log` | same | same |
| `.../legacy/bench/gaia_llm.log` | same | same |
| `.../legacy/bench/gaia_substr.log` | same | same |
| `.../legacy/bench/memoryarena_llm.log` | same | same |
| `.../legacy/bench/memoryarena_substr.log` | same | same |

Not ported, by design: `crates/intent/Cargo.lock` (the nested workspace lock)
and `proof/evaluation/Cargo.lock`. Both are gitignored, and telos's own
`Cargo.lock` is gitignored too, so a lock is regenerated, not carried.

### Support trees

| peregrine | telos | files | result |
|---|---|---|---|
| `crates/intent/docs` | `docs` | 154 | 96 IDENT, 52 RENAME_ONLY, 6 DIFFERS. The six are historical wave and study logs (`docs/study/ui-review-codex.md`, `docs/waves/w01-real-model-loop.md`, `w20-closure.md`, `w20b-emission.md`, `w25-closure.md`, `w37-closure.md`) where step (a) rewrote some `crates/intent-*` prose paths and not others. Not normative. Telos kept |
| `crates/intent/domains` | `domains` | 144 | 143 IDENT, 1 RENAME_ONLY (`domains/evolve/README.md`) |
| `crates/intent/proof` | `proof` | 28 | 17 IDENT, 8 RENAME_ONLY, 2 edited in this step (`proof/evaluation/Cargo.toml`, `src/lib.rs`, below). `proof/evaluation/Cargo.lock` not ported (gitignored) |
| `crates/intent/rates` | `rates` | 6 | 5 IDENT, 1 RENAME_ONLY (`rates/deepseek/README.md`) |

### Edits in this step

- `proof/evaluation/Cargo.toml`: the pure-core dependency pointed at
  `../../crates/intent-pure-core`, which telos does not have. It now reads
  `telos-pure-core = { path = "../../telos-pure-core" }`. Nothing in
  `proof/evaluation/src/` uses the crate name.
- `proof/evaluation/src/lib.rs`: five `#[path]` includes. Three point at telos
  (`telos-agent/src/conversation.rs`, `telos-core/src/selection/deployment.rs`,
  `telos-core/src/selection/hard_axis.rs`). `decision.rs` and `frame_admission.rs`
  point at files moved into `proof/evaluation/src/` (see the port section below).
  In a scratch copy with telos-pure-core, `cargo test` passes (3 tests in
  `frame_admission`).
- `telos-agent/vendor/agent_loop/legacy/bench/*.log`: six files copied in, above.

### Deleted from peregrine (no telos copy)

Peregrine's `crates/intent/` is deleted by this step (`wt-core-remove`). Everything
below either has a telos copy (the core, support trees) or has none. Recover
any of it from peregrine `455e5fff`, where `crates/intent/` was last changed by
`bfc7518d`.

| what | files | telos copy |
|---|---|---|
| `crates/intent-cli` (workspace member, the `intent` binary) | 109 | bin and library source ported to `telos-runtime/src/bin/intent/` (59 files); see the port section |
| `crates/intent-tui` (workspace member) | 86 | none |
| `crates/intent-harness` (workspace member) | 16 | none |
| `crates/intent-ingest` (orphan, not a member) | 20 | none |
| `crates/intent-context` (orphan, not a member) | 7 | none |
| `crates/intent-harness-adapters` (orphan, TypeScript) | 3 | none |
| `artifacts/` | 1249 | none |
| `runs/` | 1182 | none |
| `design/` | 61 | none |
| `scripts/` | 41 | none |
| `reviews/` | 7 | none |
| `tests/` | 4 | none |
| top-level files: `Cargo.toml`, `Cargo.lock`, `README.md`, `AGENTS.md`, `VOICE.md`, `CONTRIBUTORS.md`, `commit_msg.txt`, `justfile`, `.gitlab-ci.yml`, `.mailmap`, `.gitignore` | 11 | telos has its own |
| the core crates (`intent-core`, `intent-pure-core`, `intent-agent`, `intent-runtime`) | 294 | yes, in telos (above) |
| `docs/`, `domains/`, `proof/`, `rates/` | 332 | yes, in telos (above) |

Total: 3422 files, the whole of `crates/intent/` at `455e5fff`.

### Stale citations left in telos (recorded, not fixed)

These are text, not build inputs, except where marked. None is changed here:

- `telos-core/src/round/critic.rs` `CONSTITUTION_PATHS` still lists
  `crates/intent-cli/src/tooling/gates.rs`, `.../proof_register.rs` and
  `.../control_catalog.json`. Those exist nowhere now. The file is inside its own
  fence, so it was not edited.
- `telos-core/src/settings/roles.rs` (lines 2 and 26) cites
  `docs/w25-model-switching.md`; the file is `docs/waves/w25-model-switching.md`.
- `telos-runtime/src/fleet/tick.rs` cites `docs/FLEET-SUPERVISOR.md`, which
  exists in neither repository.
- `telos-workorder/src/lib.rs` has `add_source("docs/architecture.md")` as a
  test string. It is not read from disk.
- `design/*.md` is cited from 21 Rust or TOML files, `scripts/*.py` (for example
  `scripts/w26-controls.py`, `scripts/w37-controls.py`) from 28, and `reviews/*.md`
  from 8. `proof/register.toml` cites `scripts/` three times. None of those
  directories is in telos now. They are the non-crate content that step (a) left
  as an owner decision.

### Owner decisions

1. **`proof/evaluation`** is resolved. `decision.rs` (88 lines) and
   `frame_admission.rs` (95 lines) were moved from peregrine `455e5fff` into
   `proof/evaluation/src/`, and the includes, `run.sh`, `IntentEvaluation/Extract.lean`,
   `Proofs.lean` and `README.md` were repointed. The gate itself (`run.sh`,
   which needs charon, aeneas and lake) has not been run here, so
   `Extract.lean` has only its `Source:` lines edited by hand, not regenerated.
2. **`design/`, `scripts/`, `reviews/`, `artifacts/`, `runs/`** were not ported.
   The telos citations above make `design/` and `scripts/` the ones most likely
   to matter. Porting them is an owner call. The port section below records why
   `artifacts/` and `runs/` were not moved.
3. **The three TypeScript adapter files** from `bfc7518d` have no telos home.

### Build and test status

- `cargo check --workspace` and `cargo test --workspace` in telos fail at
  dependency resolution, before any compile, with `failed to get sangsec as a
  dependency of package telos-signature` and `got 401` from
  `https://github.com/webfold-ai/talon` (rev `fad2cae`). The same failure happens
  at telos `70b5fba`, this step's baseline, so the failure predates this step.
- Crates with no private dependency were tested in a scratch workspace outside
  the repository: `telos-pure-core` 0 tests, `telos-receipt` 3, `telos-injection`
  12, `telos-workorder` 8. `telos-gate-core` (its own `[workspace]`) 30 unit
  tests, 0 doc tests.
- Not built here: `telos-signature`, `telos-core`, `telos-agent`,
  `telos-runtime`, `telos-policy`, `telos-client`, `telos-gate`. Each depends on
  `sangsec` (through `telos-signature`) or another private git repository.
- `cargo fmt --check` already failed at `HEAD` (96 hunks in 37 files, most in
  `telos-agent` and `telos-policy`). This step did not reformat anything.

## Port: intent-cli into telos-runtime (the `intent` binary)

`webfold intent status|run` (peregrine `src/cmd/intent.rs`) shells out to an
`intent` binary. That binary was intent-cli, which this step deletes from
peregrine. It is now the `intent` target of `telos-runtime`. Peregrine finds it
at run time through `INTENT_BIN` or `PATH` and does not depend on telos at build
time.

### What was ported

- Source: peregrine `455e5fff:crates/intent/crates/intent-cli/src/`, 64 files,
  minus five route modules (below). 59 files now live in
  `telos-runtime/src/bin/intent/`, including `evaluation/`, `tooling/`,
  `round_cmd/`, `session_cmd*`, `suite_cmd/`, `agent_cmd`, `drive.rs` and
  `main.rs`.
- Renames, applied to `.rs` and `.json`: `intent_core`, `intent_agent`,
  `intent_runtime` and `intent_pure_core` become `telos_core`, `telos_agent`,
  `telos_runtime` and `telos_pure_core`. Hyphenated crate names in comments and in
  `tooling/control_catalog.json` change the same way. Persisted or user-visible
  strings were not renamed. The binary keeps the name `intent`.
- `telos-runtime/Cargo.toml`: adds `telos-pure-core`, `regex`, `toml`, `syn`,
  `libc` and `signal-hook`, plus `[[bin]] name = "intent"`. The existing
  `intent-mcp` bin is unchanged.
- `telos-runtime/build.rs` (new, adapted from intent-cli's `build.rs`). It still
  exports `INTENT_SOURCE_SHA256` and `INTENT_INSTRUMENT_SHA256`, which
  `suite_cmd.rs` reads through `env!`. Two changes: the source bundle covers the
  `telos-*` member directories and the root `Cargo.toml` (intent hashed `crates/`),
  and `Cargo.lock` is optional because telos does not commit one. The instrument
  bundle covers `src/bin/intent/evaluation`. Receipts or runs whose hash was
  recorded against intent's `crates/` tree will not match these values.
- `main.rs` route changes: a bare `intent` prints the usage text, where it used to
  open the console. `intent tui`, `intent ui`, `intent harness` and
  `intent context` print that they are not in this binary and exit 1.
  `console()` and `ensure_session()` are removed, and so is `mint_session_id()`,
  which only `ensure_session()` called. The usage text and module doc are pruned to
  match.

### Deliberately not moved

| what | files | reason |
|---|---|---|
| `intent-tui` (`ui_cmd*`, the console behind bare `intent` and `intent tui`) | 86 in the crate; 3 routes | The TUI is a separate surface, and `webfold intent` needs only `status` and `run`. Owner instruction. |
| `intent-harness` (`harness_cmd`, `intent harness`) | 16 in the crate; 1 route | Not in the owner's list. It had no telos copy, and its only caller was the harness route. Recorded here as a deviation: the route is stubbed. |
| `intent-context` (`context_cmd`, `intent context`) | 7; 1 route | Not in the owner's list. Same reason as `intent-harness`: no telos copy, one route, stubbed. Deviation. |
| `tests/` of intent-cli (integration tests) | 43 | The owner asked for bin and library code, so tests are excluded. They also depend on intent-tui, intent-harness, the intent `domains/` layout and recorded runs. Deviation: they can be recovered from `455e5fff`. |
| `artifacts/` | 1249 | Generated output from past intent runs. It is evidence, not source, and `intent run` regenerates it. Nothing in the port reads it. |
| `runs/` | 1182 | Same reason as `artifacts/`: generated run records. |
| `design/` | 61 | Design notes the telos citations point at (see stale citations). Not moved because porting them is an owner call. |
| `scripts/` | 41 | Falsifier and gate scripts that telos citations point at. Same owner call as `design/`. |

### Known gaps in the port

- Not compiled. `telos-runtime` depends on `telos-core`, which depends on
  `telos-signature`, which needs `sangsec` from a private git repository. That
  fails here with the same 401 as above, so no part of the port has been built.
  The `intent` bin will have compile errors wherever telos's API differs from
  intent's. The files marked DIFFERS in the consolidation table are the likely
  places.
- `tooling/` (`intent check|controls|guard|proof|suite`) reads the intent
  repository's layout. `tooling/control_catalog.json` still names
  `crates/intent-tui/...`, `crates/intent-cli/...` and `crates/intent-agent/...`
  paths. Those commands will report missing files in telos. This data was not
  rewritten, because its entries describe the old repository.
- `oracle.rs` and `oracle_rpc.rs` `include_str!` paths (six, all in test modules)
  now use `../../../../../domains/...`. The files sit in
  `telos-runtime/src/bin/intent/evaluation/`, five directories below the telos
  root, so five `../` reach `domains/`. Each target was confirmed to exist.
  `cargo test` was not run, so this is unverified by compilation.
- Repo-root paths read at run time, such as `domains/evolve` in `suite.rs`,
  `mod.rs` and `archive_cmd.rs`, and `docs/`, `proof/` and `crates/intent-cli/`
  in `tooling/`, resolve against the working directory. They were not changed.
  Telos has `domains/`, `docs/` and `proof/` at its root, so those resolve when
  run from the telos root. The `crates/intent-cli/...` paths
  (`tooling/controls_group.rs`, `controls.rs`, `control_counts.rs`) name a
  directory telos does not have, and they are part of the known gap above.
- `prompt_cmd.rs` and `tooling/command.rs` have prose that cites
  `crates/intent-cli/...` paths. These are text only.

### Verification

- `rustfmt --check` on all 59 files: no parse errors, and every `mod` declaration
  resolves.
- `telos_*::segment` paths used by the bin: 35 distinct, 319 uses. A check against
  each crate's `lib.rs` and module files resolved 34. The one left is
  `telos_pure_core::pure_core`, the attribute macro, which compiles in the proof
  shim.
- `cargo metadata --no-deps` in telos: exit 0. `telos-runtime` shows bin targets
  `intent` and `intent-mcp`.
- Proof shim in a scratch copy with the moved `decision.rs` and
  `frame_admission.rs`: `cargo test` passes (3 tests in `frame_admission`).
- Not done: any `cargo check` or `cargo build` of `telos-runtime` or its bin
  (blocked by `sangsec`), and the `run.sh` gate (needs charon, aeneas and lake).

## Step (b) — margin merged into telos (2026-11-26)

margin (the autonomous P&L operator on Circle Arc) is not a separate product beside telos: its policy gate *is*
telos's, and it ran that gate twice. Step (b) first moved margin in whole (telos#19), then merged it (this change).

Source: `webfold-ai/peregrine-agent` master `121a10e9`, `crates/margin/` (16 crates, 306 files), imported into
peregrine-agent on 2026-10-23 from `Webfold/margin` @ `031339d`. History: `git subtree add` of `git subtree
split --prefix=crates/margin` (123 commits), plus two commits that bring `margin/` to exactly peregrine-agent
master (the split misses post-import edits and four files from the history rewrite).

### What was redundant, and is gone

| margin had | telos has | now |
|---|---|---|
| `margin-policy` (`services/policy`, 925 lines): Cedar, a hand-parsed "ZEN" table whose `decisions[].logic` blocks were never evaluated, P&L gate | `telos-policy`: the same Cedar and P&L logic ("unchanged from margin's `services/policy`"), plus a real `zen-engine` JDM evaluation and a content-hashed receipt | **deleted**; every dependent uses `telos-policy` |
| `margin_ledger::Dec` (`decimal.rs`) | `telos_policy::Dec` | identical byte for byte; `margin-ledger` re-exports telos's, so there is one money type |
| `policies/cedar/margin.cedar` | `telos-policy/policies/cedar/margin.cedar` | identical; margin's copy **deleted**; telos embeds it (`MARGIN_CEDAR`, `PolicyEngine::margin()`) so no caller needs a repo-root path |
| the control plane's own gate, then `telos_client`'s identical gate, behind four `to_telos_*` type converters | | **one gate**; the converters and `telos-client` dependency are gone |
| four policy test files (`policy_matrix`, `cedar_parse`, `cedar_variants`, `cedar_diag`) | | moved to `telos-policy/tests/margin_*.rs` |

### What was added to telos-policy so margin could use it

- `PolicyEngine::spend_band(purpose)` and `SpendBand`: margin's planner refuses a spend at planning time from the
  band; telos had no accessor. The caps are parsed from the same JDM table the ZEN layer evaluates, and a test
  evaluates a spend at the reported cap (passes) and above it (refused).
- `PolicyEngine::authorize_blocking`: for synchronous callers; margin's loop is synchronous and telos's
  `authorize` is async.
- `PolicyEngine::margin()` and `MARGIN_CEDAR`.

### Other changes

- margin's 15 remaining crates are **members of the telos workspace** (one `Cargo.lock`); the nested workspace,
  its `Cargo.toml` and its `Cargo.lock` are deleted.
- `margin-events` carries the kvlog's own error (`EventError::Kvlog`); `kleis` now comes from `iotadb`.
- `margin-control-plane` files receipts through `telos_receipt::persist_receipt` with `RoomReceiptStore`, an
  adapter over iotaDB's `RoomStore`. A drawer id is the `RoomStore`'s BLAKE3 address, not telos's SHA3-256.
- `margin-diligence` reads the Cedar policy from `telos_policy::MARGIN_CEDAR`, no longer from candidate file paths.
- The mattermost-bot handler runs authorization on a blocking thread: telos's `authorize` future is not `Send`
  (the ZEN evaluator is not), so it cannot be awaited inside an axum handler.
- The bot's `/propose` response now serialises telos's `Decision`: `policy_versions` is a list of pairs and
  there is a new `receipt_hash` field.
- `.github/workflows/margin-dashboard-export.yml` and `margin/docs/margin-in-the-harness.md` moved here from
  peregrine-agent.

### Verification

See the numbers in the pull request; they are not repeated here so this file does not go stale.

### Not done

- `margin/apps/marketing` and the Node `margin/apps/evidence-dashboard` are deleted: the marketing site is its own repo
  and the dashboard is the Rust `margin/services/evidence-dashboard`.
- margin's docs still say `margin-policy`, `crates/margin` and `Webfold/...` in places; they are historical
  records and were left as written.
- `margin/rules/jdm/commercial-rules.json` (margin's table, with a `vendor_terms` table the policy engine never
  read) is still there; telos's spend bands live in `telos-policy/src/spend_bands.jdm.json`. Nothing was merged
  between them because nothing was found reading `commercial-rules.json` after the policy crate went.
- The `telos-runtime` `intent` binary fix (#20) and its 18 environmental test failures are recorded under step (a).

### Finished (item 73, margin/headroom deduplication)

Step (b) left the absorbed tree in place; it is now removed. Every margin member's functionality has one
canonical telos home (the table above), and nothing outside the tree depended on any of it: a workspace-wide
manifest scan found zero `margin-*` dependencies outside `margin/`, and the only non-manifest callers were
two Python tests. `margin/` is deleted from the workspace members and from the repository, including the two
nested member locks (`margin/services/ledger`, `margin/supervisor`). The two exceptions with real callers:

- `packages/domain-packs/schema/pattern.schema.json` moved to `telos-receipt/schemas/`
  (`domain-pack-pattern.schema.json`) with its `$id` bytes unchanged — `tests/test_schema_registry.py`
  resolves it as one of the four operation wire identities.
- `run/dogfood` + `scripts/dogfood` (the constructed trace-runner fixture and its compatibility shim) existed
  only for `tests/test_trace_runner.py`; that test is deleted with its subject. `run/receipts` (47 recorded
  cycles) is historical data, deleted with the tree.

`headroom/` stays as step (c) placed it — own workspace, own lock, excluded from the root workspace — for the
structural reason recorded there: `headroom-py` is a pyo3 extension built with maturin, and keeping it out of
the workspace keeps that out of everyone else's dependency graph (the same pattern `telos-gate-core` and the
nested `conduit` workspace use). Attribution rows A6/A8 in `ATTRIBUTION.md` are updated to match this layout.

---

## Step (c) — headroom moved into telos (2026-11-29)

Source: `webfold-ai/peregrine-agent` master `95f5940c`, `headroom/` — the memory/compression subsystem:
`headroom-core` (the compression transform traits, the relevance/BM25 face, the CCR stores), `headroom-simulators`
(configurable local provider simulators) and `headroom-py` (the pyo3 extension module).

| old path | new path |
|---|---|
| `peregrine-agent:headroom/crates/headroom-core` | `telos:headroom/crates/headroom-core` |
| `peregrine-agent:headroom/crates/headroom-simulators` | `telos:headroom/crates/headroom-simulators` |
| `peregrine-agent:headroom/crates/headroom-py` | `telos:headroom/crates/headroom-py` |
| `peregrine-agent:headroom/{sql,tests,deny.toml,LICENSE,RUST_DEV.md,rust-toolchain.toml}` | `telos:headroom/…` (unchanged) |

### What the move had to repair (the source did not build)

The `headroom/` directory **did not resolve** at `master`, for three independent reasons. Every repair below is listed
because a reader must be able to tell "the move broke it" from "it was already broken".

| what | at `master` | now |
|---|---|---|
| four `[patch]` sections | `modelfold` (two URL keys), `guardfold` and `verdict` all pointed at sibling checkouts — `../../modelfold`, `../../guardfold`, `../../verdict/verdict` — that **do not exist on any machine**. Cargo refused the whole workspace: `patch location '…/verdict/verdict' does not contain packages matching 'verdict'` | deleted. Every one of those crates is fetched from its published source by the dependency that asks for it (modelfold pulls `webfold-ai/guardfold` at a pinned revision), so the patches were dead weight for URLs nothing requests |
| `memoryfold` | a path-dep to `../../memoryfold`, and the crate itself depended on `memoryfold` as a **separate crate** — a repository that is gone | memoryfold now lives inside the one store repo, as `iotadb::memory`. The dependency is dropped and the ten call sites in three files become `use iotadb::memory::{…}` |
| `modelfold` | a path-dep to `../../modelfold` | `git = "modelfold (private)", rev = "6f07ff837d6c"` — the revision `headroom-core` already used |
| the hasher imports | `md-5` and `sha2` were declared as dependencies but **never imported**, so `Md5::new()` and `Sha256::new()` did not resolve in five files | the imports are there (`use md5::{Digest, Md5};`, `use sha2::{Digest, Sha256};`) |
| `wirefold::crypto` | `sha256`/`md5` take `&[u8]` now; two call sites passed `content.as_bytes().as_bytes()` and one passed `canonical.as_bytes()` on a `Vec<u8>` | one call each, with the right type |
| `InMemoryCcrStore` | referenced by two tests in `headroom-py` and by `RUST_DEV.md`, but **no such type exists** in `headroom-core` | the tests use `MemoryfoldCcrStore::new()` — the in-memory store that does exist — and the doc names it |

So the source was not "moved and fixed": it was **broken in five ways**, and the move is what made the repairs visible
enough to do.

### Where it sits

`headroom/` keeps its own `[workspace]` table and its own `Cargo.lock`, and the telos workspace **excludes** it — the
same pattern `telos-gate-core` and the two vendored trees already use. `headroom-py` is a pyo3 extension module that
must be built with maturin, and keeping it out of the telos workspace keeps that out of everyone else's dependency
graph.

Fusing headroom's crates into the telos workspace, the way step (b) fused margin's, is **available and not done here**:
it would merge the two lock files and put `headroom-core` behind telos's build for everyone. That is a build-topology
decision, not a move, and it is not implied by moving the directory.

### Naming

The crate names (`headroom-core`, `headroom-simulators`, `headroom-py`) are unchanged by this step: they are the
component's own names and the files in `headroom/` refer to each other by them. The *repository* naming around them —
`Webfold/…`, `webfold-coding-agent`, `memoryfold` — is recorded where it still exists rather than rewritten here, so
that a reader can tell what moved from what was renamed.

### Verification

See the pull request for the measured numbers.

## Step (d) — conduit into telos (Orca item 187)

Source: `webfold-ai/conduit` main `08e34908`, imported with `git subtree add --prefix=conduit`, so every conduit
commit is an ancestor of this tree (`git log -- conduit/` follows the old history). Licence (Apache-2.0), `NOTICE`,
`DCO`, `redact/LICENSE-betterleaks` and `redact/LIFTED-FROM.md` are unchanged.

| old | new |
|---|---|
| `conduit:src`, `conduit:Cargo.toml` (crate `conduit`) | `telos:conduit/` (nested workspace, excluded from the root like `headroom`) |
| `conduit:mcp` (package `conduit-mcp`) | `telos:conduit/mcp` (package name unchanged) |
| `conduit:{redact,taskq,taskbus-outbox,completion}` | `telos:conduit/{redact,taskq,taskbus-outbox,completion}` |
| `conduit-mcp = { git = ".../conduit", rev = … }` in telos-runtime, telos-hook, telos-agent | `conduit-mcp = { path = "../conduit/mcp" }` |
| conduit's `telos-policy` / `telos-harness` git pins (`c9c2c0f9`, `8f9a697d`) | `path = "../telos-policy"`, `path = "../telos-harness"` |

This removes the cross-repository cycle: conduit pinned telos and telos pinned conduit-mcp. External consumers re-pin
`conduit-mcp` to `git = ".../telos", package = "conduit-mcp"` at the merge revision; `webfold-ai/conduit` is archived only
after every consumer has re-pinned.

## Step (e) — agentvfs into telos (Orca item 490)

Source: `webfold-ai/agentvfs` main `90893f33b49ee06abab1c6fc47264c4f57a19488`, imported with
`git subtree add --prefix=agentvfs`, so every agentvfs commit is an ancestor of this tree
(`git log -- agentvfs/` follows the old history). Licence (Apache-2.0), `NOTICE`, `DCO`,
`THIRD-PARTY-LICENSES.md` and the upstream attribution files are unchanged.

| old | new |
|---|---|
| `agentvfs:crates/agentvfs` (package `agentvfs`) | `telos:agentvfs/crates/agentvfs` (package name unchanged) |
| `agentvfs:crates/agentvfs-cli` (package `agentvfs-cli`, bin `agentvfs`) | `telos:agentvfs/crates/agentvfs-cli` (package and bin names unchanged) |
| `agentvfs`'s `telos-shell = { git = ".../telos", tag = "v0.1.0" }` | unchanged by this step; switching it to `path = "../../../telos-shell"` needs a regenerated `agentvfs/Cargo.lock`, which needs a build host |
| `agentvfs = { git = ".../agentvfs", rev = … }` in peregrine-agent-api `daemon/host` | `agentvfs = { git = ".../telos", package = "agentvfs", tag = … }` (after a telos tag carrying this step) |

`agentvfs/` keeps its own `[workspace]` table and its own `Cargo.lock`, and the telos workspace
**excludes** it (`Cargo.toml` `exclude`), the same pattern as `conduit/` and `headroom/`. The crate
names are unchanged: they are the component's own names and external consumers import them by
those names.

The consumer re-pin needs a telos semver tag that contains this step (the owner's rule for public
repos is a tag, never a commit pin), and each consumer repo gets its own pull request. The standalone
`webfold-ai/agentvfs` repository is archived with a redirect only after every consumer has re-pinned,
and its deletion is an owner decision, not part of this step.

### Verification

Run on a remote build host with the same toolchain for the imported tree and for the standalone
repository at `90893f33`:

| scope | standalone repo | `telos/agentvfs` |
|---|---|---|
| `cargo test -p agentvfs` (default features) | 10 passed, 0 failed (6 unit + 4 disk_recovery) | 10 passed, 0 failed (same split) |
| `cargo test -p agentvfs --features native-history` | 14 passed, 0 failed (6 unit + 2 disk_recovery + 6 history) | 14 passed, 0 failed (same split) |
| `cargo check --workspace` | fails, 8 errors (`reqwest` is used in `resources.rs` under the github/lakehouse/ferrousgate features but is not a dependency) | fails identically, same 8 errors |
| `cargo metadata --no-deps` at the telos root | — | OK (the new `exclude` entry resolves) |

The full-workspace failure is pre-existing at `90893f33`; it is not caused by the move and is not
fixed here. The library scopes tested above are green and identical to the standalone repository.

### Lock and consumer record (measured 2026-12-18)

`agentvfs` is an excluded nested workspace, so it enters the root lock only if a root member depends on it.
The committed locks, read as text at `origin/main` `2bdb074f` and at the published tags:

| tree | `agentvfs` SourceId |
|---|---|
| root `Cargo.lock` at `v0.1.1` (tag commit `da069f1e`) | `git+https://github.com/webfold-ai/agentvfs?tag=v0.1.1#90893f33b49ee06abab1c6fc47264c4f57a19488` |
| root `Cargo.lock` at main `2bdb074f` | absent — `agentvfs` is in `Cargo.toml`'s `exclude` list and no root member depends on it |
| `agentvfs/Cargo.lock` at main | no `source` field on `agentvfs` or `agentvfs-cli`: they are path packages of the in-tree workspace |

Both published tags, `v0.1.0` and `v0.1.1`, point at the same commit `da069f1e`, which predates this import,
so neither tag tree contains `agentvfs/`. The tag locks that name the standalone repository are immutable
history: they are documented here, never rewritten, and neither tag is moved.

Consumers of the `agentvfs` package:

| repository | pin before | pin after |
|---|---|---|
| `webfold-ai/peregrine-agent-api`, `daemon/host/Cargo.toml` | `agentvfs = { git = "https://github.com/webfold-ai/agentvfs", rev = "9c52ece202a89a0ec3f2072cd78dae8b58f2dc7c", features = ["native-history"], optional = true }` | **pending**: `{ git = "https://github.com/webfold-ai/telos", package = "agentvfs", tag = "<next telos tag>" }`; no published telos tag contains `agentvfs/` yet |
| `webfold-ai/telos`, `telos-harness` | `agentvfs` at tag `v0.1.1` with the `agentvfs-history` feature | none — the feature was deleted in PR #11 |

The consumer re-pin needs a telos tag carrying this step, published by the caretaker's bump process at a
merged head (never by hand and never as a commit pin). Until then the Peregrine daemon keeps its standalone
rev, which no longer fetches.

Retirement: `gh api repos/webfold-ai/agentvfs` answers 404 on 2026-12-18 and the repository is not in the
organisation's repository listing, so there is nothing left to archive. It is not recreated and no private
history is published. Deletion of a repository remains an owner decision.
