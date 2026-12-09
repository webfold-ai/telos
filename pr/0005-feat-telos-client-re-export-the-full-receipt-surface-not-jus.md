# PR #5: feat(telos-client): re-export the full receipt surface, not just the type

- Author: yokoszn
- State: closed (merged)
- Created: 2026-10-04T14:21:36Z
- Merged: 2026-10-10T05:45:16Z
- Closed: 2026-10-10T05:45:16Z
- URL: https://github.com/webfold-ai/telos/pull/5
- Head: feat/telos-client-receipt-surface @ 50d00fa31eeaa5dd5b936970e2e0638894a557a9
- Base: yokoszn/agent-observability-stack

## Body

## What

`telos-client` re-exported `DecisionReceipt` and nothing else from `telos-receipt`, even though `telos-receipt` already exports seven items. Now it re-exports all of them:

```rust
pub use telos_receipt::{
    canonical_hash_of, serialize_canonical, CedarDecisionView,
    DecisionReceipt as TelosDecisionReceipt, ExternalVerification, Forecast, ToolInvoked,
};
```

A caller needing `canonical_hash_of` or `serialize_canonical` had no nameable path through the facade.

## Why this exists

That gap is why `margin/apps/control-plane/src/receipt.rs` carries a **byte-identical local copy** of these seven items — its only diff is its doc comment. It is a copy forced by a missing re-export, not a deliberate abstraction.

This PR is the **enabling half only**. Deleting margin's copy also needs margin's pinned telos rev bumped, which is separate work and deliberately not done here.

Purely additive — `DecisionReceipt as TelosDecisionReceipt` keeps its exact name and meaning.

## What is deliberately NOT in this PR

`margin/services/solvent/src/receipt.rs` is **not** one of these and must not be swept up in the cleanup. It is arm-A's variant:

- camelCase, not snake_case
- SHA-256, not keccak256
- a typed `StateObserved`
- explicit nulls for the fields arm A cannot produce

Different shape against the same schema — a genuine second implementation, not a duplicate. Treating it as one would delete real behaviour.

## Testing

```
cargo test -p telos-receipt -p telos-client -p telos-policy
→ 26 green (22 + 2 + 2), EXIT=0
```

This only became runnable after `sangsec`'s `hashtrinity` path was corrected — that one-line bug (`.../hashtrinity/hashtrinity`, a directory that does not exist) was on telos's own resolution path and blocked the suite with `EXIT=101`.

CI is billing-blocked on this repo and was not waited on.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
