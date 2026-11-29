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
| Compaction threshold | `telos-window::compaction_threshold` | The loop and hook supply their own policies to the shared integer formula. This is not the content transformation algorithm. |
| Context lexical relevance | `iotadb::memory` | The context BM25 adapter already delegates scoring to `MemoryStore` and `FusionModel`. Matched terms, long-token bonus, normalization and input ordering remain caller contracts. |
| Context original-content retrieval | `iotadb::memory::MemoryStore` | The context CCR adapter keys records by source hash and makes repeated puts idempotent. Its `open` currently creates a process-local store; this is not a durable-store guarantee. |
| Constructed operations trace runner | `margin/scripts/dogfood/dogfood_runner.py` | The old executable path imports and invokes the same script, replacing an identical second copy. This is a simulation fixture, not a second production ledger or a claim of Rust/Python parity. |

## Unique behavior retained

The operations ledger enforces double-entry balance, realized/committed/forecast separation, evidence,
external settlement references, compensating entries, reserves and idempotent appends. It is not the receipt
store. The planner constructs admissible actions; settlement and evidence adapters perform their respective
port contracts; the supervisor, event feed, attribution, diligence and research components compose those
contracts. The per-tool weekly spend aggregator is distinct from per-action policy admission.

The Solvent receipt remains a distinct legacy wire contract: camelCase, nullable policy fields, SHA-256 of
its serialized receipt (including the initially empty hash field), and a bare 64-character digest. The canonical
policy receipt uses snake_case, required policy evidence and keccak256 excluding its hash field with an `0x`
prefix. They are not interchangeable. Routing the former into canonical persistence would need an explicit
adapter with genuine policy evidence; renaming fields or relabeling the existing hash cannot supply it.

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
schema file has moved to a canonical crate. A `$id` is a wire identity, not a product title or permission to fetch
a URL. The existing narrowly scoped identifier exceptions are retained at the files' current paths.
`tests/test_schema_registry.py` resolves all four schemas from an offline registry, checks constructed valid
records and rejects incompatible money, policy, hash and idempotency representations. Unknown resources fail
without network retrieval. It does not claim a new URL alias or a version migration.

The source inventory covers all tracked manifests and Rust, Python, script, configuration and documentation
references, including components outside `telos-*` directories. It is not evidence that external consumers do
not exist. Cargo resolution, feature closure and affected consumer tests are separate gates. Root and nested
Cargo locks are currently ignored and untracked; an ignored local lock is not delivered verification.
