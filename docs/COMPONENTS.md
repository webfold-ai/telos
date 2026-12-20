# Telos component contracts

Telos is the product. The operations services and context transforms are internal components, not separate
products. Existing package, Python import, stored-room and event identities are compatibility boundaries;
changing their spelling does not remove an implementation duplicate.

## Canonical implementations

| Mechanism | Canonical home | Caller behavior |
|---|---|---|
| Cedar, ZEN and budget admission | `telos-policy` | The operations planner and control plane call this policy stack; neither authorizes by itself. |
| Decimal money | `telos-policy::Dec` | The operations ledger already re-exports the same type. There is no replacement decimal implementation to transplant. |
| Policy decision receipt and canonical keccak256 | `telos-receipt` | The control-plane receipt module now re-exports the canonical types and functions. Persistence receives that type directly, eliminating both the duplicate implementation and its JSON conversion bridge. |
| Receipt storage | `telos-receipt::ReceiptStore` | `RoomReceiptStore` is an adapter for the existing room backend. Its BLAKE3 drawer identifiers are not replaced with the store helper's SHA3 addresses. |
| Compaction threshold | `telos-window::Policy` | The loop and hook each construct one policy (ratio per-mille, reserved output, headroom) and read it through the shared `compaction_threshold` formula. This is not the content transformation algorithm. |
| Context lexical relevance | `iotadb::memory` | The context BM25 adapter already delegates scoring to `MemoryStore` and `FusionModel`. Matched terms, long-token bonus, normalization and input ordering remain caller contracts. |
| Context original-content retrieval | `iotadb::memory::MemoryStore` | The context CCR adapter keys records by source hash and makes repeated puts idempotent. Its `open` currently creates a process-local store; this is not a durable-store guarantee. |

## Unique behavior retained

The absorbed operations tree was removed with the deduplication (MIGRATION.md step (b), finished): its
policy gate, money type, receipt and work-order code already had their canonical Telos homes, and the
crates themselves had no caller outside the tree. What survives of that domain is the canonical contract
set — policy and spend bands in `telos-policy`, decision/economic receipts in `telos-receipt`, work orders
in `telos-workorder` — and the operation schemas' wire identities (below), not the removed services.

Context transforms retain live-zone boundaries, byte preservation outside the changed region, structured
diff/log/search handling, protected tags, token-backend selection and original-payload retrieval. These are not
equivalent to a threshold formula, a spectral embedding or a whole-message summarizer. The Python binding
and simulator call these implementations. Their existing import interfaces are retained; no second context
implementation is introduced or advertised. Upstream attribution is in `ATTRIBUTION.md` and `headroom/LICENSE`.

The optional importance tier now consumes Autofold's named `Labeller`, compiled by its `Rubric` from actual
labelled examples. A bare numeric `AutoUnit` artifact does not carry that taxonomy and is not accepted as a
named importance model. Every training class must have an explicit importance category and finite priority;
the trained name/index pair and finite in-range probability are checked before scoring. The model's probability
is the confidence, rounded only to the existing consumer trait's f32 representation. Deopt or an unusable
prediction has no opinion, allowing the existing keyword tier to answer. No second trainer, guard or classifier
is implemented here. The Python consumer forwards the feature; the real search-compressor consumer has
feature-enabled regression cases. Those Rust/build cases remain unrun under compiler HOLD.

## Schema identity and verification

The proposal, receipt, event and domain-pattern schemas keep their historical `$id` bytes, even where the
schema file has moved to a canonical crate (the domain-pattern schema now lives beside the receipt and
event schemas in `telos-receipt/schemas/`). A `$id` is a wire identity, not a product title or permission to fetch
a URL. The existing narrowly scoped identifier exceptions are retained at the files' current paths.
`tests/test_schema_registry.py` resolves all four schemas from an offline registry, checks constructed valid
records and rejects incompatible money, policy, hash and idempotency representations. Unknown resources fail
without network retrieval. It does not claim a new URL alias or a version migration.

The source inventory covers all tracked manifests and Rust, Python, script, configuration and documentation
references, including components outside `telos-*` directories. It is not evidence that external consumers do
not exist. Cargo resolution, feature closure and affected consumer tests are separate gates. Root and nested
Cargo locks are currently ignored and untracked; an ignored local lock is not delivered verification.
