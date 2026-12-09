# PR #50: Licensing and standalone follow-up: real licence list, no hedges, standalone note, no built-in tracker URL

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T12:24:26Z
- Merged: 2026-11-29T12:26:05Z
- Closed: 2026-11-29T12:26:05Z
- URL: https://github.com/webfold-ai/telos/pull/50
- Head: publish/telos-licensing @ 4b36d79e2aec23eb9a949873a237c47037a0c434
- Base: main

## Body

Licensing and standalone follow-up to #49 (now merged; I re-ran its `telos-policy` tests at the frozen head `3911c21` on the build box before touching anything: all green; the GSM source is gone and its native replacement stays).

## What this changes
- `THIRD-PARTY-LICENSES.md`: the "UNVERIFIED" placeholder is replaced by a real list from the resolved graph (`cargo deny list -f tsv`, built on the box so the private git dependencies resolve): 677 entries. **Copyleft appears only as `OR` alternatives** (`r-efi` 5.3.0/6.0.0: `MIT OR Apache-2.0 OR LGPL-2.1-or-later`; `self_cell` 1.3.0: `Apache-2.0 OR GPL-2.0-only`); the permissive branch is used, no package is copyleft-only. The sibling `webfold-ai` crates in the graph are all Apache-2.0.
- `NOTICE`: the "unverified" and "owner to confirm" hedges removed (the legal-entity confirmation is the owner's, recorded in the publish checklist).
- `docs/STANDALONE.md`: what runs locally, what you configure, how it is checked, what is not standalone yet.
- `margin/services/research-agent`: tracker base URL now comes from `OPERATELY_API_BASE` (no built-in internal URL); unset means the scenario reports "blocked", like a missing token.
- `telos-agent` tests use a documentation address (`192.0.2.10`) instead of an internal one.
- `.publish-gate/{hosts.deny,secrets.allow}` for `publish-gate` (from `webfold-ai/peregrine-agent`).

## Evidence
- `publish-gate hosts .`: 0 findings (before: 1, the internal tracker URL). `publish-gate secrets .`: 0 findings, 16 in the three allow-listed groups (YARA rule patterns, a Cedar comment, headroom auth-mode test inputs), each with a reason; 1 line over 20,000 characters was not scanned (reported, not hidden).
- The licence list is generated output, not hand-edited.

## Not done / not verified
- Telos tests were **not re-run after** the two small source edits (a test string, and `scenarios.rs`: three lines, a `String` instead of a `&str`); `margin/` is a nested workspace and was not built.
- Internal documents, home paths and `Ptyktos` mentions under `docs/study`, `docs/waves`, `docs/reviews` and `margin/docs` (about 700 raw hygiene findings, nearly all there) are the compliance lane's scope and are untouched.
- The AGPL history purge and the pins it breaks (verdict, caretaker, conduit) are a separate reviewed plan.
- `margin/` (a trading operator) and `headroom/` are separate products inside this repository; moving them out before publication is the owner's call.
- Private dependencies (`iotadb`, `modelfold`) must be published or gated before an outsider can build telos.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
