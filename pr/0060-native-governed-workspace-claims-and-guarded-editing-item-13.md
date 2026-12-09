# PR #60: Native governed workspace claims and guarded editing (item 139)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-02T08:19:46Z
- Merged: 2026-12-02T09:20:18Z
- Closed: 2026-12-02T09:20:18Z
- URL: https://github.com/webfold-ai/telos/pull/60
- Head: yokoszn/telos-workspace-139 @ 1602d795642e1854a1b3c1a9391f2bc0ff7f3b48
- Base: main

## Body

## Delivery slice

Operately: `item-139-telos-native-and-HXFpvbmqVZEuoqUEdBe0fT`.

Native `telos-harness` feature `native-workspace`: durable tenant/repo task+agent read/write/dependency claims, FIFO queues, leases/heartbeat/release/expiry, automatic promotion, revision status/watch, native guarded reads/edits and interrupted-write recovery. One-request `telos-workspace` JSON adapter uses the same authority-holding writer, never wt/grit subprocesses. Lifecycle requests carry mount/ref/scope/actor/fence identity and serialized durable intent/result recovery through SnapshotBackend.

Grit-derived Rust tree-sitter indexing is attributed to RTK AI (Apache-2.0). Reused iotadb-log durability with a real replay/decide/fsync OS lock; no SQLite, alternate database or cloud SDK. Managed hook opt-in refuses unguarded mutation paths rather than mistaking preflight for a capability. Four dependency additions are optional to preserve the lightweight default harness.

## Final release gate at 1602d795642e1854a1b3c1a9391f2bc0ff7f3b48

`TMPDIR="$HOME/.cache/telos-workspace-139/tmp" TELOS_TEST_TMPDIR="$HOME/.cache/telos-workspace-139/tmp" cargo-slot test --locked -p telos-harness -p telos-hook --features telos-harness/agentvfs-history` **PASS:129 tests,0 failures**, including18 workspace and2 concrete AgentVFS tests, plus45 harness units+17 path+5 isolation+37 hook units+5 hook integrations;0 doctests. This final combined two-package supported-profile gate supersedes the interim component-only receipts/fixture failure below, not a whole-workspace/all-features claim.

## Historical evidence at core commit 1d7ea781bef2c2209c864e08b75f335d6cf510dc

- `cargo-slot test --locked -p telos-harness -p telos-hook --features telos-harness/native-workspace`: 45 harness units, 17 path cases, 5 isolation cases, 17 workspace cases, 37 hook units passed; then an existing completion fixture failed due host home-Git ancestry.
- After isolating that fixture with a synthetic local repository, `cargo-slot test --locked -p telos-hook --test completion_lifecycle --test harness_concurrency --test read_floor_cases`: 1+3+1 passed.
- 126 component tests passed; the first aggregate command is not misreported as successful. No production Git discovery semantics changed; explicit controlled no-repository coverage retained.
- Independent OS processes actually contend, the loser is durably queued/refused on edit, the winner writes, release occurs, then the loser writes successfully through the ordinary JSON interface. Restart/expiry, disjoint writes/shared reads, dependencies, torn tail and interrupted write before/after/unknown states covered.
- Synthetic fixtures only; own-cache TMPDIR; no production snapshots, credentials or deployment.

## Concrete AgentVFS follow-up at head 1602d795642e1854a1b3c1a9391f2bc0ff7f3b48

- Optional `agentvfs-history` feature: actual Cargo Git import of `agentvfs@9c52ece202a89a0ec3f2072cd78dae8b58f2dc7c`, native-history enabled/default features off; owner PR webfold-ai/agentvfs#13. Thirteen additional optional lock entries, notices updated.
- `cargo-slot test --locked -p telos-harness --features agentvfs-history --test native_receipt`: **2 passed**, real AgentVFS seal/fork/rewind + native expected-ref commit + deliberate response loss + **fresh OS-process** receipt recovery with no prepared bytes, real disk-backed snapshot reload, actor/tenant/mount/fence/stale-ref refusal. `NativeReceiptBackend::resume` cannot blindly re-apply uncertain bytes.
- `cargo-slot test --locked -p telos-harness --features agentvfs-history --test workspace`: **17 passed**. A subsequently added focused BOM/CRLF exact full-file replacement case passed (**1**,17 filtered): **18 unique workspace cases**, **129 unique component tests** across recorded component runs, not one aggregate all-workspace/all-feature pass.
- Raw strict all-target clippy is **not green**: 8 existing style errors in unchanged read_floor.rs; after allowing those categories, 1 existing non-octal permission literal in unchanged git_path_classification.rs. Those files match base exactly, not refactored here. Owned lib/bin/workspace/native_receipt target lint passed with `-D warnings -A clippy::unnecessary_map_or -A clippy::collapsible_if -A clippy::manual_contains`; this diagnostic is not misrepresented as strict all-target green.

## Limits and staged adoption

One selected live root/index per tenant/repo, Rust-only index, syntactic (not compiler-grade) dependency discovery, local single-owner lock domain (NOT distributed CAS), cursor polling rather than streaming. Multiple divergent-ref indexes, worker assignment beyond queue promotion, full session lifecycle, merge/conflict policy and host-checkout restore remain staged. Managed tenant/task/mount authentication belongs to the owning host; the standalone JSON adapter does not mint authority. Peregrine consumers adopt the published core revision separately; no end-to-end managed integration claim here.

Concrete native-history receipt/recovery conformance is delivered above; snapshot bytes and logical fork/rewind remain AgentVFS-owned, and the prepared-result receipt adapter is not a full fork/merge/rewind lifecycle executor. Host read-only/resource policy must never be bypassed through an underlying filesystem root. Current Peregrine master fef5e79 removed the TypeScript agent tree (382e49f7d); the older /wt source inventory is explicitly historical, not an active managed runtime claim. See `docs/NATIVE-WORKSPACE.md` for actual source trace, reuse decisions, contracts, default/opt-in scope and gaps. Sandbox defaults 29, shell execution 136 and deployment are untouched.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
