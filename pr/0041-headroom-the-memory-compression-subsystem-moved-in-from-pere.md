# PR #41: headroom: the memory/compression subsystem, moved in from peregrine-agent (and the five ways it was broken)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T02:21:27Z
- Merged: 2026-11-29T02:32:40Z
- Closed: 2026-11-29T02:32:40Z
- URL: https://github.com/webfold-ai/telos/pull/41
- Head: yokoszn/headroom-into-telos @ b24dfbcbd75f7c7ae8d8138cd765d5f454536a1a
- Base: main

## Body

## What

Move `headroom/` — the memory/compression subsystem — from `webfold-ai/peregrine-agent` into this repository, at `headroom/`.

`headroom-core` (the compression transform traits, the relevance/BM25 face, the CCR stores), `headroom-simulators` (configurable local provider simulators) and `headroom-py` (the pyo3 extension module) now live next to the governance plane that gates the agent's claims.

## Why

The agent's memory substrate and the plane that decides whether a claim becomes a marked-done event were in two repositories, and the memory half **did not build in either**. This move is what made the repairs visible enough to do: `MIGRATION.md` step (c) records all five.

## What the move had to repair (the source did not build)

| what | at `peregrine-agent` master `95f5940c` | now |
|---|---|---|
| four `[patch]` sections | `modelfold` (two URL keys), `guardfold`, `verdict` → sibling checkouts `../../modelfold`, `../../guardfold`, `../../verdict/verdict` that **do not exist on any machine**; cargo refused the workspace outright: `patch location '…/verdict/verdict' does not contain packages matching 'verdict'` | deleted — each of those crates is fetched from its published source by the dependency that asks for it (modelfold pulls `webfold-ai/guardfold` at a pinned revision), so the patches were dead weight for URLs nothing requests |
| `memoryfold` | a path-dep to `../../memoryfold`, and the code used it as a **separate crate** — a repository that is gone | memoryfold now lives inside the one store repo as `iotadb::memory`; the dependency is dropped and the ten call sites in three files become `use iotadb::memory::{…}` |
| `modelfold` | path-dep to `../../modelfold` | `git = "https://github.com/webfold-ai/modelfold", rev = "6f07ff837d6c"` — the revision `headroom-core` already used |
| the hashers | `md-5` and `sha2` declared but **never imported** → `Md5::new()` / `Sha256::new()` did not resolve in five files; `wirefold::crypto::sha256`/`md5` take `&[u8]` now, while two call sites passed `content.as_bytes().as_bytes()` and one passed `canonical.as_bytes()` on a `Vec<u8>` | imports present, one call each, with the right type |
| `InMemoryCcrStore` | referenced by two tests in `headroom-py` and by `RUST_DEV.md`, but **no such type exists** in headroom-core | the tests use `MemoryfoldCcrStore::new()` — the in-memory store that does exist — and the doc names it |

## Where it sits

`headroom/` keeps its own `[workspace]` table and its own `Cargo.lock`, and the telos workspace **excludes** it — the same pattern `telos-gate-core` and the two vendored trees already use. `headroom-py` is a pyo3 extension module that must be built with maturin; keeping it out of the telos workspace keeps that out of everyone's dependency graph.

Fusing headroom's crates into the telos workspace, the way step (b) fused margin's, is **available and not done here**: it would merge the two lock files and put `headroom-core` behind telos's build for everyone. That is a build-topology decision, not a move, and it is not implied by moving the directory.

## Testing

On the build box (`box-run`), in this tree:

| gate | result |
|---|---|
| `cargo check --manifest-path headroom/Cargo.toml --workspace --all-targets` | **exit 0** |
| `cargo test --manifest-path headroom/Cargo.toml --workspace` | **1026 passed, 0 failed, 3 ignored** — 18 binaries: headroom-core's unit tests + 13 integration suites, headroom-simulators' lib and bin, doc tests |
| `cargo test --manifest-path headroom/Cargo.toml -p headroom-py` | **exit 0** (that crate sets `test = false` on purpose — its tests run on the Python side via maturin) |
| `cargo metadata` for the telos workspace, with `headroom/` excluded | **exit 0** |

Not run: the telos workspace's own test suite. This PR adds an excluded directory and changes nothing in telos's members; `cargo metadata` for the workspace resolves (exit 0).

## Not done

- The crate names (`headroom-core`, `headroom-simulators`, `headroom-py`) are unchanged: they are the component's own names and the files in `headroom/` refer to each other by them. The *repository* naming around them — `Ptyktos/…`, `ptyktos-coding-agent`, `memoryfold` — is recorded where it still exists rather than rewritten, so a reader can tell what moved from what was renamed.
- `headroom/README.md` and `RUST_DEV.md` still describe the old layout in places. Only the statements that named a type that does not exist were corrected.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
