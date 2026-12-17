# The keyed harness

The per-task harness used to live at `<repo>/.harness/harness.json` plus
`<repo>/.harness/HARNESS.md`, written by `syndesi harness generate` and enforced by
`~/.claude/hooks/harness-gate.sh`. It does not any more. This is what replaced it,
what was ported exactly, and what a repository that still has a `.harness/` should
do about it.

Operately task: `<task-id>`.

## Why it had to go

One slot per checkout, for everyone:

* **Concurrent tasks overwrote each other.** `generate` had no owner check, so the
  second task in a checkout replaced the first task's constraint list. The
  mitigation — per-session directories under `~/.cache/harness-slots/<session_id>/`
  — was a second store under a second name for the same object.
* **A merge can carry it.** `peregrine-agent` on `main` held `.harness/` *and* a
  divergent `.harness.merged/`: a branch's own slot was merged beside the one
  already there, so the repository held two harness states and neither was
  authoritative.
* **It was a tracked file in a working tree.** Every `generate` dirtied the tree,
  workers committed another agent's slot, and `harness-isolate-post.sh` existed
  only to hide `.harness/` from `git status` with `skip-worktree`.

## The key

`telos_harness::HarnessKey` — `(task, repo)`:

```text
repo  = the repository's origin identity: `owner/name` from remote.origin.url,
        else the toplevel path when git knows no origin. Two worktrees of one
        repository therefore agree on the repo half.
task  = the task id (an Operately task id, a work order id), or the session id
        when the runtime exports no task id. This is the half that keeps two
        concurrent tasks apart.
```

Defined at `telos-harness/src/key.rs`, and the key **is** the on-disk path:

```text
telos-harness://webfold-ai/telos/<task-id>
  -> ~/.local/state/telos/harness/webfold-ai_telos-<hash8>/retire-harness-...-<id>.log
```

Two tasks in one repository are two files. Two repositories are two directories.
Isolation is structural: there is no lock to forget and no owner check to skip, and
nothing is ever written inside a repository.

## The store

`iotadb-log` — the append-only, CRC-framed, segmented log member of the iotadb
workspace, the same primitive `conduit`'s task queue and outbox fold over. It is
std-only (this crate runs inside `PreToolUse`, so the per-call path cannot pull an
async runtime or a transport stack), every record keeps its byte offset, a torn tail
is truncated to its longest valid prefix on open, and `FsyncPolicy::EveryRecord`
means a receipt that returned is on disk.

One log per key. The record stream is the history:

| record | written by |
|---|---|
| `harness` | `generate` — a full snapshot, appended, never overwritten |
| `phase` | `phase <label>` — the history keeps every phase the task passed through |
| `receipt` | `verify` — one per step, with the exit code and the output tail |

`state` folds the stream to the latest snapshot plus the phases and receipts that
followed it. `telos_harness::MemStore` is the in-memory control; a durability test
that passes against it proves nothing, so `store.rs` has a test that the control
*fails* on reopen.

## What was ported, and what was re-derived

`syndesi`'s shipped binary implements only `generate | state | verify | phase`;
`harness auth` was deleted, which is why the old gate re-implemented a read-only
allowlist in bash and said in its own header that the classifier "belongs back in
the engine". This crate is that.

**Ported exactly** (the policy, not a new one):

* the machine floor: rank-0 path refusals for `.env`, `.pem`, `.key`, `.p12`,
  `.pfx`, `credentials`, `secrets/`, `.ssh/`, `.aws/`, `.gnupg/`, `.git/`,
  `.claude/`, `.agents/`, `.config/opencode`;
* rank 0 = refusal, ranks above 0 = obligations, ranked;
* FRESH/STALE as a **content-hash comparison**, not a timestamp, so a doc edit
  stales the harness and a phase move does not;
* reads are always allowed and the harness CLI is never gated by the harness — the
  two exemptions without which the loop cannot start;
* one mutating segment makes a compound command mutating, and a shell redirection
  makes any command a writer;
* `exit 0` allows, `exit 2` blocks with the reason on stderr.

**Re-derived, and documented as such:**

* the **line-selection heuristic** for which document lines become constraints
  (`PROHIBITION_MARKERS` → rank 0, `REQUIREMENT_MARKERS` → rank 2). `syndesi`'s
  exact selection is not recoverable from the shipped binary; the rule is stated in
  `compile.rs` instead of guessed at. The record carries `schema` and `policy`
  versions, so a harness compiled under an older rule reads as **STALE**, never as
  correct.
* the **hash input**: `sha256(schema, policy, task, source path + content hash…)`
  truncated to 16 hex. Same identity semantics as `task_hash`, not the same bytes.
* the **steps** rule: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D
  warnings`, `cargo test --quiet` for a Cargo workspace; only the `package.json`
  scripts that exist, via `bun run` when a bun lock is present, else `npm run`.
* the **destructive-command floor** is matched at the command position of each
  segment, not against the raw text. A command that merely *mentions* `sudo` (a
  document being written about it, a `grep`) is not a destructive command, and a
  gate that refuses those is the pressure that produced the bypass shim this
  replaced. Heredoc bodies are data, so `cat <<'EOF' > notes.md` is not judged on
  its body.

## Migrating a repository that still has `.harness/`

```sh
# 1. read the old slot, if the constraint list matters to you
cat .harness/harness.json | head -40

# 2. generate the keyed harness for THIS task (nothing is written to the repo)
telos-hook harness generate "<the task, in one or two sentences>" \
  --task-id <operately-task-id> --repo "$PWD"

# 3. check it
telos-hook harness state --task-id <operately-task-id> --repo "$PWD"     # FRESH
telos-hook harness verify --task-id <operately-task-id> --repo "$PWD"    # runs the steps, records receipts

# 4. remove the repo-root slot, and stop hiding it
git rm -r .harness .harness.merged
git update-index --no-skip-worktree .harness/* 2>/dev/null || true

# 5. if a stale .git/info/exclude line was added by harness-isolate-post.sh
sed -i '/^\.harness\/$/d' .git/info/exclude
```

## Surfaces

| surface | what it is |
|---|---|
| `telos-hook harness generate\|state\|phase\|verify\|auth\|render\|keys` | the CLI |
| `telos-hook gate` | the `PreToolUse` hook: hook payload on stdin, `0` allows, `2` refuses |
| `telos-hook harness-mcp` | the same API as an MCP server over `conduit-mcp` |
| `conduit` | federates the MCP server as the upstream `telos`, so claude / pi / codex / opencode all reach it |

## PR and experiment completion (Orca 70)

Operately task: `reconcile-closed-pull-and-GVer9eLuEoa1dSSTz7DRmQ`.
Tracker adapter: [conduit PR #51](https://github.com/webfold-ai/conduit/pull/51) and
[telos PR #52](https://github.com/webfold-ai/telos/pull/52); `completion/README.md` contains the binding and
measured-artifact contracts. The measured test and live-replay results are on those two pull requests.
Production installation of the hook is a separate operations step, not part of this repository.

The existing key is reused: `KEY.log` has an independent `KEY.completion.log`
sidecar. `harness completion bind --binding binding.json` binds task/PR identity
and owner-reviewed scope once. `completion amend --binding ...` is an explicit
owner amendment for follow-up PRs/changed run criteria, not per-event approval.
Both refuse a task/repo identity different from the harness key.

Normal `phase` handling (CLI **and MCP**) and successful `verify` call the
adapter for bound keys. `harness completion reconcile` (or `backfill`) is the
runnable backfill through that identical path. An unbound key makes no remote
call; an unavailable installed adapter for a bound key returns failure, never a
false completion. The phase itself remains recorded and a later replay can retry.
Phase JSON now includes completion readback (`phase review --json`).

```
TELOS_COMPLETION_BIN=/installed/conduit-completion telos-hook harness completion bind \
  --binding binding.json --task-id TASK --repo /checkout
TELOS_COMPLETION_BIN=/installed/conduit-completion telos-hook harness phase review \
  --task-id TASK --repo /checkout --json
# missed events / backfill; no manifest needed after initial binding
TELOS_COMPLETION_BIN=/installed/conduit-completion telos-hook harness completion reconcile \
  --task-id TASK --repo /checkout
```

Auth is the existing service injection (`CONDUIT_OUTBOX_PROVIDER_URL`,
`CONDUIT_OUTBOX_TOKEN_ENV`, default token name `OPERATELY_API_KEY`), not a copied
credential. GitHub events/phase claims are only wakeups: the adapter fetches
current PR/default branch ancestry, active multiple-PR scope and required checks.
It distinguishes delivered, follow-up, explicit supersession and closed-unmerged
PRs; discarding a PR never cancels its task. Required deployed acceptance and
finished experiment measurements are separate gates. Run-only tasks require no
PR or changed paths. Fixed trusted artifact readers retain numeric results and
require corrective continuation for a missed threshold; tracker text cannot
execute a command with service credentials.

Fsynced binding/intent/read-back receipts and remote marker lookup recover a
crash between remote write and local receipt. Duplicate replay reads the task
without another note/status write. Human task edits/reopens and an explicit
`telos-completion:hold` comment suppress automation. Operately has no CAS status
endpoint: read-before/read-after detect overrides but cannot eliminate the race
inside an in-flight status request; the adapter documents that limitation.

**Installation:** this change wires actual lifecycle entry points, not a claim
that the machine's installed hook or a daemon has been replaced. Operator steps:
install the reviewed conduit-completion binary and updated telos-hook; configure
existing service credentials/GitHub auth; optionally enable the outbox driver's
explicit `CONDUIT_COMPLETION_LOGS` allowlist. No bot webhook connector was present.
Until those steps are performed, continuous production reconciliation remains
outstanding. Backfill can be run directly with the built hook/client.

Environment: `TELOS_TASK_ID` (or `OPERATELY_TASK_ID`) identifies the task;
`TELOS_HARNESS_DIR` overrides the store; `TELOS_HARNESS_GATE=off` (or the older
`SYNDESI_HARNESS_GATE=off`) disables the gate for a human, in the environment that
launches the agent — an inline assignment on a tool command does not reach the hook.

## Independent review for qualified pull requests

An operator can bind a source task to a pull request before verification. Both
the CLI and the federated MCP tool use this binding. They submit the checked-out
commit after executable checks pass on a clean branch, and confirm that the
review has an independent claimant. All consumers for the same tenant and
repository must reach the same Telos state directory.

```json
{"task_id":"source-task","repository":"example/project","branch":"feature","pull":7,
 "tenant":"example","agent":"source-author","heartbeat_interval_ms":60000,
 "max_retries":2,"retry_delay_ms":10000}
```

```sh
telos-hook harness bind-review --binding review.json --repo . --task-id source-task
telos-hook harness verify --repo . --task-id source-task --json
```

A source-task launcher can set `TELOS_REVIEW_BINDING` to the binding file.
Normal CLI or MCP harness generation then registers it for that task.

Install the companion `telos-workspace` built with `--features plan-graph`.
`TELOS_WORKSPACE_BIN` can select its executable. Bindings and executable
locations are operator configuration. The local CLI trusts the owner of its
store. A managed service must authenticate the stable agent identity and grant
editor authority to the process reporting source qualification.

Set `TELOS_REVIEW_WAKE_BIN` to the existing supervisor's wake executable. Its
four arguments are the absolute review state directory, tenant, canonical
repository, and exact review task ID. It signals a reviewer and returns within
15 seconds. Two verification clients can signal the same ID. The consumer
claims the ID through Telos before starting work, heartbeats while reviewing,
and reports `fail` with the claim generation on a provider error. The supervisor
also checks the graph on its regular wake so a disappeared worker's lease can
expire and its work can be picked up. Pi and Orca can deliver that signal
during migration. Telos owns the claim, retry policy, and recorded result.

For a preassigned Orca reviewer, point `TELOS_REVIEW_WAKE_BIN` at
`tools/review/orca-wake` and set `TELOS_ORCA_REVIEW_DISPATCH` to that reviewer's
dispatch. The adapter sends a scoped claim request to the configured dispatch.
The retained worker uses its own configured Telos store and identity.
`TELOS_ORCA_BIN` selects the local Orca executable if it differs from
`orca-ide`. Receipt of an Orca message alone cannot acknowledge a Telos claim.

The receipt names the qualified revision and the review's current claimant. A
missing receiver or a wake that leaves the review ready makes verification fail
and leaves the durable review available for retry. A supervisor can invoke
`telos-hook harness resume-review --repo . --task-id source-task` to redeliver
the recorded qualification without rerunning package tests. An unverified head
refuses this command. Changed code earns its own
review. For tracker reconciliation the reviewer completes the exact review
with `output.result` set to `merge_ready` and a review artifact in
`output.files`. An open review or findings yield `awaiting_review`. The tracker
then applies its own delivery checks. Other clients which write directly to a
tracker must enforce their own completion contract.

Run the cross-entry-point regression against both built binaries with
`python3 tests/test_review_handoff.py <telos-hook> <telos-workspace>`. It uses
a disposable repository and a local reviewer fixture.
