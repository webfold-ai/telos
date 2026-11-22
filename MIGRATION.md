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
| the memoryfold dependency | `telos-agent/Cargo.toml` | `git = "https://github.com/Ptyktos/memoryfold"` — that repository is GONE, and its manifest pinned `path = "../modelfold"`, `path = "../guardfold"`, `path = "../aim-core"`, which cannot resolve from a git dependency, so the crate could not resolve at all | `git = "https://github.com/webfold-ai/iotadb"`, `package = "memoryfold"` — memoryfold now lives inside the one store repo, same five taxonomy types, one home. The fresh resolve carries **no hashtrinity** (`cargo tree -i hashtrinity` is empty) |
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
- `intent-context`, `intent-ingest`, `intent-harness-adapters/pi` — orphaned
  crates inside the tree (step (b) deletes it). Their home is an owner
  decision, recorded on the step (b) task.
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
- `proof/evaluation/src/lib.rs`: three `#[path]` includes repointed to telos
  (`telos-agent/src/conversation.rs`, `telos-core/src/selection/deployment.rs`,
  `telos-core/src/selection/hard_axis.rs`). Two still point at intent-cli, see
  owner decisions. With those two modules removed in a scratch copy, the three
  repointed modules `cargo check` clean.
- `telos-agent/vendor/agent_loop/legacy/bench/*.log`: six files copied in, above.

### Deleted from peregrine (no telos copy)

Peregrine's `crates/intent/` is deleted by this step (`wt-core-remove`). Everything
below either has a telos copy (the core, support trees) or has none. Recover
any of it from peregrine `455e5fff`, where `crates/intent/` was last changed by
`bfc7518d`.

| what | files | telos copy |
|---|---|---|
| `crates/intent-cli` (workspace member, the `intent` binary) | 109 | none |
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

1. **`proof/evaluation` cannot build in telos.** Two `#[path]` includes remain:
   `crates/intent-cli/src/evaluation/decision.rs` (88 lines) and
   `.../frame_admission.rs` (95 lines). Both are self-contained, using only the
   pure-core marker, and exist only in intent-cli, which this step deletes.
   Either port them (a second copy of production code, so an owner call) or
   retire the harness. `proof/evaluation/run.sh` (lines 45-46) and the Lean
   extraction files (`IntentEvaluation/Extract.lean`, `Proofs.lean`) cite the
   same two intent-cli paths, so the gate script fails the same way.
2. **`design/`, `scripts/`, `reviews/`, `artifacts/`, `runs/`** were not ported.
   The telos citations above make `design/` and `scripts/` the ones most likely
   to matter. Porting them is an owner call.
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
