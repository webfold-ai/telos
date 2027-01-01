# Telos memory worker

This is an opt-in native consumer. Build with `cargo build --release --manifest-path telos-memory-worker/Cargo.toml` in a checkout with access to the pinned repositories. Run `telos-memory-worker PRIVATE_SESSION_DIRECTORY` under the operator's identity. The nested workspace keeps the pre-release Wirefold revision out of the agent workspace. Generate and review the worker lockfile before shipping.

## Authority and ownership

Use a private directory per workspace and session. The operator must control every file and the loopback listener. The worker owns the existing verified `events.jsonl` exclusively. Hand off ownership before starting the agent again. The lock excludes a second worker. The agent does not take this lock. Provision the authorized append-only `memory.jsonl` with complete newline-terminated Telos MemoryStore rows. Never rotate or replace either log under the running worker. Reserve `memory.index`, `subscription.lock` and `dependencies.drisl` for this process.

Atomically replace `grant.json` to change the set of active recall event sequence numbers. This file is supplied by trusted host policy and must never be writable by the agent. An example grant follows.

```json
{"workspace":"w","session":"s","address":"127.0.0.1:7890","scopes":["session:s"],"recalls":[]}
```

The worker reads the grant on delivery. Each authorized sequence must point to a MemoryUse in this session with available history. Keep recalls empty while bootstrapping prior rows. Use a fresh isolated state directory for a new scope. Revoking a grant prevents new deliveries. It does not retract an existing inbox claim.

## Delivery and recovery

The private iotaDB table is `agent-updates`. Publish the stream from `MemoryDependencies::memory_stream()`, use the memory ID as delivery ID and send the zero-based row ordinal as decimal text after the authoritative append. Start from ordinal zero. A delivery must match the next validated row. The worker updates the derived index and writes idempotent inbox claims before syncing the new checkpoint and its directory. One projection is limited to 4,096 subscriptions and a 4 MB checkpoint. The native codec verifies the root and contextual pins in process. Startup still reads the source prefix to verify it.

Stop on any error. Preserve the authoritative logs. A new recipe or damaged checkpoint requires replay from the beginning with a fresh derived index and checkpoint, retained feed history and the original verified event log. Prior claims remain deduplicated. Do not silently skip a missing revision or reuse state between sessions.
