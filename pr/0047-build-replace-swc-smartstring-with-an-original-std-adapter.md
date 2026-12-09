# PR #47: build: replace SWC smartstring with an original std adapter

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T10:06:04Z
- Merged: 2026-11-29T10:14:12Z
- Closed: 2026-11-29T10:14:12Z
- URL: https://github.com/webfold-ai/telos/pull/47
- Head: yokoszn/release-audit-59-telos-policy @ ec2c123c2ade5a7d0cf6095943117b70004bcb06
- Base: main

## Body

The policy engine's SWC dependency uses MPL-only smartstring for a small JSX entity buffer. Replace that dependency with original Apache-2.0 Webfold code backed by `std::String`, preserving the existing ZEN and Cedar engine and authorization/budget/refusal behavior. No upstream smartstring implementation is copied or relicensed.

The adapter supports only the resolved consumer's API and `std` feature. It uses heap allocation, so inline-storage or performance parity is not claimed. Its source and notices describe the boundary explicitly. New tests exercise actual SWC named/numeric JSX entity decoding, multibyte Unicode, byte slicing and formatting.

Validation against default `9de57a8ec13bcf68993f45d7710367c91db0673c`:

- Baseline box `cargo test --locked -p telos-policy`: **39 passed**, zero failed/ignored. Patched suite: **42 passed**, including the three new tests and the unchanged Cedar, budget, information-flow and PSP allow/refuse tests.
- A mutation replacing character append with `?` makes all three new tests fail (exit101); the original source is restored.
- Scoped all-feature `cargo deny --manifest-path telos-policy/Cargo.toml --all-features --locked check --config <permissive-policy> licenses`: baseline exit4 rejects actual smartstring MPL-2.0+; patched exit0, `licenses ok`. No exception or relaxed licence rule.
- Default, no-default and all-feature resolved metadata selects only `compat/smartstring`, with `default`/`std`; zero registry smartstring packages remain. The original active normal/build consumer is SWC; the new test also uses the adapter directly. Optional hstr declarations are distinguished from active edges.
- Final-head and explicit supported/unsupported feature checks are being retained in the report workspace and will be added below.

**Consumer requirement:** Cargo does not inherit a dependency's patch table. A consuming root such as caretaker must explicitly select this adapter from the same checked telos Git revision, and verify its own normal/build and all-feature graphs. This PR alone does not clear a consumer that omits that selection.

This is a scoped policy dependency repair. Other workspace/vendored licensing and history findings remain separate; no public-release clearance for all of telos is claimed. The existing root ignores Cargo.lock; exact resolved lock digests and test logs are retained with the release audit. No standalone/SQLite or predecessor files changed.

Agent: `orca_session_id:5c16d565-99e0-426d-aa48-f13710f7afc1` (Codex).
Operately task: `compliance-and-release-no-En4yIIq8jf9DnFqRGGrrP7`.

## Final frozen head

Head `ec2c123c2ade5a7d0cf6095943117b70004bcb06`; base `9de57a8ec13bcf68993f45d7710367c91db0673c`. Final resolved root lock SHA256: `35daba191f3fe2022e112e3057f14be8763c5f88356067d2e801f79d16c7867f` (the existing repository ignore rule leaves this lock uncommitted).

- Final box `cargo test --locked -p telos-policy --all-features`: **42 passed, zero failed/ignored**, exit0; the restored adapter is used.
- Supported std-only adapter check: exit0. Explicit build without std: exit101 with the adapter's compile error. Unsupported serde feature resolution: exit101, package does not contain that feature. `cargo metadata --no-deps` was not used as feature-validation evidence because it skips resolution.
- Strict all-feature policy-component licence check: exit0, `licenses ok`. Default/no-default/all-feature resolver snapshots show zero original registry smartstring packages.
- Negative control: wrong-character append makes all three new tests fail, exit101; final clean suite above passes. No Cedar/ZEN rule, budget, refusal or evidence implementation was modified.

Retained item59 report-workspace evidence files (not paths added to this repository): `release-audit/telos-policy-baseline.log`, `telos-policy-patched.log`, `telos-policy-final.log`, `telos-policy-string-negative-control.log`, `telos-policy-feature-graphs.json`, `telos-policy-scoped-licences-baseline.json`, `telos-policy-scoped-licences-final.json`, `telos-adapter-std-only.log`, `telos-adapter-without-std.log`, `telos-adapter-unsupported-feature.json`.

## Durable strict-policy artifact

Exact policy bytes used for baseline/final scoped licence checks are retained in the owned item59 report workspace at `release-audit/policies/telos-policy-permissive-deny.toml`, SHA256 `2c48de5f8c4f85f31267f67b7637eb13b025d88a056bcdb117218865b30d12d9`. The artifact was relocated unchanged from the original temporary path; historical executed commands remain in evidence, and checks were not rerun merely for relocation. Confidence is0.9, with permissive-only allow entries and no MPL exception.

The observed `licenses ok` is a scoped cargo-deny declared-metadata result. It does not establish complete source provenance: the existing gsm import still compiles from `telos-policy/vendor/decision-engine/crates/gsm`, whose Apache metadata is not by itself proof of a grant for code imported from an AGPL repository. Native GSM/vendor removal and the separate reviewed history task remain actual release blockers.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
