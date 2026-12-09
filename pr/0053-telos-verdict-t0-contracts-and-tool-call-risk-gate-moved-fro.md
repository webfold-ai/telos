# PR #53: telos-verdict: T0 contracts and tool-call risk gate (moved from verdict-companion)

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-29T13:18:30Z
- Merged: 2026-11-29T13:20:15Z
- Closed: 2026-11-29T13:20:15Z
- URL: https://github.com/webfold-ai/telos/pull/53
- Head: hubert/telos-verdict @ f3be07ffbb66fa47f84cf5b9ccf17310fc039260
- Base: main

## Body

Adds the `telos-verdict` crate: the T0 contracts (Observation, CandidateAction, ContextBundle, ActionReceipt, Capability, EvaluationRow) and the tool-call risk gate for verdict, on `telos-policy` and `agent-loop`. It was `verdict-companion/` inside the verdict repo; it is telos-side glue, so it moves here (no new repo) and verdict drops it (verdict#19).

Scope: ONLY the new directory `telos-verdict/` (Cargo.toml, src/{lib,contracts,loop_advisory,risk_gate}.rs, policies/tool-call-risk.jdm.json, tests/serde_roundtrip.rs). The root `Cargo.toml` and `Cargo.lock` are untouched. The workspace member line (`"telos-verdict"` in `[workspace].members`) is a separate follow-up queued behind the root-manifest owner (PR51), then a coordinated rebase.

Dependencies: `telos-policy` and `agent-loop` by workspace path; `verdict` by git at its main merge commit `46899d65` (private until verdict is public); `apeiron` at the same rev as `telos-policy` (`85b404b8`) so `Table` is one type. The old `THIRD-PARTY.md` (150 UNVERIFIED lines, generated from a lockfile that no longer exists) is not carried over; the root `THIRD-PARTY-LICENSES.md` owner regenerates it once the member line lands.

Verification (build box, one package): with the member line added locally and verdict at the #18 head (same source as the pin), `cargo check --tests -p telos-verdict` clean; `cargo test -p telos-verdict`: 9 + 7 passed, 0 failed. Not re-run at the merge-commit pin (content-identical text and lock change only) and not run at telos base (the crate does not exist there).

Training receipts (no runner touched): x-mix-train-count-prior-lEyZOUijQKDIeeybCWStf, x-precond-make-the-syrk-FDGATJuruH9axRJSLW2kgt, conditional training-week-1-run-3-the-BfDGQAnEryipsGhgDmLUMa.

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
