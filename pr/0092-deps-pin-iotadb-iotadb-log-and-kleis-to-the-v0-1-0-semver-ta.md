# PR #92: deps: pin iotadb, iotadb-log and kleis to the v0.1.0 semver tag (dead revs blocked the whole workspace)

- Author: yokoszn
- State: closed
- Created: 2026-12-09T03:32:31Z
- Merged: -
- Closed: 2026-12-09T03:52:42Z
- URL: https://github.com/webfold-ai/telos/pull/92
- Head: yokoszn/iotadb-semver-pin @ 9c71b683256a6ce5e80af74d1667fcf6decfeddb
- Base: main

## Body

## What
Every git dependency on `webfold-ai/iotadb` in this workspace named a rev from the repository's **pre-republication history**: `d3b8214895e5` (telos-harness, telos-core), `8673b6218749` (conduit ×3), or an unpinned default that resolved to `036fc9b2` (margin ×2, headroom ×2). iotadb was republished with a rewritten history (item 59), so none of those revs exist at the public repo — `cargo metadata` fails at `failed to get iotadb/kleis` before any test compiles. **The whole telos workspace has been unresolvable since the publication**, which blocked every telos gate including R-X (#91).

**Owner ruling 2026-12-09: public repositories are consumed by semver tag, never commit pin.**

## Change
11 entries across 9 files → `tag = "v0.1.0"` (iotadb's v0.1.0 = `7017817ded9c`, carries the `iotadb` package):

| crate | dep | before | after |
|---|---|---|---|
| telos-harness | iotadb-log | rev d3b82148 | tag v0.1.0 |
| telos-core | iotadb-log | rev d3b82148 | tag v0.1.0 |
| conduit, conduit/completion, conduit/taskq/taskq | iotadb-log / kleis | rev 8673b621 | tag v0.1.0 |
| margin/apps/control-plane | iotadb, kleis | unpinned → 036fc9b2 | tag v0.1.0 |
| margin/services/events | kleis | unpinned → 036fc9b2 | tag v0.1.0 |
| headroom, headroom/crates/headroom-core | iotadb | unpinned | tag v0.1.0 |

## One dependency
`telos-harness` also pins **agentvfs** (`rev 9c52ece2`, feature `native-history`), and agentvfs's own `crates/agentvfs/Cargo.toml:25` pins iotadb by a third dead rev `4a96b3a0`. A separate one-line PR (agentvfs, same ruling) changes it to the same tag. **Until that lands, this PR alone still fails to resolve through telos-harness** — the two merge together.

## What the coordinator runs on the box (ssh -A a user (name removed) build box)
```sh
cd <checkout> && git fetch origin yokoszn/iotadb-semver-pin && git switch yokoszn/iotadb-semver-pin
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
cargo metadata --format-version 1 >/dev/null && echo RESOLVES      # was rc=101
cargo tree -p telos-harness -i iotadb-log | head -3                 # one v0.1.0 source
cargo test -p telos-harness -p telos-hook                            # the R-X gate unblocks on this
find target -mindepth 1 -delete && rmdir target
```
Cargo.lock is not committed here; the coordinator's `cargo metadata` regenerates the git-source rows and the lock is folded in a follow-up commit before merge.

## Authorship
AI-assisted, by an agent (Hubert lane). No DCO sign-off per CONTRIBUTING.md; the human takes responsibility for their agents. Orca item 55 (publish telos/peregrine standalone) and item 308 (R-X gate).

## Reviews (0)

## Review comments (0)

## Issue comments (1)

### yokoszn - 2026-12-09T03:52:41Z

Superseded by the semver-pins + agentvfs-bump PR on top of #93 (one writer on the telos bump, per item 308).
