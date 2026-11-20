# W45 — The context plane: one entrypoint for retrieval, pruning and injection

Status: filed with its first slice (T1). This brief is the wave contract and is not edited after
dispatch (`docs/ROADMAP.md` §1, `AGENTS.md` §Brief); measured results go in the closure record.
Parent: Operately task `context-plane-reconcile-HG42rsyx9uztkEq92ShG7w` (Space Ptyktos), owner
order 2026-10-05. RFC 2119/8174 (`docs/RFC-KEYWORDS.md`). The full inventory, with file:line and
live/dead evidence for every mechanism, is the Operately document linked from that task.

## Goal

Before W45 no runtime puts retrieved memory into an agent's prompt: of the inventoried
mechanisms, the only live injection is a Claude Code SessionStart rules script. The Pi memory
extension writes every row with the tool name `undefined` (it reads `event.tool`; pi 0.86 sends
`toolName`) and its recall only notifies the operator. Pi's compaction and distill extensions are
dead (no `session_end` event; `distill` not exported by the deployed native module). headroom is
unbuilt in its fork, and memoryfold-mcp is uncommitted. Memory is written through four paths
into three incompatible stores, and compaction is implemented five times.

W45 makes intent own the context plane with ONE entrypoint, `intent context`, that every runtime
adapter calls:

| Concern | The one home | Duplicates to delete (residuals below) |
|---|---|---|
| Retrieval | memoryfold-mcp `memory_recall` + `doc_search` (PageIndex tree walk), reached over stdio MCP | Pi napi `memoryRecall` (sangdb token count); `ptyktos` CLI recall; memfold CLI |
| Memory write | memoryfold-mcp `memory_record` (one journal, `$MEMORYFOLD_STORE`) | Pi `.ptyktos/memory.kvlog` writer; memfold `~/.memoryfold`; `intent-core` memory store (see R4) |
| Pruning | headroom `compute_optimal_k` (information-saturation knee), lifted unchanged into `crates/intent-context/src/sizer.rs` | the fork's `adaptive_sizer.rs`; the W39 copy once W39 merges |
| Injection | one adapter per runtime calling `intent context` | `ptyktos-memory.ts` session_start recall; `session-rules.sh` memory grep |

intent never reads the memoryfold journal itself: the store process owns its format, so there is
no second owner to drift. This is why retrieval goes through the MCP wire and not an in-process
dependency (the only GitHub commit with the doc tree, memoryfold `3b1aba1`, carries absolute path
dependencies and floating GitLab branches and cannot be pinned).

## I-W45-T1 — `intent context` and the Pi and Claude Code adapters

```text
I-W45-T1 — first vertical slice of the context plane
Goal: `intent context --task T` returns a retrieved, headroom-sized, token-budgeted pack; Pi
  injects it at before_agent_start and Claude Code at UserPromptSubmit.
Files owned: crates/intent-context/** ; crates/intent-cli/src/context_cmd.rs ; the `context`
  arm and module line in crates/intent-cli/src/main.rs ; crates/intent-cli/Cargo.toml (one dep) ;
  Cargo.toml (one member) ; crates/intent-harness-adapters/pi/intent-governance.ts
  (contextPack + one line in before_agent_start) ; this brief.
Interface: new crate intent-context: Retriever, Candidate, PackPolicy, Sizing, Pack, build_pack,
  mcp::McpRetriever, eval::{locomo, run_locomo}.
Exposure: Pack.sized < Pack.pool is the counter that proves the sizer fired; Pack.tokens is
  what was injected.
Endpoints: tokens injected per pack; recall of gold evidence in the pack; ms per pack.
TDD: crates/intent-context/tests/pack.rs (fake retriever), sizer parity tests carried from the
  fork, eval::tests::locomo_parse_orders_sessions_and_drops_adversarial.
Falsifiable control: negative_control_without_the_sizer_every_duplicate_is_kept: with the sizer
  replaced by a fixed k = pool, every near-duplicate is kept; the adaptive arm MUST prune.
  The eval runs a third arm (unsized_pool_control) on the held-out set for the same purpose.
Proof: none.
Out of scope: deleting the duplicates (residuals R1–R5); Codex and Orca adapters (T2); doc
  indexing policy (which documents are indexed is the store's, not the pack's).
Done: fmt + clippy -D warnings + tests green on intent-context and intent-cli; LoCoMo numbers
  for the three arms recorded in the closure; both adapters exercised end to end.
```

### Pack algorithm

1. `memory_recall(task, pool)` and `doc_search(task, pool)`, each in its server's rank order,
   with `pool = 24`. The sizer's fast path keeps everything when `n ≤ 8`, so a pool at
   memoryfold-mcp's default `limit` of 8 would prune nothing.
2. Fuse by rank (interleave; equal-weight reciprocal-rank fusion of two lists reduces to it),
   then drop exact-text duplicates. Raw scores are not compared: BM25 and the tree walk are on
   different scales.
3. `k = compute_optimal_k(lines, bias = 1.0, min_k = 2, max_k = pool)`: Kneedle on the
   cumulative unique-bigram curve, SimHash redundancy, zlib validation. This is the fork's code
   (rustfmt moved one import, nothing else changed), so its parity tests still hold.
4. Take the first k while the rendered pack fits `token_budget = 1200`.
5. A retrieval failure exits 1 with the reason. An empty pack prints nothing. An adapter
   injects nothing in both cases.

Tokens are `ceil(chars / 4)`, a deterministic proxy used identically on every arm. It is not a
provider tokenizer, and the numbers say so.

### Measurement protocol (pre-registered)

Set: LoCoMo `locomo10.json` (snap-research/locomo, sha256 recorded in the closure), 10
conversations. Each conversation gets one fresh memoryfold-mcp journal, and every turn is
recorded with `source = dia_id`. Category-5 (adversarial) questions are excluded. Gold = the
question's evidence dia_ids, and recall = |pack ∩ gold| / |gold|. Arms on the same store and the
same query:

- `baseline_fixed_top8`: the named baseline, memoryfold-mcp's default `limit` with no sizing.
- `headroom_sized`: the W45 policy.
- `unsized_pool_control`: the whole fused pool under the same budget, which isolates the sizer
  from the budget.

## Adapters

- **Pi**: `intent-governance.ts` `before_agent_start` appends the `intent context --task
  <prompt>` stdout after the rules (one Pi extension per runtime, no second extension).
- **Claude Code**: the `intent` binary itself is the hook, with no script. The `UserPromptSubmit`
  command is `intent context --hook claude-code`. It reads the hook JSON on stdin and prints
  `hookSpecificOutput.additionalContext`. Registering it in the user's Claude Code settings and
  `memoryfold-mcp` on PATH are install steps, outside the repo.
- **Codex, Orca launch brief** (T2): the same command. The Orca brief prepends the `--format text`
  output.

## Residual obligations

- **R1** Delete the Pi napi recall path once the Pi adapter is live: `ptyktos-memory.ts`
  session_start recall, plus its broken `tool_call` writer, in ptyktos-coding-agent.
- **R2** Delete `headroom-core/src/transforms/adaptive_sizer.rs` from the ptyktos-coding-agent
  fork. When W39 merges, w39:crates/intent-compress-coders/src/adaptive_sizer.rs MUST re-export
  `intent_context::sizer` rather than keep a second copy.
- **R3** memoryfold-mcp is uncommitted (another worker's tree). Its `FusionModel::default()`
  weights lexical 1.0 and everything else 0, so recall is pure BM25 despite the server's
  docstring. That is the server's to fix, and the eval measures it as is.
- **R4** The consolidation decision that names `intent-core` memory as the memory home predates
  this owner order, which names memoryfold recall. The newer order governs retrieval. The
  `intent-core` memory store becomes a duplicate to retire into memoryfold-mcp, or the order
  must be revised. This MUST be settled before either store gains a writer.
- **R5** `doc_search` is wired and parsed but not measured: no labelled held-out document set
  exists. LoCoMo measures the memory face only.
