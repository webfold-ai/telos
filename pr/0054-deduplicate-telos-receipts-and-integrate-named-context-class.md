# PR #54: Deduplicate Telos receipts and integrate named context classification

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T13:30:29Z
- Merged: 2026-11-30T02:58:22Z
- Closed: 2026-11-30T02:58:22Z
- URL: https://github.com/webfold-ai/telos/pull/54
- Head: fix/telos-canonical-dedup-task09348 @ 2d5ab75453781910aa7fc72c769d825106f881ec
- Base: main

## Body

## What

Wanted work, owned by item73. **Draft: Rust consumer verification, canonical dependency-source repair and reproducible lock delivery remain blocked.**

Frozen source head: `2d5ab75453781910aa7fc72c769d825106f881ec`; integrated main: `e26a9d54b2b156f8d8b58867598e0f9d00c7bec1`.

The control plane uses `telos-receipt` directly instead of a duplicate receipt implementation and a JSON conversion bridge. The duplicated constructed trace-runner script delegates to its canonical implementation. These changes preserve policy admission, append/replay ordering, receipt hashing and best-effort persistence.

The optional context importance tier now consumes canonical Autofold `9fe9e7e9b88f9eb2bc5de08a7aa4b50fd2eb5bd2`. It accepts a named `Labeller` compiled by the actual training `Rubric`, requires an explicit category/priority policy for every trained name, validates the predicted name/index pair, and uses the model's finite in-range probability as confidence. Deopt, unusable predictions and below-floor probabilities preserve the existing rule fallback. Markdown retains the existing text-only context boundary.

This is a semantic API correction: the previously broken raw-unit/Admit-style constructor is replaced by a checked named-labeller constructor. A bare numeric artifact cannot establish its class meanings and is not relabeled. No class ordinal, constant confidence, duplicate trainer, guard or AUTO engine is introduced. Default ML features remain enabled as before; the AUTO feature is forwarded by the actual Python consumer. Ten Rust cases cover the named contract, confidence/configuration rejection, fallback and the actual search-compressor consumer.

Component metadata, the dashboard title and the research CLI description present Telos as the product. Package/binary/path identities and the existing Python keyword interface are retained. Headroom's actual upstream copyright/Apache grant is preserved, with accurate attribution; the fork repository metadata points to Telos. Unique ledger, settlement, evidence, compression and retrieval behavior remains in place.

The audit policies expose all informational categories, deny warnings and contain no advisory ignores. The context deny policy covers all features and no longer allows MPL. Future root/context lockfiles are made visible instead of ignored. The first generated lock proposal was captured at85be3cb and then removed from the deliverable tree in a forward commit because it still contained legacy source namespaces and unresolved compliance findings. Proposal bytes and hashes are retained as evidence; history was not rewritten. **There are no delivered root/context locks in this head.**

## Why

Named class semantics belong to the canonical model's training taxonomy. Autofold already exposes `Labeller::class_names` and `label`; no new accessor or other-repository edit was needed. The former adapter referenced nonexistent decision variants, implemented `detect` instead of the consumer's `score` trait method, and substituted constant confidence. The new adapter validates a total named policy and delegates real inference to the canonical implementation.

Distinct contracts are preserved: Solvent's camelCase/nullable-policy/SHA-256 receipt is not a canonical snake_case/required-policy/keccak256 receipt; room drawer IDs retain BLAKE3 identity. The four historical schema IDs and their existing exceptions, the isolated telos-verdict directory, lifecycle-owned hook files and upstream licence bytes are unchanged. Context transforms retain their byte-preserving live-zone and original-content retrieval behavior. There is no blind relocation of applications or context crates.

Worker handle: orca_session_id:16786aeb-7dd1-43a8-be3b-198d28ccff4c
Orca-registered terminal associated with this dispatch: structworker_ec2f0341-3eda-4528-b905-20b5c55e00ec
Dispatch: ctx_70b979298b43
Orca task: task_09348ab03536
Operately task: compliance-and-release-no-En4yIIq8jf9DnFqRGGrrP7
Owning item:73; this lane retains implementation and verification ownership.

## Testing

- **6 existing Python cases passed.** Their eight actual inputs still match the earlier source; the post-run correspondence evidence is retained and unchanged tests were not rerun for a new SHA. These results cover the schema registry and constructed trace runner, not AUTO inference or Rust consumers.
- **10 new Rust cases are written and UNRUN.** No Rust/CC/Nix build or remote runner was invoked. Rustfmt checks and diff whitespace checks pass; source parsing is not type/behavior verification. Default-ML, minimal-AUTO, actual search-consumer and Python extension feature gates remain queued under the compiler HOLD.
- Against retained proposal85be3cb, locked metadata succeeds for the root all-feature graph (745 packages/30 members), context all-feature graph (631/3), and context default graph (561/3). AUTO and its Python forwarding feature are present in the all-feature graph; the direct context classifier dependency is Autofold, not the old model AUTO copy. Final dependency/feature/target fingerprints match the resolved proposal after presentation-only metadata changes. These are proposal-graph results, not reproducible fresh-HEAD delivery.
- Metadata used Cargo1.96.1; the context toolchain file specifies1.95.0. No compiler compatibility or MSRV claim is made from metadata. The selected Autofold source/API and actual Apache grant were read at its exact revision.
- **Strict dependency gates fail.** The proposal root audit reports2 vulnerabilities/4 unmaintained warnings. Context reports0 vulnerabilities/3 unmaintained/18 unsound warnings. Both have ignore[] and no target/severity filtering, using RustSec DB3eebb903ba6c43f60c57dc0e15fa61eef06231d1. The source/lock-only audits are real failures, not clearance.
- Context deny also fails, including unlicensed transcode0.2 atf855e4217105863354f58c1d1c840685fff6e44b and MPL-only option-ext0.2. Source-approval and permitted-licence-policy diagnostics are recorded separately; no broad allowance was added to obtain green.
- Root vulnerability paths in all-target normal/build metadata include `telos-policy → zen-engine2.1.8 → reqsign0.20.9 → reqsign-azure-storage3.3.2 → rsa0.9.10` (RUSTSEC-2023-0071) and `telos-agent → memoryfold → aim-core → p2560.13.2 → elliptic-curve0.13.8 → crypto-bigint0.5.5` (RUSTSEC-2026-0387). No policy stack was dropped or advisory waived.
- The lock proposal contains32 root lines and6 context lines with legacy source namespace references. Those sources require actual maintained-revision/API repair before lock delivery; URL-only substitution is not a fix. The root/context proposals are retained outside the deliverable tree with exact digests. Strict graph repair and checked-in binary locks remain required before readiness.
- Initial tracked-source and supplemental consumer searches have limited/stale/rate-limited coverage. No absence of external/private/unindexed consumers or universal interface compatibility is claimed. Canonical schema identities, Solvent serialization/hash, the room adapter and upstream grant files were byte-compared against the frozen prior checkpoint.

No merge, publication, production change, history rewrite, helper agent, ignored-lock readiness claim or edits to other lanes' source are included. Evidence: `auto-named-contract/final-source-receipt.json`, `final-metadata-receipt.json`, `unfiltered-audit-receipt.json`, `lock-proposal-disposition.json` and the item73 continuation report in the owned task cache.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
