# Agent source control: sessions, checkpoints, diffs, usage, comments

Status legend: **SHIPPED** = in the tree with evidence. **PROPOSAL** = designed here, not built.
Statuses were re-measured on 2026-12-11 (sections 7, 8 and 14): the HTTP service and the worktree tools are in the
tree; the GUI still reads none of them.

## 0. Answer first

The owner's goal: run workflows around source control for agents; a Timeline of sessions; an Atlas-style Usage
dashboard; across keys, fleet, org and devices. The existing pieces already cover most of it, and the brief had
two wrong premises:

1. **grit's symbol extraction is already in telos; its lock store is not.** `telos-harness/src/workspace/index.rs:3`
   is a Rust-only adaptation of rtk-ai/grit's tree-sitter symbol and call extraction, recorded as A9 in
   `ATTRIBUTION.md:49` (Apache-2.0, Copyright 2025-2026 RTK AI), with no grit lock store, CLI or cloud backend.
   Section 5 proposes the claim layer that is still missing. **PARTLY SHIPPED.**
2. **Atlas's importer reads Claude Code only.** `atlas-checkpoint/src/import.rs` reads `~/.claude/projects/*.jsonl`
   (module doc: "Reading agent transcripts that already exist on disk"); other agents arrive through ACP inside the
   Atlas app. And "Atlas-recorded usage" (`CONTEXT.md`) covers only sessions Atlas ran. Our version ingests
   through `telos-session`, which already reads pi, Claude Code and opencode.

Compaction is real and shipped: `crates/snapcompact` on peregrine's master, `telos-agent/src/model_loop/compaction.rs`,
and `telos-window/src/lib.rs:1-14` (the one derivation of the compaction threshold).

**Shipped in this PR (stage 0):** a session/checkpoint/usage record on `iotadb-log`, fed only by `telos-session`'s
canonical transcript, with redact-on-write, queried through three read-only conduit MCP tools. Proven on this
machine's real sessions (section 11).

## 1. What exists (evidence)

| Piece | What it is | Licence | Evidence |
|---|---|---|---|
| atlas | Tauri+TS app, ~30 Rust crates; fork of tryatlas/atlas | Apache-2.0 | webfold-ai/atlas `crates/`, `LICENSE`, `CONTEXT.md` |
| atlas-checkpoint | 24.6k LOC: SQLite `sessions.db` (agent_session, agent_message, tool_call, file_touch, agent_edit, checkpoint, usage_delta), redact-on-write, commit linkage by watching refs, `timeline.rs`, Claude JSONL importer, sync outbox | Apache-2.0 | `src/lib.rs` module doc; `src/schema.rs` CREATE TABLEs |
| atlas-redact | 6.3k LOC, pure, deps regex+serde_json: entropy, ~312 betterleaks rules (MIT), provider prefixes, credentialed URIs, DSNs, KEY=value | Apache-2.0 (+MIT data) | `crates/atlas-redact/src/lib.rs` |
| atlas-comms / atlas-artifacts | team chat and remote sessions/comments against Atlas's cloud API | Apache-2.0 | `Cargo.toml` descriptions; need their server |
| worktrunk | Rust CLI `wt`: worktree per branch, hooks (post-start, pre-merge, post-merge), merge+cleanup, list/status | MIT OR Apache-2.0 | `README.md` |
| grit | function-level (tree-sitter, 13 languages) claims in SQLite/S3/Azure, one worktree per agent, serialized rebase+merge | Apache-2.0 | `README.md`, `Cargo.toml` (rusqlite, aws-sdk-s3) |
| telos-session | canonical `telos.session.v1` import/export for pi, Claude Code, opencode, codex | Apache-2.0 | `telos-agent/src/bin/telos-session.rs` |
| telos-hook | `commit-msg` trailer `Session-Id` / `Agent` from `TELOS_/PI_/CLAUDE_/CODEX_SESSION_ID` | Apache-2.0 | `telos-hook/src/main.rs` |
| telos-gate / telos-receipt / telos-workorder | policy gate (Cedar+ZEN), digest-chained decision receipts, work orders | Apache-2.0 | crate descriptions |
| conduit-mcp | the one MCP server protocol core | Apache-2.0 | `mcp/` |
| zeron | zeronsh/zeron, MIT (c) Wing, gpui multi-device agent controller | MIT | its `ARCHITECTURE.md` **excludes token-usage display** |
| shinzo-ts | OTel instrumentation for MCP servers | MIT | section 9 |
| webgui #44 | diffs-island: our diff renderer vs @pierre/diffs (real 777-line patch 119 ms vs 414 ms) | Apache-2.0 | webfold-webgui PR #44 body |

## 2. Findings that change the design

- **The PII redactor is not a secret scanner, and the egress hole is closed.** Measured through `conduit::privacy`
  with fake keys: the PII engine is seedless here and refuses every secret kind it recognises (an AWS key id, a
  bearer token, a private key) with an error rather than a span. `is_sensitive` now runs the secret layer first and
  reads that error as sensitive (`src/privacy.rs:35-48`), and `redact_text` stores `[unscannable: withheld]` on a
  refusal (`src/privacy.rs:50-62`); a GitHub-token shape is caught by the secret layer, not the PII engine
  (`src/privacy.rs:53-57`).
- **Atlas's rule: imported sessions get no checkpoints**, because it infers links from ref movement and cannot
  know `existed_before` retroactively. We do not infer: `telos-hook` stamps the `Session-Id` trailer at commit
  time, so the link is exact for any session, imported or live. Commits without the trailer link to nothing.
- **Atlas "Tokens" excludes cache.** In `ref-atlas-usage.png`: Tokens 6.8M = input 169.3K + output 6.7M;
  cache read 2.2B and cache write 27.6M are separate tiles. Our `usage_json` carries `tokens` (input+output),
  `total` (all four) and `cache_hit_rate` = cache_read / (input+cache_read+cache_write).
- **Claude Code writes one line per content block**, repeating `message.id` and a usage that grows while it
  streams. Naive summing multiplies tokens. `telos-session` now keeps one usage record per message id, last wins
  (telos PR in this series); validated exactly against an independent `jq` sum (section 11).

## 3. Model: first-class objects

```
Session ──< Checkpoint (commit) >── Diff
   │  ╰──< Comment (anchored to a record seq or a diff line)
   ├──< Usage (per response; rolls up by day/model/key/device/org)
   ├──> Worktree (branch, path)           [worktrunk]
   ╰──> Run ── WorkOrder ── DecisionReceipt [telos]
```

| Object | Fields | Status |
|---|---|---|
| Session | id `{source}:{session}`, source, session, source_path, title (redacted, ≤120), cwd, branch, models, model, started_at, last_activity_at, messages{user,assistant}, tool_calls, tool_results, compactions, files_touched, responses, usage, usage_by_model, usage_by_day | SHIPPED (`src/sessions/fold.rs`) |
| Checkpoint | commit, committed_at, subject (redacted), agent, files, insertions, deletions; keyed by session via the trailer | SHIPPED (`checkpoint.rs`) |
| Usage | input, output, cache_read, cache_write, reasoning (informational, inside output) | SHIPPED; cost = PROPOSAL (needs a price table) |
| Comment | id, session, anchor{record seq | commit+path+line}, author, body (redacted), ts | PROPOSAL |
| Worktree | path, branch, session?, state | PROPOSAL (wrap `wt`) |
| Run / WorkOrder / Receipt | exist in telos | SHIPPED in telos; the link Session↔Run is PROPOSAL |
| Event (OTel-shaped) | section 9 | PROPOSAL |

Storage: append-only `iotadb-log` entries `{"t":"session"|"checkpoints",...}` via `crate::record_log`
(CRC-framed, torn-tail recovery); current view = fold, last entry wins; an unchanged record is not appended.
No SQLite. Future entry kinds (`comment`, `event`) are skipped by older readers, not fatal. SHIPPED.

## 4. Atlas: lifted vs rewritten

| Atlas module | Decision | Why |
|---|---|---|
| `atlas-redact` | **LIFTED** whole as `redact/` (`conduit-redact`), source untouched apart from the rename; 65+ lifted tests pass. `LIFTED-FROM.md` records source commit, licences (Apache-2.0; betterleaks MIT data) | pure, deps regex+serde_json; nothing to rewrite. SHIPPED |
| `atlas-checkpoint` schema (agent_session, checkpoint, usage_delta fields) | **REWRITTEN** on iotadb-log, same field semantics, `TokenTotals` ↔ `Usage` | SQLite is the wrong store (owner rule: durable state is iotaDB). SHIPPED (subset) |
| `atlas-checkpoint::timeline` | **REWRITTEN** as `query::list` / `usage_summary` | needs our record. SHIPPED (subset) |
| `atlas-checkpoint::import` (Claude JSONL, resume cache, dedupe) | **NOT TAKEN** | `telos-session` is the one parser. Its idea of a per-file resume offset is worth copying when files reach 60 MB (largest on this machine: 69 MB). PROPOSAL |
| `atlas-checkpoint::git` / `checkpoint.rs` (ref walking, patch-id rewrite reconcile) | **PROPOSAL, partial lift**: needed for sessions with no trailer and for squash/rebase survival (`link_state: orphaned`). Trailer linkage ships first | |
| `atlas-checkpoint::{sync,artifacts}`, `atlas-comms`, `atlas-artifacts` | **NOT TAKEN** | Atlas cloud API; replaced by conduit federation |
| `atlas-security` (scans a checkpoint's diff) | **NOT TAKEN**; caretaker owns review | one home per capability |
| `atlas-memory`, `atlas-native-agent`, `atlas-skills`, UI crates | **NOT TAKEN** | out of scope |

## 5. Worktrees, parallel agents, governance

Enforced path (item 491): worktrunk is the one worktree manager and grit is the
one parallel-run coordinator; raw `git worktree` mutations and Orca's own
worktree route are refused. See `docs/WORKTREE-ENFORCEMENT.md`.

- **worktrunk (SHIPPED as tools).** `wt` is wrapped as a tool, not a library: `worktrees_list`, `worktree_create`,
  `worktree_merge`, `worktree_remove`, each shelling out to `wt` with a fixed argv and returning its JSON
  (`src/sessions/mcp.rs:111-119`, `src/sessions/http.rs:281`). Mutations are off unless the server is started with
  `--allow-worktree-write` (`src/sessions/mcp.rs:1-5`). The Session record holds `cwd` and `branch`, so a worktree
  row can be matched by branch - but a branch is not an identity (section 15). `wt` hooks (post-start, pre-merge,
  post-merge) are where a telos gate check runs.
- **grit (PROPOSAL for the claim layer).** The symbol index in telos-harness is already adapted from grit
  (`ATTRIBUTION.md:49`, `telos-harness/src/workspace/index.rs:3`); its lock store and merge queue are what is
  missing. Plugs in below worktrunk: before an agent edits,
  `grit claim <symbols>` for its worktree; a refused claim surfaces as a tool error and a Timeline event.
  Open: grit is tree-sitter at function granularity, keeps claims in SQLite/S3/Azure (we would want them on
  iotadb), and has had no push since 2026-06-14. Evaluate on a two-agent run before committing to it; the
  README's "0 of 50 lost" table is the vendor's own, SYNTHETIC from our point of view.
- **telos (SHIPPED pieces, wiring PROPOSAL).** A `Run` binds a Session id to a work order; every gated tool call
  already yields a digest-chained receipt. The Timeline row would link `session → run → receipts`. Imported
  sessions carry no receipts: `telos-session` states they did not happen under supervision.
- **peregrine ingest (SHIPPED path, hooks PROPOSAL).** pi sessions import today via `telos-session` (29 real pi
  sessions in section 11). `compaction` entries become `kind:"compaction"` records and are counted
  (`compactions`). A checkpoint-on-compaction marker is PROPOSAL.

## 6. Redaction

Write path (SHIPPED): `conduit::privacy::redact_text` = `conduit-redact` (secrets) then `ptyktos-redact` (PII);
an engine error stores `[unscannable: withheld]`. Applied to: session title, commit subject. No transcript body
or tool args are stored in stage 0. Test: a prompt with an AWS-shaped key, a GitHub-token shape and an email
stores `deploy with key [REDACTED] and token [REDACTED], mail [email]` and the raw bytes are absent from the log
file. Known over-redaction on real data: an Operately task id in a title became `[REDACTED]` (entropy layer).
Bodies (stage 2) go through the same function and `conduit_redact::redact_json` for tool args.

## 7. Surface

**MCP (SHIPPED, read-only; `conduit-sessions serve`)**

| Tool | Input | Output |
|---|---|---|
| `sessions_list` | `project?` (cwd prefix), `source?`, `since?`, `limit?` (1-500, 50) | `{total, returned, sessions:[{id, source, session, title, cwd, branch, model, models, day, started_at, last_activity_at, messages, tool_calls, files_touched, usage{input,output,cache_read,cache_write,reasoning,tokens,total,cache_hit_rate}, checkpoints, insertions, deletions}]}` |
| `session_get` | `id` | `{session, usage, checkpoints:[...]}`; unknown id is a tool error |
| `usage_summary` | filters + `group_by` day\|model\|source\|project | `{group_by, sessions, responses, usage, cost_usd:null, rows:[{key, sessions, usage}]}` |

Ingest is a CLI verb (`conduit-sessions ingest FILE [--repo DIR] [--store LOG]`), deliberately not a tool: an
agent holding the MCP server can read the record of what agents did but cannot write it. Unknown tools and bad
arguments are protocol errors (tested).

**Tools now SHIPPED beyond the table:** `events_summary`, `worktrees_list`; `worktree_create/merge/remove` only
behind `--allow-worktree-write` (`src/sessions/mcp.rs:101-119`). **Still PROPOSAL:** `session_comment_add/list`,
`session_diff` (checkpoint → patch), `events_query`.

**HTTP (SHIPPED; JSON, the same handlers as the MCP tools):**
`GET /v1/sessions?project&source&since&limit`, `GET /v1/sessions/{id}`, `GET /v1/sessions/{id}/checkpoints`,
`GET /v1/timeline`, `GET /v1/usage?group_by=day|model|source|project|org|fleet|device|key_id`,
`GET /v1/events/summary`, `POST /v1/events`, `POST /v1/ingest`, `GET /v1/worktrees?repo=` (`src/sessions/http.rs:262-281`).
Auth is one bearer token (`CONDUIT_SESSIONS_TOKEN`); there is no unauthenticated mode and no tenant on the service
itself (`src/sessions/http.rs:3-17`). The SaaS API adds the tenancy: it proxies them at `/v1/agent/*`, replaces any
client `org` with the verified tenant and answers 404 for a by-id read of another tenant's session
(`src/main.rs:2152-2157`; the test router mirrors them at `2041-2046`; `src/agent_sessions.rs:1-15`). The response shapes equal the MCP structured content so
the GUI and agents see the same thing. Comments and diff routes remain unbuilt.

## 8. GUI (the mapping is PROPOSAL; the measured state is 2026-12-11)

Measured: the GUI has a Timeline page and a Usage page, and reads neither the session record nor its usage roll-up.
The Timeline page lists agent-runtime agents and calls the agent's own event timeline
(`web/src/lib/agents.ts:361,368-373`; `web/src/routes/(app)/timeline/+page.svelte:8,33`). The Usage page reads the
metered usage snapshot and the wallet balance (`web/src/routes/(app)/usage/+page.svelte:31-34`). The nav marks
Timeline as existing on the conduit sessions service, and Source control and Conduit as not existing, needing a
worktrunk & grit service and the telos conduit architecture (`web/src/lib/nav.ts:134-158`). The SaaS API already
proxies the record at `/v1/agent/*` (`src/main.rs:2152-2157`); the GUI calls none of it.

Design source: the two Atlas references, OpenPencil pages 20-28/70-76 (**not read**, see section 12), tokens from
webfold-website `brand/tokens.css`. Rust stays in the service; Svelte only renders.

| View | Data | Mapping |
|---|---|---|
| Timeline | `sessions_list`, grouped by `day` client-side | day header + total tokens; row: agent, model, project, title, checkpoints, +/- lines; open pane: transcript body (stage 2), tool calls collapsed, comments |
| Usage | `usage_summary` | tiles: Tokens=`tokens`, Sessions, Messages, Cache hit=`cache_hit_rate`; Input/Output/Cache read/Cache write split; tokens by day per project = `group_by=day` + `project`; table = `sessions_list`; Cost/Efficiency strip needs the price table (cost_usd is null, never a guess) |
| Session review + comments | `session_get`, comments | anchored comment on a tool call (Atlas's "bump.sh" example) |
| Diff review | checkpoint patch → #44 renderer | |
| Worktree board | `worktrees_list` + sessions | extends the #38 Agents board |

## 9. Observability across keys, fleet, org, devices

**shinzo-ts decision.** MIT, TypeScript, last push 2025-12-08. It wraps an MCP server and emits OTel: a span per
`tools/call` with `mcp.session.id`, `mcp.method.name`, `mcp.tool.name`, `mcp.request.id`, `error.type`;
histograms `mcp.server.operation.duration` and `mcp.server.session.duration`; a PII sanitizer; sampling; OTLP
export (`src/telemetry.ts`, `src/instrumentation.ts`). **Take the attribute vocabulary, not the code.**
conduit is the one hop every federated call crosses, so the instrumentation belongs there in Rust, with no
per-server SDK.

**Event model (PROPOSAL).** One OTel-shaped event per request, tool call and model response, as an `iotadb-log`
entry `{"t":"event", ...}`:

```
ts, trace_id, span_id, parent_span_id, name (mcp.tools/call | gen_ai.response | gateway.request),
duration_ms, status, error_type,
key_id, org, project, device, agent, fleet, session ("{source}:{session}"),
mcp.tool.name, mcp.method.name, gen_ai.request.model,
usage{input,output,cache_read,cache_write}, cost_usd?
```

`key_id` is an id, never the key. Roll-ups are folds keyed by any subset of `(key_id, fleet, org, device,
project, agent, model, day)`; they are the same `usage_summary` with more `group_by` values. Where the event
and a session record disagree on tokens, the gateway event (the billed hop) wins and the session record is the
agent-side view; the doc's join with Webfold billing (OpenMeter usage + wallet, once item 9 lands) is by
`key_id` and day. Join is PROPOSAL; nothing here is built.

## 10. Deployment

The dev stack (`deploy/dev/stack.json`, `webfold-devstack`, meshd dialkeys, 0600 slots) belongs to the SaaS API, so
this document does not edit it; the HTTP routes are already proxied there (section 7). What remains is deployment
of the sessions service itself: register `conduit-sessions serve` as a **stdio upstream of the conduit service**
(conduit federation already launches stdio upstreams), with `CONDUIT_SESSIONS_LOG` pointing at a file under the
stack's state dir, and ingestion as a stack job (`telos-session import --out - | conduit-sessions ingest
/dev/stdin --repo <dir>`). The service's bearer token is generated into a slot by the stack. No other secret is
needed.

## 11. Evidence for stage 0

Tests (box-run, `cargo test -p conduit --test sessions_it`): 5 pass (fold + idempotence + durability; trailer
checkpoints with exact +/- lines against a real git repo; MCP list/get/usage over the real protocol incl. no
write tool; redaction in title and raw log bytes; secret layer vs PII engine). `conduit-redact`: all lifted
tests pass. telos: 13 pass in `telos-session` (3 new, SYNTHETIC fixtures, labelled). Fixture:
`tests/fixtures/sessions/SYNTHETIC-two-sessions.canonical.jsonl`.

Real run on this machine (read-only; the 61 newest sessions under 15 MB from the last 10 days, piped
`telos-session import --out - | conduit-sessions ingest /dev/stdin`, no intermediate file; 60 ingested, 0 failed):

| | value |
|---|---|
| sessions | 60 (31 claude-code, 29 pi) |
| model responses with usage | 17,134 |
| input / output | 180,559,990 / 12,738,390 |
| cache read / write | 5,395,094,240 / 6,622,238 |
| cache hit rate | 96.6% (claude-code 98.8%, pi 96.4%) |

Quality check against an independent `jq` computation (group by `message.id`, last usage) on one real Claude
Code session snapshot: responses 73, input 146, output 65,674, cache_read 10,450,691, cache_write 211,456;
store: identical on all four. Speed: the full 60-session pipeline ran in well under a minute (not timed
separately). Baseline for tokens-per-session: the jq computation above. Atlas has no number to compare against
(it cannot ingest pi sessions).

## 12. Not read / not verified

- OpenPencil pages 20-28 and 70-76 and webfold-website#14: not opened (no fetch attempted in this run).
- Operately (projects-tas MCP): not used; no tasks created or commented.
- webgui Agents board/canvas (#38) and the Annotations & replay page: only #44's body was read.
- `ref-atlas-timeline.png`: not viewed in this run (usage screenshot was). Timeline mapping in section 8 is
  from the task text and Atlas's `CONTEXT.md`, not the picture.
- Not built: comments, session diff, GUI consumption of the record, production deployment of the sessions service.
  Worktree tools and HTTP routes are in the tree since 2026-12-11 (section 7). No screenshots exist.
- Nix/crane gates, clippy and `cargo fmt` were not run on conduit here; the earlier lane's limits stand.
- conduit is its own workspace with its own lock (`conduit/Cargo.lock`); the root lock does not cover it.

## 13. The workflow model the product owns

The unit is one agent session, and it owns one branch, one worktree and one pull request. The session's events are
recorded against that branch, and the review and merge of its pull request are recorded as a telos decision.

| Term | Meaning in this model | Where it lives today |
|---|---|---|
| Session | one harness conversation's transcript, id `{source}:{session}` | conduit `SessionRecord` (`src/sessions/fold.rs:35-40`) |
| Branch | the git ref the session's commits land on | a field copied from the transcript (`src/sessions/fold.rs:46, 132-136`) |
| Worktree | the checkout the branch is in, addressed by branch | worktrunk (`README.md:45`), listed by conduit (`src/sessions/http.rs:281`) |
| Pull request | the numbered review unit from the branch into the default branch | a `conduit-completion` binding (`src/task_bus/completion.rs:23-53`) |
| Decision | the receipt for a review or merge: state observed, checks, merge commit, canonical hash | the completion log; the shape is `DecisionReceipt` (`telos-receipt/src/receipt.rs:45-67`) |

The one-to-one is an ownership rule, not an observation. A session starts with its own branch, worktree and pull
request. A second session joins an existing one only by an explicit reference - a reviewer session names the pull
request it reviews - never by inference from a shared directory or a shared branch. No layer records such a
reference today (section 15).

Owning the model buys three answers from records instead of memory: the Timeline can say which pull request a
session produced and whether it merged; Usage can attribute cost to a workflow (a branch and its pull request), not
only to a model; and a merge is audited by a receipt, not by the merge button.

## 14. The measured surface

Read on 2026-12-11 from the checked-out repositories; every row cites the file and line that carries the claim.

### 14.1 The agent runtimes: atlas, peregrine

**atlas** (webfold-ai/atlas, the desktop app). The shape: a per-project SQLite record of agent sessions, messages,
tool calls, edits and checkpoints. A checkpoint is a `(Session, commit)` pair carrying the branch, the git author,
the patch id and a link state (`crates/atlas-checkpoint/src/schema.rs:547-584`). Commits are observed by watching
refs, not intercepted by a hook (`crates/atlas-checkpoint/src/lib.rs:40-43`); the commit walk advances a
per-project cursor only after its rows are durably written (`schema.rs:585-600`); a rewrite re-points a checkpoint
at the same change by patch id (`src/checkpoint.rs:569`, `schema.rs:551-554`). The importer reads Claude Code JSONL
from the Claude projects directory only (`src/import.rs:7, 136`), and an imported transcript gets no branch and no
checkpoints because it is read long after the fact (`src/import.rs:540-543`). Its git module resolves the main
worktree and every worktree path of a repository (`src/git.rs:237-262`) and reads the current branch
(`src/git.rs:305`), but only to scope the commit walk: a session is not bound to a worktree. Its GitHub client's
documented work includes opening a pull request (`crates/atlas-gh/src/lib.rs:37`), and the checkpoint table has no
pull-request column.

**peregrine** (the harness; `crates/peregrine-harness`). The shape: its state lives outside the repository, under
the user's peregrine directory by default (`crates/peregrine/crates/engine/src/lib.rs:108`), with PR checkouts as
worktrees under it (`crates/peregrine/crates/engine/src/repos.rs:129`, `.peregrine/commands/review-prs.md:44`). Its
checkpoints are memory history refs under `refs/memoryfold/`, written from a captured JSON blob
(`crates/native/src/lib.rs:194-195`), not git branches. A session is a closed-form row in the in-process store
(`crates/native/src/lib.rs:244-280`), projected into the `agent_sessions` ontology (`src/ontology.rs:5-11`,
`crates/native/src/lib.rs:184-189`). It records what the agent said, remembered and ran; it records no branch of
its own, and its only worktree is the PR checkout directory.

### 14.2 The worktree and claim layer: worktrunk, grit

**worktrunk** (fork of max-sixty/worktrunk). The shape: one worktree per branch, addressed by branch name with
paths from a configurable template (`README.md:45`). Hooks cover create, merge and remove
(`src/cli/mod.rs:1641-1643`), and `wt merge` is a pipeline: commit, squash, rebase onto the target, pre-merge
hooks, fast-forward merge, pre-remove hooks, cleanup, then post-remove and post-merge
(`src/cli/mod.rs:1519-1526`). `wt list --full` can show a branch's pull request and its comments
(`src/cli/mod.rs:742-743`), but worktrunk stores no pull-request state. It has no session id, no task id and no
record of which agent ran in a worktree.

**grit** (fork of rtk-ai/grit). The flow: claim AST symbols, work in a per-agent worktree, then done = auto-commit,
rebase on main, merge (`README.md:71-73`). A claim is keyed by symbol and a caller-supplied agent string, in
SQLite, Azure Blob or S3 (`src/db/sqlite_store.rs:9`, `Cargo.toml:15-18`). Merges are serialized by a file lock
(`README.md:73`, `src/git/mod.rs:132-133, 278`); the rebase runs inside the agent worktree, aborts on failure and
falls back to a direct merge (`src/git/mod.rs:218-237`); `done` releases the locks after the merge attempt
(`src/cli/mod.rs:890-913`). It coordinates symbols and agent names, not sessions, pull requests or reviews.

### 14.3 The record and the decision: telos, conduit

**telos-hook** stamps the commit with the session that produced it: `commit-msg` appends `Session-Id` and `Agent`
from the first non-empty of the telos, pi, Claude Code or Codex session id (`telos-hook/src/main.rs:7, 13-19,
265-267`), and always exits 0, so a missing trailer never blocks a commit (`telos-hook/src/main.rs:371`).

**telos-session** is the one transcript parser: it imports pi, Claude Code, opencode and codex into
`telos.session.v1` and exports back (`telos-agent/src/bin/telos-session.rs:1-29, 50`).

**telos-harness** keys a harness by task and repository and stores it outside every repository
(`conduit/src/harness.rs:1-40`). `harness completion bind` persists the task/repo's owner-approved pull requests
and acceptance criteria through conduit, and `completion reconcile` backfills current GitHub state
(`telos-hook/src/harness.rs:43-45`); the transport is `conduit-completion`
(`telos-hook/src/harness/completion.rs:22-57`).

**conduit-completion** is the pull-request lifecycle record. A binding names pull requests, required paths,
required checks, measurements, an optional measured run revision, and whether the owner authorized completion
(`conduit/src/task_bus/completion.rs:23-53`). It observes current remote state and decides `delivered` only when
every active pull request is merged into the current default branch with its merge SHA reachable from the tip,
every required path is covered and every required check succeeded (`completion.rs:143-183`). The dispositions are
`delivered`, `open_follow_up`, `superseded` (an explicit owner decision, never inferred from a closed PR) and
`closed_unmerged` (`completion.rs:151-166`). It writes a status only when the binding says `allow_complete:true`
(`completion.rs:598`). Its log is an iotadb log keyed by task and repository, with an intent record before the
remote mutation and a read-back receipt after (`completion/README.md`, "Auth, receipts, human overrides").

**conduit sessions** is the session record: append-only iotadb-log entries for sessions, checkpoints and events,
folded to the current view (`src/sessions/store.rs:1-10`). A checkpoint is a commit carrying the `Session-Id`
trailer (`src/sessions/checkpoint.rs:1-12`). The HTTP service exposes the record (`src/sessions/http.rs:3-12,
262-281`) with one bearer token and no tenant of its own (`http.rs:15-17`); the MCP server exposes reads, and
worktree mutations only behind `--allow-worktree-write` (`src/sessions/mcp.rs:1-5, 101-119`). Cost comes from a
data table with the unpriced reported, never guessed (`src/sessions/pricing.rs:1-8`).

### 14.4 The product surface: the SaaS API, the GUI

**The SaaS API** proxies the record at `/v1/agent/*` (`src/main.rs:2152-2157`; the test router at `2041-2046`), authenticates the
caller, pins the tenant (any client `org` is replaced) and returns the service's body and status unchanged
(`src/agent_sessions.rs:1-15`). `/v1/agent/usage` is the agent-side Usage dashboard; `/v1/usage` is metered API
usage (`src/agent_sessions.rs:221`).

**The GUI** has a Timeline page and a Usage page, and reads the agent-session record on neither. The Timeline page
lists agent-runtime agents and calls the agent's own live event timeline
(`web/src/lib/agents.ts:361, 368-373`; `web/src/routes/(app)/timeline/+page.svelte:8, 33`). The Usage page reads
the metered usage snapshot and the wallet balance (`web/src/routes/(app)/usage/+page.svelte:31-34`). The nav marks
Timeline as existing on the conduit sessions service, and Source control and Conduit as not existing, needing a
worktrunk & grit service and the telos conduit architecture (`web/src/lib/nav.ts:134-158`). Its own agent-surface
document lists a per-agent worktree, pull request and CI status as not built because the agent has neither field
(`docs/agent-surface.md:25-26`).

## 15. Where the workflow breaks

| Step | The record that should carry it | Today | Break |
|---|---|---|---|
| Session → branch | the branch the session actually ran on | a field copied from the transcript, last non-empty wins (`src/sessions/fold.rs:46, 132-136`) | nothing verifies it; two sessions can report one branch; a session that switches branch keeps only the last |
| Branch → worktree | worktree id on the session and session id on the worktree | worktrunk addresses a worktree by branch (`README.md:45`); conduit lists them (`src/sessions/http.rs:281`) | neither side carries the other's identity; a worktree can host any number of sessions |
| Commit → session | the `Session-Id` trailer | stamped best-effort and never blocking (`telos-hook/src/main.rs:7, 371`); conduit reads it (`src/sessions/checkpoint.rs:1-12`) | a commit without the trailer belongs to no session; Atlas infers by refs and refuses for imported sessions (`crates/atlas-checkpoint/src/lib.rs:40-43`, `src/import.rs:540-543`) |
| Commit → pull request | PR number on the checkpoint or the session | Atlas can open a PR (`crates/atlas-gh/src/lib.rs:37`) but the checkpoint has no PR column (`schema.rs:547-584`); worktrunk displays a PR (`src/cli/mod.rs:742-743`) but stores none | no record anywhere links a PR to a session or a checkpoint |
| Pull request → review | approvals, unresolved threads, requested changes | the completion binding checks required checks and merged state (`src/task_bus/completion.rs:42-53, 143-183`) | a review is visible only if a required check or the merge state reflects it |
| Merge → receipt | a telos decision receipt for the merge | the completion decision is a note plus a decision SHA in an iotadb log, and an Operately status only when authorized (`completion.rs:523-598`) | `DecisionReceipt` exists with a canonical hash (`telos-receipt/src/receipt.rs:45-67`) but no merge path emits one; `WorkOrder` has scope, steps and outcome class and no branch or PR field (`telos-workorder/src/lib.rs:114-150`) |
| Record → GUI | the session, usage and source-control routes | the routes exist and are proxied (`src/sessions/http.rs:262-281`, `src/main.rs:2152-2157`) | the GUI reads a different source for both pages (`web/src/lib/agents.ts:361`; `web/src/routes/(app)/usage/+page.svelte:31-34`) and the source-control page does not exist (`web/src/lib/nav.ts:143-149`) |
| Worktree → pull request | a PR for the branch | `wt merge` merges locally into the target (`src/cli/mod.rs:1519-1526`); grit merges into the main worktree (`README.md:73`) | a local merge has no PR, no review and no merge receipt |

## 16. Layering: which repository owns which step

| Step | Owner | What it owns | What it must not own |
|---|---|---|---|
| Worktree and branch lifecycle | worktrunk, wrapped by telos-harness (`telos-harness/src/worktrees.rs:15, 186-230`) | create, list, merge, remove, hooks | session records, pull-request state |
| Symbol claims (optional) | grit | symbol locks, the serialized local merge | the record of who ran what |
| Transcript and memory at the runtime | peregrine; atlas on the desktop | what the agent said, remembered, edited | the canonical record |
| Canonical transcript | telos-session | one parser for every harness | the store |
| Commit identity | telos-hook | the session trailer | what the session did |
| Session, checkpoint and usage record | conduit sessions | ingest, fold, query, MCP and HTTP | pull-request decisions |
| Pull-request lifecycle and merge reconciliation | conduit completion | bind, observe GitHub, decide, receipt | creating PRs or merging them |
| Decision receipt | telos-receipt for the shape; the completion log is today's record | a hashed, append-only decision | the pull-request state itself |
| Product API and tenancy | the SaaS API | authentication, tenant pinning, proxy | a second record |
| GUI | the GUI repository | rendering the record | holding state the service does not |

The rule is one home per capability: conduit federates the others instead of re-implementing their policy
(`conduit/src/harness.rs:1-12`). A join between two records belongs in the read path of the record that is being
shown, not in a second writer.

## 17. Thin first slice (build brief)

The smallest end-to-end path that proves the ownership model. The path is one session, its branch, its worktree,
its pull request and its merge decision shown together on the Timeline, read-only, on the dev stack.

1. Ingest one session with its repository so checkpoints link: `conduit-sessions ingest FILE --repo DIR`
   (`src/bin/conduit-sessions.rs:1-8`).
2. Carry the task on the session: add `task_id` to `Attrs` and `SessionRecord`, read from `TELOS_TASK_ID` at ingest
   (`src/sessions/fold.rs:26-30, 34-69`). This one field makes the join exact; a branch name is not an identity.
3. Join the worktree: `GET /v1/worktrees?repo=DIR` (`src/sessions/http.rs:281`) returns worktrunk's JSON for the
   repository; match its branch to `SessionRecord.branch`.
4. Bind the pull request once, against the owner-approved criteria:
   `telos-hook harness completion bind --binding binding.json` (`telos-hook/src/harness.rs:43-45`) with `task_id`,
   `repo`, `pulls:[{number}]`, `required_paths`, `required_checks` and `allow_complete:false`.
5. Reconcile: `telos-hook harness completion reconcile` returns the decision from current GitHub state
   (`conduit/src/task_bus/completion.rs:523`).
6. Expose it beside the session: one new read route, `GET /v1/sessions/{id}/source-control`, in the sessions
   service, returning `{branch, worktree:{path, head}, pull:{number, state, checks}, decision:{state, sha, at}}`
   read from the completion log for the session's task and repository. It is a join, not a second record, and it
   writes nothing.
7. Proxy it: `GET /v1/agent/sessions/{id}/source-control` beside the existing routes (`src/main.rs:2152-2157`),
   with the same tenant pinning (`src/agent_sessions.rs:1-15`).
8. GUI: one strip in the Timeline page's session pane (`web/src/routes/(app)/timeline/+page.svelte:120-213`) reading
   that route, and the Usage page's existing breakdown list gains the agent dimension from
   `GET /v1/agent/usage?group_by=source` (`web/src/routes/(app)/usage/+page.svelte:20-21`;
   `src/agent_sessions.rs:221`). No new page; `/source-control` stays out of this slice.

Acceptance: one real session shows a worktree path that exists, a pull-request number GitHub returns, and a decision
of `open_follow_up` before that PR merges and `delivered` after it merges into the default branch. The receipt is the
completion log's decision SHA and read-back, not the UI's word.

Not in the slice: comments on a diff, a diff renderer, worktree mutations from the GUI, write access from an agent,
review-approval tracking, a full `DecisionReceipt` emission.
