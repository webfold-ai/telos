# PR #57: fix(harness): narrow .git floor without allowing resolved aliases

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-30T23:58:34Z
- Merged: 2026-12-02T02:29:32Z
- Closed: 2026-12-02T02:29:32Z
- URL: https://github.com/webfold-ai/telos/pull/57
- Head: yokoszn/telos-git-path-review-111 @ 47645d091615a009d1c7b839336cc4d488ecf9cf
- Base: main

## Body

## Execution-blocked SOURCE-REVIEW checkpoint — NOT a verified fix
Operately review-telos-git-machine-DN9RxJvAThXmwjVlaHaGxW (Orca item111).
Session orca_session_id:9bc7ca75-6049-40fe-b722-eaf1262189f4; terminal structworker_64528f40-f574-4b4c-85cc-32da52b9fa00; Pi openai-codex/gpt-6.1-sol.
Base d9fe41315791e7ab036cec07adb05a51f8931783 (GitHub-confirmed before first commit); revised head 47645d091615a009d1c7b839336cc4d488ecf9cf after source reviews of fcf5fc0 and b0c018cc. No history rewrite.

## Exact custody/scope
Home/e419 explicitly cleared five paths, with segment limits on the last two:
1. telos-harness/src/compile.rs: .git floor text/docs and existing generation-test policy assertion.
2. telos-harness/src/auth.rs: floor_trip and private has_git_component/git_path_trip only; no Bash/read classifier changes.
3. new telos-harness/tests/git_path_classification.rs: 17 boundary/precedence tests.
4. telos-harness/src/record.rs: POLICY 1 to 2, regeneration contract, 2 focused tests; serialized schema/hash/freshness algorithms unchanged.
5. telos-hook/src/harness.rs: only gate Edit/Write/NotebookEdit handling; Pi edit/write handling; private production EditRuntime/checked_edit_target adapter; 9 focused caller tests. No completion dispatch/do_phase/do_verify/Bash/read/unrelated formatting.
Root/manifests/locks, isolation.rs, completion files, existing integration tests and retained worktrees are untouched.

## Boundary and review revisions
.git matches components, not .github/.gitignore/.gitmodules substrings. Resolve existing prefixes before parent traversal: aliases into .git refuse even for new children or alias/../config. Missing normal suffixes are prospective creates; missing/.., non-directory traversal, dangling/looping links, resolution/permission errors, NUL and empty paths fail closed. Other needles/order/substring predicates remain unchanged; resolution-error fallback preserves later existing reasons, with mixed-condition tests.
Hook relative edits require explicit absolute existing request cwd, never process-cwd guessing; absolute targets need no base. Missing/malformed targets refuse before repository exemptions. Direct library floor_trip retains its process-cwd-relative OS-path contract; hooks supply absolute targets.
LATEST focused revision: production adapter selects Claude Edit/Write file_path, NotebookEdit notebook_path; Pi edit/write support path OR file_path, exclusively. Exactly one recognized target key is accepted. Wrong-field-only and competing keys refuse, including equal duplicate aliases or null secondary keys. Selection lives in production, not a duplicated test field list. Ordinary single-field cases remain. Tests include wrong/conflicting keys for all applicable tools and Pi case variants.
Compatibility is intentional: joining relative leaf to authoritative absolute cwd feeds the full target to ALL existing substring floors. A protected cwd substring can deny an ordinary relative leaf; an absolute target outside that cwd does not inherit its substring. Private-fixture tests/documentation cover this without loosening other predicates.
SECURITY LIMIT: caller must keep cwd/path prefixes/symlinks stable through the write. No filesystem identity is held, future missing suffixes have no bound inode, and no race-safe/TOCTOU/hard-link protection is claimed. Hook does not establish that precondition.
Policy 2 makes old policy-1 records stale before source/hash checks, even with a current hash; explicit regeneration after a separately approved engine update is not automatic migration. No live record loaded/rewritten/regenerated.

## Actual evidence and unresolved inputs
28 NEW TEST FUNCTIONS WRITTEN, 0 compiled/executed: 17 boundary/precedence + 9 hook caller + 2 policy; existing generation test gains a policy assertion. Pi tests call source check_for_pi; Claude tests exercise the production adapter with the actual tool name, NOT full gate stdin/store end-to-end execution. Owned synthetic fixtures only; no deployed binary/genuine protected directory.
Latest hook rustfmt --edition 2021 --check --config skip_children=true exit 0; diff/staged whitespace checks exit 0. Earlier unchanged compile.rs/record.rs/new regression-file static checks remain exit 0. auth.rs format exit 1 remains only pre-existing base blank-line/test-assert hunks, deliberately retained. Static parsing is not typechecking or passing tests.
Home has NOT admitted execution: no exact approved locked workspace/projection input and no deployed enforceable whole-job launcher. Proposed 8GiB stage is NOT admitted; no host-global/98 slot. Checkout lacks root Cargo.lock and Nix/devenv inputs; Margin/Headroom locks are not substitutes. No build, dependency fetch, lock generation, cache/toolchain borrowing, skips or ignored failures. Future finite packet must cover BOTH telos-harness and telos-hook source targets; still requires fresh managed-lane input/confinement/capacity approval. Latest observed Actions/check rollup was empty, not a passing test result. Verified-fix DoD is incomplete.

## Deployed identity and separately gated installation proposal
Deployed enforcement unchanged. Existing installed receipt ~/.local/bin/telos-hook 0.1.0/read-floor 1 has no source SHA; read-only stat/hash: 1401472 bytes, SHA256 984ddf7f07dc879cc255905b222c002530741d7e13257a312919c063acaaccb1. No deployed invocation/replacement.
After source review AND separately recorded explicit owner approval, managed release owner should build the exact approved commit with reviewed dependency locks and pinned caretaker Crane/Nix/devenv/toolchain identities; retain source/lock/toolchain hashes, derivation/output paths, real test receipts and binary SHA256 bound to the reviewed SHA. Review actual tool field/base behavior and stable-tree limit; separately authorize any policy-1 live-record regeneration. Only a verified approved managed route may independently verify/stage/atomically install with retained approved rollback artifact. Further source-identity/version metadata work is separate authorized scope; version/read-floor text alone is insufficient provenance.
No install approval/verified install route exists. No guard/wrapper/seam override, merge, deployment/package publication, waiver, alternate writer or denied Webfold workflow retry. Source review does not unblock item101.

## Reviews (0)

## Review comments (0)

## Issue comments (0)
