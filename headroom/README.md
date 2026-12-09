# Telos context components

This directory contains Telos's context compression, relevance and original-content retrieval components.
It is not a separate product. The Rust port derives from
[headroomlabs-ai/headroom](https://github.com/headroomlabs-ai/headroom), Copyright 2025 Headroom Contributors,
under Apache-2.0. The upstream grant and notice remain in [LICENSE](LICENSE); source attribution and external
Python import identities are retained. See [component contracts](../docs/COMPONENTS.md).

## Internal interfaces

- `crates/headroom-core` contains the transform library and its relevance, tokenization and retrieval adapters.
- `crates/headroom-py` exposes those implementations through the existing `headroom._core` Python interface.
- `crates/headroom-simulators` provides constructed local provider fixtures for offline tests.

These crate names and the Python import path remain compatibility interfaces. They do not designate another
product, and the bindings do not contain another copy of the transform algorithms. This directory retains an
independent Cargo workspace for the Python extension's feature/linking requirements; it is excluded from the
Telos root workspace.

## Shared mechanisms and retained contracts

Lexical relevance already calls `iotadb::memory::{MemoryStore, FusionModel}`. The local adapter preserves
matched terms, long-token normalization and input order. CCR retrieval also uses `iotadb::memory::MemoryStore`,
with source-hash keys and idempotent insertion. Its current `open` constructor creates an in-process store;
the unused path argument does not prove persistence across restart.

The unique transform layer preserves live-zone boundaries, unchanged prefix bytes, structured content,
protected tags, tokenization choices and retrieval of offloaded originals. Those contracts cannot be replaced
by Telos's compaction threshold formula or a model embedding merely because all operate on context. The
feature-gated decision tier consumes canonical Autofold's named labeller. It requires an explicit policy for
every actual training label, passes through valid model confidence and defers to the existing rule tier on
Deopt or unusable predictions. See [the named contract](crates/headroom-core/src/signals/README.md).
The source is under verification; feature-enabled Rust and binding consumer tests remain required.

## Verification

Run package-scoped tests only after compiler admission, including the core's CCR roundtrips, live-zone and
content-transform cases, followed by the actual Python binding consumer. Preserve the binding's extension
linking requirements; a core-only test does not prove Python packaging. Existing fixtures and all required
attribution are retained. Dependency resolution, advisory/licence gates and public fetchability remain
separate from source deduplication.
