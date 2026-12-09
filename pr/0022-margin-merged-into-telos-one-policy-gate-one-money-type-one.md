# PR #22: margin merged into telos: one policy gate, one money type, one workspace

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-26T03:44:15Z
- Merged: 2026-11-26T03:44:19Z
- Closed: 2026-11-26T03:44:19Z
- URL: https://github.com/webfold-ai/telos/pull/22
- Head: yokoszn/fuse-margin-into-telos @ cf1c588ed43ca3bbe57af0f2fe0382c95625a032
- Base: main

## Body

margin was a second copy of telos's policy gate that then ran telos's gate on top of it. This merges them instead of keeping margin as a nested workspace.

**What was redundant, verified from the code:** `telos-policy` is margin's `services/policy` generalised (its own header says Cedar and the P&L gate are "unchanged from margin"), with a real `zen-engine` evaluation where margin's ZEN layer hand-parsed a table and never evaluated its `decisions[].logic`. `margin_ledger::Dec` and `telos_policy::Dec` were byte-identical. `margin.cedar` was byte-identical in both places. margin's control plane gated with its own copy and then again with telos's, behind four `to_telos_*` converters.

**Done:** `margin-policy` (925 lines) deleted and its eight dependents use `telos-policy`; `margin-ledger` re-exports telos's `Dec`; margin's duplicate `margin.cedar` deleted (telos embeds it: `PolicyEngine::margin()`); the control plane has one gate, no converters and no `telos-client`; margin's 15 remaining crates are members of the telos workspace (one `Cargo.lock`, the nested workspace is gone); the four margin Cedar test files moved to `telos-policy/tests/`. `telos-policy` gained what margin needed: `spend_band`/`SpendBand` (parsed from the same JDM table the ZEN layer evaluates; a test spends at the cap and one cent over), `authorize_blocking`, `PolicyEngine::margin()`.

**Tested** on the build box: `cargo check --workspace --all-targets` finishes; `cargo test --workspace --no-fail-fast`: **1713 passed, 20 failed, 10 ignored**. All 20 failures are environmental and outside margin and `telos-policy`: 15 `telos-runtime` oracle tests (no interpreter on the box), 3 `telos-runtime` launch tests (host disk-floor guard), 2 `telos-agent` sandbox tests (`bwrap` not on the box PATH). Negative controls on the new code: swapping the two caps fails two tests; an `authorize_blocking` that always allows fails one.

**Behaviour changes to know about:** the mattermost-bot `/propose` response now carries telos's `Decision` (`policy_versions` as a list of pairs, a new `receipt_hash`), and its handler runs authorization on a blocking thread because telos's `authorize` future is not `Send`. margin's ZEN bands are now evaluated by a real JDM engine; margin's old behaviour there was the weaker one.

**Not done:** `apps/marketing` and `apps/evidence-dashboard` (Node) not built; margin docs still mention `margin-policy` and `Ptyktos/...` as historical records; `margin/rules/jdm/commercial-rules.json` is now read by nothing and left in place.

**Merge with a merge commit**, not a squash (the margin history import is in this branch's ancestry).

🤖 Generated with [Claude Code](https://claude.com/claude-code)

## Reviews (0)

## Review comments (0)

## Issue comments (0)
