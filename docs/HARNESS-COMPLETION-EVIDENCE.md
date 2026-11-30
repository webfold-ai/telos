# Orca 70 — completion-loop evidence

Task: `reconcile-closed-pull-and-GVer9eLuEoa1dSSTz7DRmQ`.
Review: [telos #52](https://github.com/webfold-ai/telos/pull/52),
[conduit #51](https://github.com/webfold-ai/conduit/pull/51).

## Verified code paths

* The built `telos-hook harness phase review --json` invoked the **real** conduit tracker adapter using the existing task/repo key, a worktree-cache completion log and the inherited service token. This was not a synthetic tracker or an installed-system-hook claim.
* The source was current GitHub observation of `webfold-ai/telos#52`, not a caller-supplied merged flag. The last observed default SHA was `e26a9d54b2b156f8d8b58867598e0f9d00c7bec1`; the PR remained open. The adapter correctly returned `open_follow_up` and did not close the task.
* `harness completion backfill` through the same bound key returned `duplicate`. Its live Operately task fingerprint equalled the phase readback; status remained **In progress**.
* Independent authorized-task comment readback found **3 total comments, 2 distinct completion decision markers, maximum 1 note per decision**. Main advanced between the first and final exercises, so the fresh observation legitimately produced a second decision; replay produced no duplicate note for either decision.
* The initial live exercise exposed HTTP 500s from the legacy provider's project-only comment parent and object-valued JSON scalar. The adapter now selects `space_task` for space tasks and encodes rich content as the API's JSON string scalar. The focused generated-SDK wire regression and successful live write/readback verified those fixes. Tokens/response bodies were never logged or copied.

This live exercise deliberately used `allow_complete:false` on the only authorized task. It did **not** claim a live merged delivery, fake an experiment result, close an unfinished task or modify somebody else's task. Merged/check/deployment/run/crash/status-write cases are covered by focused regression tests.

## Final targeted tests and tools

On `ctown-admin@10.0.63.10`, house caretaker Crane/Nix `mkRustPipeline.devShell`, Rust 1.99.0, shared `/var/tmp/ufp-cargo.lock`, bounded admission/scope, `CARGO_BUILD_JOBS=1`, no incremental/debug info:

| Target | Result |
|---|---|
| conduit `completion/Cargo.toml`, including actual outbox adapter/driver suites | **50 passed, 0 failed**, 27.89 s |
| conduit client all-target clippy | passed, `-D warnings` |
| telos hook/harness targeted workspace projection | **79 passed, 0 failed** |
| telos hook/harness all-target clippy | passed with the three existing Rust-1.99 baseline lint categories allowed |

The projection copied **unchanged** source members `telos-hook`, `telos-harness`, `telos-window` into a private minimal workspace; it did not edit the repository workspace/lock or compile model/runtime lanes. The 79 tests include normal phase, successful verify and backfill reaching one fixed test adapter with the same key. The 50 conduit tests include the actual normal-driver tick, generated-SDK outbox regressions, space-task wire mapping/JSON scalar, durable reopen, duplicate replay, crash after remote note/status, human override/reopen, PR disposition/default ancestry/multiple-PR/scope/check gates, artifact isolation and run-only corrective continuation. The run-artifact tests use explicit fixture numbers 0.8 then 0.4; these are **not** reported as measurements of a real model experiment.

The initial stricter telos clippy run identified 8 findings in untouched code (`unnecessary_map_or`, `collapsible_if`, `manual_contains`); those baseline categories were allowed for the final run rather than changing another lane. Nix on the host reports `sandbox=true`, `sandbox-fallback=true`; this was a Nix devShell build, **not** a claim of a hermetic/sandboxed Nix derivation build.

Final exercised binaries:

* conduit-completion SHA256: `82213625fca3702184a237ae72d58e58b361bbcb96663e184c3df357b0a0c14a`
* telos-hook SHA256: `935a6829770a3e6fc989cb3bebeeed13135b77cc6e7b95102ca294c7bb004cf2`

Raw logs, output JSON, wrappers, binaries, library runtime and bound log are preserved in `.cache/` of `/home/ctown/orca/workspaces/telos/operately-close-loop`. No credential files are there.

## Actual ingress and remaining installation

Implemented/verified ingress: built hook's normal `phase` path (also shared by MCP), successful `verify`, explicit `reconcile/backfill`, and the production conduit outbox driver's completion tick. The driver test proves the tick is called; this does not assert a production daemon was started.

**Production installation remains outstanding:** install the reviewed client and updated hook, and enable the explicit service log allowlist if continuous polling is wanted. No bot GitHub webhook connector existed, and none is represented as installed. The built binaries were exercised locally through cache-owned wrappers; no bot home, others' tree, global hook or service config was edited.

API limitation: Operately lacks a conditional status-write/CAS endpoint. The implementation preserves detectable human changes, reopens and hold comments and reads before/after status writes, but cannot guarantee atomic human-vs-automation writes inside a racing remote request. The provider/artifact-root trust boundaries and operator hold procedure are documented in conduit's `completion/README.md`.
