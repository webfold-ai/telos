# PR #4: fix(telos-client): re-export Decision as TelosDecision

- Author: yokoszn
- State: closed (merged)
- Created: 2026-10-03T05:40:37Z
- Merged: 2026-10-10T05:45:05Z
- Closed: 2026-10-10T05:45:05Z
- URL: https://github.com/webfold-ai/telos/pull/4
- Head: fix/telos-client-decision-reexport @ a99d8590f98189304ebf75ee25cb65a3ec047165
- Base: yokoszn/agent-observability-stack

## Body

## What

One line. `telos-client` re-exported four items from `telos_policy` — `ActionProposal`, `AgentContext`, `Capability`, `Dec` — but **not `Decision`**, which is the type `TelosEngine::gate()` actually returns. Consumers had no nameable path to the gate's result type through the facade.

```diff
 pub use telos_policy::{
     ActionProposal as TelosActionProposal, AgentContext as TelosAgentContext,
-    Capability as TelosCapability, Dec as TelosDec,
+    Capability as TelosCapability, Dec as TelosDec, Decision as TelosDecision,
 };
```

## Why not rename the consumer instead

The obvious-looking fix is to change `ptyktos-telos-bridge` from `TelosDecision` to `TelosDec`. **That does not compile.** `Dec` is the Decimal money wrapper (`rust_decimal::Decimal`, strict `-?\d+\.\d{2,18}` parsing, `to_canonical_string()`). The bridge reads `decision.allowed`, `.layer`, `.reason`, `.policy_versions` — none of which exist on `Dec`. The bridge's code is correct; the facade was missing the export.

## Impact

Two **path-dep** consumers were blocked and now compile:

- `Ptyktos/ptyktos-telos-bridge` — `src/lib.rs:45` imports `telos_client::TelosDecision`, used at `:109`. Was E0432 `no TelosDecision in the root`.
- `Ptyktos/ptyktos-api` — depends on telos-client by path for the same reason.

Path-dep consumers pick this up immediately, no rev bump needed.

Purely additive: no existing import changes meaning.

## Testing

- `cargo check --workspace` (telos) — green
- `cargo check` (ptyktos-telos-bridge) — E0432 → compiles clean

CI is billing-blocked on this repo and was not waited on. The two commands above are the verification.

## Not in this PR

The git-rev consumers (`ai-gateway` @ `33a8aea`, `conduit` @ `33a8aea`, `syndesi` @ `f518d47`, `margin` @ `d0e72da`) pin telos-client and will not see this until they bump. Rev-pin consolidation is a separate branch/PR, and `margin-w1-events` has live orchestration so it is explicitly excluded.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
