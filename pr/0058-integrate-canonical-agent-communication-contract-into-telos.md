# PR #58: Integrate canonical agent communication contract into Telos instructions

- Author: yokoszn
- State: closed (merged)
- Created: 2026-12-01T03:15:19Z
- Merged: 2026-12-02T02:29:44Z
- Closed: 2026-12-02T02:29:44Z
- URL: https://github.com/webfold-ai/telos/pull/58
- Head: yokoszn/communication-agent-protocol-121 @ 570712dc9eb4e11c09edde45bfad1dfe3a22769e
- Base: main

## Body

## Scope

Operately: `apply-the-communication-FWgJQpqmVyaZwKcx5NOfCP` · Orca item 121.

Establish one agent communication contract and embed its exact bytes in Telos's existing `system_prompt` assembler; supply pinned, read-only research/Peregrine consumer handoffs rather than competing rewrites.

Canonical binding: `TELOS-COMM-001@1.0.0`, `docs/communication/TELOS-COMM-001-v1.0.0.md`, SHA-256 `d1b8b18dfd78fb509192f2f523bed0c85fec6e2647f564ccd1897da85e095537` (11,375 bytes, 188 lines), derived from Operately document `BTLvGO3rZpTnKbag4qWhST`, compact v0.1/current_version 2 and the owner's operational integration request. The proposed human agreement is not adopted; no party/signature details are included and WF-RD-001's proposed status/section 6 decision record are unchanged.

## Changes

- Canonical self-contained guidance, exact-byte binding, and 16 written review scenarios in `docs/communication/`.
- `telos-agent/src/prompt/assemble.rs::system_prompt` embeds the canonical document verbatim before workspace data; one new real-assembler test covers existing/missing workdirs.
- Root README discovery link and `docs/communication/README.md` enumerate actual instruction, workorder, authority, gate and evidence paths, protected source111 proposal, exact consumer revisions/entrypoints and conditional validation packets.
- Four standard-library Python static source-integrity checks; not an approval interpreter or runtime-policy test suite.

## Validation actually performed

- Four static checks passed: `prlimit --as=268435456 --cpu=60 --fsize=1048576 -- timeout 60s taskset -c 0 python3 tests/test_communication_protocol.py` (runner reported 0.001s).
- One separate in-memory changed-byte negative control produced the expected digest assertion failure; no canonical file mutated.
- `git diff --cached --check` passed across all seven staged paths.
- Direct rustfmt under the same 256 MiB ceiling was unavailable: the dynamic loader could not map `libLLVM.so.22.1-rust-1.96.1-stable`; the guard was not raised.
- **Not run:** the one new Rust instruction-delivery test, Rust baseline/compilation, 16 scenario behavior evaluations, generated full-system-prompt snapshot and executable policy tests. No heavy build, download, dependency/manifest/lockfile change, auth/probe or model call.

The conditional frozen Rust command and per-job resource/closure requirements are in `docs/communication/README.md`; the repository has no committed root Cargo.lock, so this stage does not invent a reproducible dependency closure.

## Consumer handoff / remaining work

- Research: `webfold-ai/webfold-research` main `32cf7423f198bbc33a19aff30c1b0d8807984bbf`; current process blob independently matched the local default-ref copy. Proposed scoped process pointer/root instruction loader/template links; no edits to that tree.
- Peregrine: `webfold-ai/peregrine-harness` master `9f86fb86f3a18b456ff6c676254a2665b4259e3b`; actual Rust Goldfish and desktop/native-driver consumers identified. Old TypeScript `packages/coding-agent` prompt documentation is stale: that directory is absent at the inspected revision. No edits to that tree.
- Protected keyed-harness rendering is a smallest proposed owner-coordinated hunk only. Source111 and task73 protected/dirty files, completion dispatch/verification machinery, live records and installed policies/hooks are untouched.

**Draft, source preparation only.** Instructions are advisory, not new grants or runtime enforcement. Conditional Rust/rustfmt validation, source review, later owned thin consumers and any rollout remain pending. No merge, human-compact publication, installation, deployment or customer acceptance under this stage.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
