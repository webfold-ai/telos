# PR #19: margin into telos: the whole workspace, with its history, building and tested

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-26T03:15:28Z
- Merged: 2026-11-26T03:15:32Z
- Closed: 2026-11-26T03:15:32Z
- URL: https://github.com/webfold-ai/telos/pull/19
- Head: yokoszn/margin-into-telos @ d83d31e5c61f469c868dde6707c80cbe6cd9fda2
- Base: main

## Body

Consolidates `margin` (the autonomous P&L operator on Circle Arc) from `webfold-ai/peregrine-agent` `crates/margin` into telos at `margin/`, as its own nested workspace excluded from the root workspace (`MIGRATION.md` step (b)).

**History is kept:** `git subtree add` of `git subtree split --prefix=crates/margin` (123 commits). **Merge this with a merge commit, not a squash.** The split misses the edits peregrine-agent made after the original import and four files from its history rewrite; two follow-up commits bring `margin/` byte for byte to peregrine-agent master `121a10e9` (all 306 files compared).

**It builds and passes inside telos:** `cargo test --manifest-path margin/Cargo.toml --workspace` — **222 passed, 0 failed, 3 ignored** (51 suites), on the build box. To get there: `telos-client` is now a path dependency; `kleis` comes from `iotadb`; `margin-events` keeps the kvlog error whole (`EventError::Kvlog`); and `telos-client::persist_receipt` became async over a `ReceiptStore` trait, so `margin-control-plane` gains `RoomReceiptStore`, an adapter over iotaDB's `RoomStore` (receipts still land in the same room). The adapter has 4 tests and two negative controls; the first ordering test did not discriminate and was rewritten before it counted.

**Not done:** `apps/marketing` and `apps/evidence-dashboard` (Node) were not built; the dashboard workflow was not run. `telos-runtime`'s `intent` binary does not compile on telos main (non-exhaustive match on `LaunchRoute::Orca`, `fleet_cmd.rs:625`); margin does not depend on it, and it is a separate fix.

The old copy in peregrine-agent is removed in a follow-up there once this merges.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
