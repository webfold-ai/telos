# PR #52: Wire task-keyed PR and experiment completion lifecycle

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T13:12:39Z
- Merged: 2026-11-30T02:58:07Z
- Closed: 2026-11-30T02:58:07Z
- URL: https://github.com/webfold-ai/telos/pull/52
- Head: yokoszn/operately-close-loop @ d802fe2bc2f6ff2fd3ea89c6c08c767028ed4d5a
- Base: main

## Body

## Task
reconcile-closed-pull-and-GVer9eLuEoa1dSSTz7DRmQ — Orca 70.

## Change
Use the existing (task, repo) identity for a durable completion sidecar. Normal phase handling (CLI and MCP) and successful verification call the existing conduit tracker adapter; `completion reconcile/backfill` invokes the same path. Bind once/amend explicitly with identity checking, never approve each event. Missing adapter on a bound key fails with completion outstanding.

Companion tracker adapter: https://github.com/webfold-ai/conduit/pull/51. That implements current GitHub/default ancestry/multiple-PR/check gates, trusted numeric experiment/deployed acceptance artifacts including run-only tasks, fsynced intent/readback receipt, remote marker crash recovery and human overrides. No engine/runtime/auth/compliance/model changes.

## Verification
House caretaker Crane/Nix 1.99 devShell under the shared admitted build slot, jobs=1. Targeted projection of unchanged telos-hook/telos-harness/telos-window sources: 78 existing+new unit/integration tests passed, plus 1 normal-lifecycle integration test passed (phase, successful verify, explicit replay all invoked the same adapter with bound identity). Clippy passes with three Rust-1.99 baseline lint categories allowed in untouched harness code; initial strict invocation correctly reported those 8 pre-existing findings. Conduit leaf final: 50 tests and strict all-target clippy passed, including actual outbox/driver suites and the live-discovered space-task/JSON-scalar wire regression.

Live authorized-task phase returned open_follow_up from current GitHub PR #52/default SHA e26a9d54b2b156f8d8b58867598e0f9d00c7bec1; same-key backfill returned duplicate with identical In progress task readback. Independent comment readback: 2 distinct decisions (main advanced), maximum 1 note per decision. Full evidence: docs/HARNESS-COMPLETION-EVIDENCE.md. Continuous production installation is outstanding: no daemon/installed hook replacement or bot webhook connector is claimed. See docs/HARNESS-KEYED.md for exact actual ingress, auth and operator installation.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
