# PR #34: harness: key the harness per (task, repo) in iotadb-log, retire repo-root .harness/

- Author: yokoszn
- State: closed (merged)
- Created: 2026-11-27T04:34:15Z
- Merged: 2026-11-28T12:58:49Z
- Closed: 2026-11-28T12:58:49Z
- URL: https://github.com/webfold-ai/telos/pull/34
- Head: yokoszn/harness-retirement @ 3dc6b7f867d06164628c95f6fee4f54f7f0cc285
- Base: main

## Body

Retires the repo-root per-task harness slot (`<repo>/.harness/harness.json` + `HARNESS.md`) in favour of a harness keyed by `(task_id | session_id, repo)`, stored in `iotadb-log` outside every repository.

Operately task: `retire-harness-harness-md-D8wBFlkQJrwChxevsilHEG`
Worker terminal handle: `orca_session_id:a542dcc2-97a2-4cce-b0dc-306fc4846450`

## The defect

One slot per checkout, for everyone:

* `syndesi harness generate` had no owner check, so the second task in a checkout replaced the first task's constraint list. The mitigation — per-session directories under `~/.cache/harness-slots/<session_id>/` — was a second store under a second name for the same object.
* A merge can carry it: `peregrine-agent` on `main` held `.harness/` *and* a divergent `.harness.merged/`, plus a third at `crates/ptyktos-harness/.harness/`.
* It was a tracked file in a working tree: every `generate` dirtied the tree, workers committed another agent's slot, and `harness-isolate-post.sh` existed only to hide `.harness/` with `skip-worktree`.

## The key

`telos_harness::HarnessKey` (`telos-harness/src/key.rs`) — `(task, repo)`:

* `repo` = the repository's **origin identity** (`owner/name` from `remote.origin.url`, read from `.git/config` with no subprocess), else the toplevel path. Two worktrees of one repository agree on the repo half.
* `task` = the task id (Operately task / work order), else the session id the runtime exports, else the hook payload's `.session_id`. No identity at all → **refused**.
* The key **is** the log path: `telos-harness://webfold-ai/telos/<task>` → `~/.local/state/telos/harness/webfold-ai_telos-<hash8>/<task>.log`.

Two tasks in one repository are two files. Isolation is structural — no lock, no owner check — and nothing is written inside a repository.

## The store

`iotadb-log`, the append-only CRC-framed log member of the iotadb workspace (the same primitive `conduit`'s taskq/outbox fold over), pinned to the rev `conduit` already pins so one copy resolves in the graph. Std-only: this path runs inside `PreToolUse`, so it cannot pull an async runtime or a transport stack. `cargo tree -p telos-harness` shows the whole iotadb cost: `iotadb-log` (leaf, zero deps) + serde + serde_json + sha2.

Records are appended, never overwritten: a `harness` snapshot, `phase` moves, and one `verify` `receipt` per step — so the constraint history and the verification receipts are both in the log. `MemStore` is the in-memory control and `store.rs` has a test that the control *fails* on reopen.

## What was ported, what was re-derived

`syndesi`'s shipped binary has only `generate | state | verify | phase`; `harness auth` was **deleted**, which is why the old gate re-implemented a read-only allowlist in bash and said in its own header that the classifier "belongs back in the engine". `auth::authorize` is that.

Ported exactly: the machine floor (14 rank-0 path refusals), rank 0 = refusal, FRESH/STALE as a content-hash comparison, reads always allowed + the harness CLI never gated by the harness, one mutating segment makes a compound command mutating, a redirection makes any command a writer, exit 0/2.

Re-derived and documented in `docs/HARNESS-KEYED.md`: the line-selection heuristic (unrecoverable from the binary), the hash input, the steps rule, and the destructive floor matched at **command position** per segment (so a document that mentions a destructive command is not itself destructive, and heredoc bodies are data).

## The proof

`telos-hook/tests/harness_concurrency.rs::two_simultaneous_tasks_in_one_repo_are_isolated_and_leave_zero_harness_artifacts` runs the real binary twice, from a `Barrier`, in one git repository: both generate, neither sees the other's task text, a phase move on A leaves B at `Harness`, there are exactly two `.log` files and no log inside the repo, `.harness/`, `.harness.merged/`, `.harness/harness.json` and `.harness/HARNESS.md` do not exist, and `git status --porcelain` shows no `.harness` path and exactly the two fixture documents as the only untracked paths.

## Two live gate bugs, fixed

Reported from a Claude Code session running this gate:

* **the `orca` read side needed a harness.** `orca orchestration check|inbox`, `orca worktree ps`, `orca bot list|item|work|chats|connectors`, `orca terminal list|read`, `orca repo list` are how an agent finds out what it is supposed to be doing, so they are allowed with no harness. `orca` is classified per subcommand like `git` (`ORCA_READ_ONLY`); `orchestration send`, `terminal send|kill`, `worktree create` are still gated.
* **`cd <dir> && telos-hook harness generate …` was blocked** — a bootstrap deadlock: the `cd` segment was not read-only, so the command needed the harness it was about to create. `cd` changes only the shell's own directory, so it is read-only here, and it does not launder what follows (`cd /repo && cargo build` is still gated).

A refusal now also names the segment that is actually gated, not the first word of the line.

Verified against the installed binary:

```
orca orchestration check --from orca_session_id:abc       rc=0
orca bot item msg_123                                    rc=0
cd <repo> && telos-hook harness generate "…" --task-id …   rc=0
cd <repo> && cargo build --release                       rc=2  "…and `cargo` is not read-only"
orca terminal kill term_abc                              rc=2  "…and `orca` is not read-only"
```

Also in this PR: `harness_state` through the MCP server answers in prose (`<key> — <STATUS>`) whether or not a harness exists, so a text consumer never has to tell JSON from prose (the machine copy stays in `structuredContent`).

## Tests

* `cargo test -p telos-harness -p telos-hook`: **72 passed, 0 failed** — 39 lib, 5 `tests/isolation.rs`, 25 `telos-hook` bin, 3 `tests/harness_concurrency.rs`.
* `cargo clippy -p telos-harness -p telos-hook --all-targets -- -D warnings`: clean.
* `cargo fmt -p telos-harness -p telos-hook -- --check`: clean (workspace-wide `--all` is red on pre-existing diffs outside these two packages; `telos-hook/src/main.rs` is deliberately not reformatted — that would be unrelated churn).

## Also in this PR

`.harness/` removed from the root, from `telos-policy/` and from `margin/`, and `.harness/` dropped from `.gitignore` — a reappearance should be visible in `git status`, not hidden.

**Opened, not merged.**

## Reviews (0)

## Review comments (0)

## Issue comments (0)
