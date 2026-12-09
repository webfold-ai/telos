# PR #13: feat(telos): fuse the intent core into telos — one core, both halves

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-19T14:05:53Z
- Merged: 2026-11-20T10:14:33Z
- Closed: 2026-11-20T10:14:33Z
- URL: https://github.com/webfold-ai/telos/pull/13
- Head: yokoszn/telos-fused-core @ 59f6a98d33cb5c634699a622951f62097b919651
- Base: main

## Body

Step (a) of the owner-fixed target shape: **telos is ONE fused core**.

`telos-core` and `intent-core` do not survive as two cores. The intent core
(`intent-core`, `intent-pure-core`, `intent-agent`, `intent-runtime`) moves out
of peregrine-agent's retired `crates/intent` nested workspace and into telos,
fused with telos's receipt/signature/proof half.

## What moves

| old path | new path |
|---|---|
| `peregrine-agent:crates/intent/crates/intent-core` | `telos:telos-core` |
| `peregrine-agent:crates/intent/crates/intent-pure-core` | `telos:telos-pure-core` |
| `peregrine-agent:crates/intent/crates/intent-agent` | `telos:telos-agent` |
| `peregrine-agent:crates/intent/crates/intent-runtime` | `telos:telos-runtime` |
| `peregrine-agent:crates/intent/crates/intent-agent/vendor/agent_loop` | `telos:telos-agent/vendor/agent_loop` |
| `crates/intent/domains/` (fixtures), `crates/intent/rates/` (rate tables), `crates/intent/docs/` (the law, incl. `TRUST.md`), `crates/intent/proof/` (the Lean corpus) | `telos:domains/`, `telos:rates/`, `telos:docs/`, `telos:proof/` |

Full table, including the overlap resolution: **`MIGRATION.md`** in this branch.

**`intent-agent` comes with `intent-runtime`** (105 references into it). Leaving
it behind would make telos depend on peregrine-agent while peregrine-agent
depends on telos — a mutual git-dependency cycle cargo cannot resolve.

## The overlap, resolved

`intent-core::payloads::FleetReceiptEvent` recorded a returned task's receipt as
a **path plus free-text prose** — nothing could check it and no policy could
evaluate it. The fused core keeps intent's trial/attempt model and telos's
receipt half, and the receipt row now carries **telos's content address** (the
artifact integrity column) next to the path:

```rust
pub struct FleetReceiptEvent {
    pub receipt: Option<String>,    // path — provenance
    pub integrity: Option<String>,  // the artifact integrity column (new)
    pub detail: String,
}
```

The digest is telos's own (`telos_receipt::content_address`), never a second
hash implementation. A receipt whose body cannot be read gets **no** address:
the address of unreadable bytes is not a claim anyone can check.

## The source did not build — what the move had to repair

`crates/intent` was a nested workspace no CI ran, and it had rotted:

| what | what it was | what it is now |
|---|---|---|
| the memoryfold dependency | `git = "https://github.com/Ptyktos/memoryfold"` — that repository is **gone**, and its manifest pinned `path = "../modelfold"` / `"../guardfold"` / `"../aim-core"`, which cannot resolve from a git dependency, so the crate could not resolve at all | `git = "https://github.com/webfold-ai/iotadb"`, `package = "memoryfold"` — memoryfold now lives inside the one store repo. Same five taxonomy types. The fresh resolve carries **no hashtrinity** (`cargo tree -i hashtrinity` is empty) |
| a duplicated re-export | `telos-runtime/src/fleet.rs` re-exported `fold::{check, fold, Cause, Finding, LeaseHold, Verdict}` **twice** — six `E0252` errors, the crate did not compile | one re-export |
| the receipt number type | `CanonicalF64` read its number through `deserialize_any`; serde_json's `arbitrary_precision` feature — **on** because zen-engine turns it on for `telos-policy` — hands `deserialize_any` a private one-entry map instead of a number, so the receipt stopped round-tripping the moment the core shared a workspace with the policy engine | deserialised through serde_json's own `Value`, which understands that representation. The contract (a float number **or** a canonical bit-hex string) holds in both feature settings |
| the wake test's clock | the test wrote a file twice and compared mtimes; on any filesystem whose clock ticks coarsely both writes share one mtime, so it measured the filesystem, not the code | the test sets the mtime explicitly on both sides |
| the session id's epoch window | the window was measured **after** the open, but the open connects the configured MCP servers (seconds on a loaded host), so the id was blamed for the connect's duration | the window is anchored at the **call**, which is when the id is minted |

## Negative control

`orchestrate::receipt::tests::receipt_contract_fields_round_trip` is the control
for the fusion: put `deserialize_any` back in `CanonicalF64`'s `Deserialize` and
it goes **red** (`invalid type: map, expected a float number or canonical
bit-hex string`) — that is exactly how this defect was found. The new
`telos-core::receipt` module carries four more: the integrity column is telos's
content address byte for byte, same bytes give the same address, one flipped
byte moves it, and an unreadable body has no address.

## Build command that passed

```
cargo test --workspace -- --skip intent_launch
```

| | passed | failed | ignored | binaries |
|---|---|---|---|---|
| **BASELINE** — `telos` main `0c606b1`, same box, same toolchain (rustc 1.96.1), same target dir | **55** | 0 | 1 | 9 |
| **AFTER** — this branch | **1379** | 0 | 7 | 87 |

The three `--skip intent_launch` tests are `telos-runtime/tests/inbound_mcp/launch_tests.rs`:
they need **64 GiB of free disk** (`LAUNCH_MIN_FREE_DISK_BYTES`, a deliberate
safety floor). This box has 14 GiB free and had 48 GiB at session start, so
they cannot run here — a disk precondition, not a code defect. Without the skip
the run is **1294 passed / 3 failed / 4 ignored**, and the three are exactly
those.

## Not in this step

`intent-cli`, `intent-tui`, `intent-harness` stay in peregrine-agent (step (b));
the caretaker engine crates (step (c)); conduit's context-assembly half
(step (d)); the archive pointers for the two retired repositories (step (e)).

Operately: project `telos-one-fused-core-N4nGloYq7wq5wrS5bz9UO`, task
`a-intent-core-intent-pure-7tnvSlsYPsL86O0SCrDxK`.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
