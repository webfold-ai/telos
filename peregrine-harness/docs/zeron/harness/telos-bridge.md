# peregrine-telos-bridge — reference implementation (not in workspace build)

The Peregrine substrate's contract: **"agent says it's done" is not the same as "agent is allowed to mark it done."**

Before a `Done { status: Completed }` event reaches a consumer (the UI, a sync layer, a caretakerd evidence pipeline), it must pass through [`telos_client::TelosEngine::gate`].

This directory holds the reference implementation of that gate as a stream wrapper. The code in `telos-bridge-src/lib.rs`:

- Takes any `BoxStream<'static, Result<AgentEvent, E>>` (the shape `peregrine-agent-harness`'s `AcpHarness::run` returns)
- For each `Done { status: Completed }`, calls `telos.gate(agent, &ActionProposal::zero_cost(...))`
- If the gate returns `allowed: true`: forwards the original `Done(Completed)` preceded by a `TeloGateVerdict { allowed: true }` event
- If the gate returns `allowed: false`: downgrades to `Done(Errored)` with the gate's reason as the `error` field, preceded by `TeloGateVerdict { allowed: false, reason }`
- All other events pass through unchanged

## Why it's reference-only (not in workspace)

This crate is not in `peregrine-coding-agent`'s workspace `members` because:

1. `telos-client` depends on `modelfold` (via `transport`), which has an upstream missing-file (`src/sparse_fft.rs`) — modelfold's git checkout doesn't include the file `lib.rs` declares as `pub mod sparse_fft;`
2. The fix (a modelfold upstream patch) is out of scope for this arc

When that upstream issue is resolved, adding the crate is mechanical:

```toml
# Cargo.toml (workspace.dependencies)
telos-client = { path = "../telos/telos-client" }

# Cargo.toml (workspace members)
"crates/peregrine-telos-bridge",

# crates/peregrine-telos-bridge/Cargo.toml
[dependencies]
telos-client.workspace = true
peregrine-proto.workspace = true
futures.workspace = true
async-stream.workspace = true
```

The `AgentEvent::TeloGateVerdict` variant is already added to `crates/peregrine/crates/proto/src/agent.rs` (commit XXX), so the wire shape is in place; this crate just consumes it.

## Standalone test path

Once modelfold's `sparse_fft` issue is fixed, the reference implementation builds standalone (a single `cargo test` from inside this directory after wiring workspace deps).

The 6 unit tests cover:
- `text_passes_through_unchanged` — non-Done events are forwarded untouched
- `completed_emits_verdict_then_completed_with_default_rules` — default rulesets permit `ActionProposal::zero_cost(...)` so the original `Completed` flows through
- `interrupted_passes_through_without_verdict` — Interrupted/Errored are the agent's own admission, no gate needed
- `errored_passes_through_without_verdict` — same
- `multiple_completions_each_gated` — every turn's `Completed` is gated independently
- `stream_error_passes_through` — harness errors aren't swallowed by the gate

## Telos gate semantics

`telos::gate(agent, &proposal)` runs four layers:
1. **Cedar** — policy decision (allow/deny based on `capability`, `purpose`, `evidence_ids`)
2. **ZEN (JDM)** — spend bands / budget checks
3. **P&L gate** — money-domain rules (always runs, generic Rust)
4. **Integrity** — evidence-verified, non-superseded, honest about enforced vs stored

For Peregrine's coding-agent use, `with_default_rulesets()` returns a `permit-by-default` engine: zero-cost proposals always pass, money fields are irrelevant. Multi-tenant deployment flips this to per-tenant rules.
