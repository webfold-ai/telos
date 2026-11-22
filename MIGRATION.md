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
