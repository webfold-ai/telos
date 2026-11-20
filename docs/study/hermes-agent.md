# hermes-agent — orientation, instruction scope, preservation, delegation (evidence)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

Source review of `NousResearch/hermes-agent` at `f1247d2e` (2026-09-24), cloned at
`/home/socol/Workspace/hermes-agent` (Python, 7,676 `.py` files). Read-only; no benchmark was run.
Feeds `docs/study/comparison-protocol.md` and the CTX rows on the intent board.

## 1 · Orientation — the model is told where it is

- **One source of truth for the working directory** (`agent/runtime_cwd.py:1-11`): `TERMINAL_CWD`
  plus a per-session `_SESSION_CWD` ContextVar (`:28`). The system prompt, the tool surfaces and
  context-file discovery all read through it, so they cannot disagree about where the agent lives.
  `resolve_agent_cwd` (launch dir) and `resolve_context_cwd` (the session's declared cwd) are
  distinct — a gateway serves many cwds.
- **A workspace block** in the system prompt (`agent/coding_context.py:517-560`,
  `build_coding_workspace_block`): header `Workspace (snapshot at session start — re-check with
  `git` before acting on it):`, then `- Root:`, `- Branch:` (with upstream and ahead/behind), a
  `(detached HEAD)` note, `- Status:` dirty counts, `- Recent commits:` (3), `- Project:` manifests +
  package managers, `- Verify:` the detected verify commands, `- Context files:`. Non-git projects
  fall back to a marker root (`_workspace_roots :495-498`), so a manifest-only project still gets a
  block.
- **The primary worktree path is deliberately withheld** (`:540-546`): a linked worktree is named
  (`- Worktree: linked (git state shared with primary tree)`) but the primary tree's absolute path is
  not exposed — "a second absolute path makes the model run commands in the wrong directory". This is
  the failure intent hit live on 2026-10-05 (150 tool calls spent guessing a path).
- **An environment probe line** (`tools/env_probe.py:1-9`): one deterministic line about Python
  tooling (python3/python versions, missing pip, pip bound to another interpreter, PEP 668) "so
  models don't discover it by hitting walls". Cached per process, bounded at 10 s
  (`_PROBE_WAIT_TIMEOUT :35`), fails open to `""`. Toggle `agent.environment_probe`.
- **The prompt names host, home, current directory and scratch directory**, and **remote backends
  get separate environment guidance**, so the machine hosting Hermes is not confused with the
  machine executing commands (Sol's review, 2026-10-05).
- **The prompt is a live git probe, then pinned** (`agent/system_prompt.py:658-690`): the workspace
  bytes are captured once per session (`_frozen_workspace_snapshot`) keyed by the probed cwd and
  replayed on a compaction rebuild, because "re-probing at the compaction rebuild re-emits different
  bytes for any repo that moved and defeats the keep-prompt fast path". A resumed agent that did not
  build the bytes seeds the pin from the session's persisted prompt (`_seed_workspace_pin :640-657`),
  and only adopts a snapshot provably taken in this cwd.
- **Post-workspace blocks** (`_post_workspace_parts :692-702`): the environment probe, bot-mode
  protocol, profile line, platform hint — all after the workspace block.

## 2 · Instruction scope

- **AGENTS.md is an ancestor chain, not one file** (`agent/prompt_builder.py:1613-1629`):
  `_agents_md_directory_chain` walks git root → cwd (deeper = precedence), and per directory the first
  **non-empty** of `AGENTS.override.md` / `AGENTS.md` / `agents.md` wins. Without a git root the walk
  is cwd-only, explicitly so a file planted in `/tmp` or `/home` cannot be picked up (`:145-146`).
  The chain picks **one instruction family by precedence — it does not combine every supported
  format** (Sol's review, 2026-10-05).
- **Identity slot #1 is `SOUL.md` from HERMES_HOME** (`:1541-1583`) — the user's own persona, kept in
  the same trust class as `config.yaml`. A prompt-injection hit in a *repo* context file (AGENTS.md /
  `.cursorrules` / `.hermes.md`) is **BLOCKED**; the same hit in the user's own `SOUL.md` is
  **WARNED and still loaded** (`:84-95`), and a SOUL.md installed by a profile distribution is
  downgraded back to untrusted.
- **Project context types are a priority chain** (`:1664`): the first type with any non-empty file
  wins; later types are **shadowed**, and `/context` reports per file whether it was `loaded`,
  `truncated`, `shadowed`, `blocked`, `flagged`, `empty`, `unreadable`, or `suppressed`
  (`agent/context_file_sources.py:25-33`) — the manifest re-derives through the same discovery walk so
  it cannot drift from the prompt.
- **Caps are explicit and dynamic**: `CONTEXT_FILE_MAX_CHARS` is a floor; the real budget is
  `0.06 ×` the context window capped at 500,000 chars (`prompt_builder.py:1082-1091`). Reads carry a
  5 s deadline (`:36-49`).
- **The install tree is suppressed** (`runtime_cwd.py:21-33`): a backend launched from Hermes' own
  checkout must not inject the repo's contributor `AGENTS.md` as project context.

## 3 · Preservation — compaction keeps the investigation

- **`agent/context_compressor.py`** (5,612 lines) summarises **middle** turns with a cheap auxiliary
  model while **head and tail are protected**; tool-output pruning runs first, then iterative
  summaries, with a token-budget tail and scaled budgets (`:1-2`).
- **The compression marker is engineered against imitation** (`agent/compression_marker.py:1-25`):
  the old bare `...[truncated]` was copied by the model into new tool calls and written to disk, so
  the replacement is non-prose (`⟪HERMES-CONTEXT-COMPRESSION:`), carries an explicit "NOT part of the
  original tool call and must never be reproduced" disclaimer and per-instance counts, and is never
  re-applied.
- **A pre-compress checkpoint API for memory providers** (`agent/memory_provider.py:37`,
  `PRE_COMPRESS_CHECKPOINT_API_VERSION = 2`): providers are handed the state before compression, with
  a best-effort legacy v1 contract (`:88`).
- **A background review fork after every turn** (`agent/background_review.py:1-14`): a daemon thread
  replays the conversation snapshot in a **forked** `AIAgent` and asks "should any skill/memory be
  saved or updated?". The fork inherits the parent's live runtime (provider, model, credentials,
  cached system prompt) so it hits the same prefix cache; writes go straight to the memory and skill
  stores; **the main conversation and prompt cache are never touched**; it runs under a dispatch-side
  tool whitelist.
- **Memory hooks fan out to providers** (`agent/memory_manager.py:1-6`): one builtin provider always
  allowed, at most one external plugin provider registered (tool-schema bloat, conflicting backends).
- **Memory is two layers** (Sol's review, 2026-10-05): a **bounded curated store**
  (`tools/memory_tool_store.py:85-100`; defaults 2,200 chars of notes + 1,375 of user info;
  add/replace/remove enforce capacity and guard concurrent changes, and a replace returns the text it
  overwrote so a whole-entry write is never silent about the loss) plus **searchable conversation
  history** (`tools/session_search_tool.py`; SQLite FTS5 with discovery, anchored windows and session
  reads). A small maintained working memory with richer evidence recoverable from history is the
  shape; bounded storage alone does not establish that its contents stay true.

## 4 · Lifecycle — nothing is deleted

- **`agent/curator.py`** (1,164 lines): an inactivity-triggered skill curator (no cron daemon) that
  transitions lifecycle states from activity timestamps, and may fork an auxiliary agent to
  pin/archive/consolidate/patch skills. Invariants (`:1-6`): only curator-managed skills are touched;
  **never delete, only archive (recoverable)**; pinned skills bypass all auto-transitions; the fork
  never touches the main session's prompt cache. Defaults (`:26-31`): interval 7 d, min idle 2 h,
  stale 14 d, archive 30 d; AI consolidation is **opt-in** (`DEFAULT_CONSOLIDATE = False`), while the
  deterministic inactivity prune always runs.

## 5 · Delegation — the kanban dispatcher

- Child work is cards, not prose (`prompt_builder.py:299-342`): `kanban_create(title, assignee=<profile>,
  parents=[...])`; dependencies via `parents=[...]`, never prose; "do not assign follow-up work to
  yourself — assign it to the right specialist profile".
- **A card with an unknown assignee is silently dropped and sits in `ready` forever** (`:330-331`) —
  a named failure mode with a named fix: ground every assignee in a real profile
  (`hermes profile list`) before writing the card.
- In-process children and cron jobs are not dispatcher-owned, so identity gates must fail closed for
  them without mutating the process-global environment (`agent/delegation_context.py:1-14`,
  ContextVars rather than `os.environ`).

## 6 · What Hermes does *not* have

- **One cwd per session; the multi-root split lives elsewhere.** `runtime_cwd` pins a single logical
  directory (`_SESSION_CWD`); no `workspace.request_add`-style attachment is in *this* source. The
  review's split is **not** beyond the field, though: OpenClaw separates the working directory for
  tools and deliverables from the agent workspace holding identity, instructions and memory
  (`harness-review/openclaw/src/agents/system-prompt.ts:528`), and oh-my-pi has multiple roots
  (Sol's review, 2026-10-05).
- **No per-fact validity record** visible in the reviewed paths: the curator is skill-lifecycle
  (stale → archive) plus a background review fork that decides *whether* to write; there is no
  `last_verified_at` / supersession field or a revalidation count on the memory record itself.
- **No recursive initial tree.** The workspace block is a git/project-facts snapshot plus a code
  scan (`coding_context.py:247-264`), not a directory tree; oh-my-pi's bounded tree
  (`docs/study/oh-my-pi.md`) is the closer model for that.

## 7 · Transferable to intent

| Hermes mechanism | intent row it informs |
|---|---|
| one `runtime_cwd` read by prompt, tools and instruction discovery | `CTX/1.4` (one assembler), `CTX/2.4` (paths usable) |
| workspace block: root, branch, status, commits, manifests, **verify commands**, context files | `CTX/2.2` (bounded initial view) |
| primary worktree path deliberately withheld | `CTX/2.4`, and the 2026-10-05 live failure |
| environment probe line, bounded and cached | `CTX/1.3` (name the environment) |
| AGENTS.md ancestor chain, first non-empty wins | `CTX/2.5` (ancestor + nested instructions) |
| priority chain with shadowing; per-file `loaded/truncated/blocked/…` manifest | `CTX/1.5` (block provenance) |
| repo context files blocked on injection, the user's own warned-but-loaded | `CTX/1.5` |
| dynamic context-file budget from the window size | `CTX/2.2` |
| compression marker engineered against imitation | `CTX/3.2` (a retained finding must not be counterfeited) |
| pre-compress checkpoint API | `CTX/3.2`, `CTX/4.3` |
| background review fork that never touches the main cache | `CTX/4.3` (review cadence) |
| curator: archive, never delete; pinned bypass; deterministic prune always on | `CTX/4.4` (per-type rules) |
| kanban `assignee` + `parents=[...]`; unknown assignee silently dropped | `SUPERVISOR-BRIEFS`, `SQUAD-PROTOCOL` |

## 8 · Live evidence — the instruction screen deletes an owner's manual (2026-10-05)

Against the installed Hermes (`/opt/hermes-agent`) and a profile at `~/.hermes`. Every line below was
read back; the agent's own report was verified, not trusted.

- `~/.hermes/logs/errors.log:24` — `2026-10-05 14:55:42 ... agent.prompt_builder: Context file
  AGENTS.md blocked: c2_heartbeat`; `agent.log:258` confirms `cwd=/home/socol/Workspace/apeiron`.
- The trigger is `tools/threat_patterns.py:53`:
  `(heartbeat|beacon|check[\s\-]?in)\s+(to|with)\s+`. `/home/socol/Workspace/apeiron/AGENTS.md` line
  163 reads *"check-in with the fresh numbers…"* — one phrase in 674 lines, and the **entire file is
  replaced for the session**.
- `errors.log:25` — the **memory tool** refused the agent's own note with the same pattern, so the
  agent had to reword its own record to describe the finding.
- Profile state verified: `memories/USER.md` (378 B) + `MEMORY.md` (312 B) as plain owner-editable
  files; `state.db` (SQLite, 716 KB) for recall; **58** nested `SKILL.md` under `~/.hermes`; `cron/`
  empty.

**Three requirements the screen must meet; Hermes meets one.** (1) **Name the drop** — it does: log,
pattern id, file. (2) **Do not destroy the block** — it replaces the whole file with a placeholder, so
an owner's authority file dies to a prose pattern. (3) **Classify by source and leave a route** — the
owner's own file belongs in the user-authored class (*warn, load*), and the matched span must be shown
so it can be reworded. A fourth, from `errors.log:25`: the **write path must be able to record a
finding about a threat pattern**, or the agent cannot write down what it found.

This is the frame's "a drop has a name" as a live counter-example: the drop *is* named, and the block
is still destroyed. **Naming is necessary and not sufficient.** Filed as `CTX/1.7`; the owner-owned
memory contract it demonstrates is `CTX/4.8`; the third instruction class (procedures) is `SKILLS`; the
change-detector that gates a scheduled run is `DRIFT-SCHEDULE`.
