# the lean three — what "token-efficient" actually means (analysis)

> Evidence — not normative (`docs/RFC-KEYWORDS.md` §4).

The three leanest harnesses on the 30-day board by **tokens per request** — Junie 23,373 ·
OpenSquilla 35,609 · Aider 37,289 — cloned and read at 2026-10-05. Field aggregate 99,514
tokens/request; the question asked was whether leanness costs real performance.

## What each is lean *by*

| harness | tokens/req | mechanism | runtime inspectable |
|---|---:|---|---|
| **Junie** (`JetBrains/junie` `b1e2839df1`) | 23,373 | **unknown.** The public checkout is **62 files**: install scripts, assets, a `hermes-plugin/`, a `registry-eap.json`. No agent runtime. | **no** |
| **OpenSquilla** (`opensquilla/opensquilla` `4494195b99`) | 35,609 | **routing.** `src/opensquilla/` carries `router_tiers.py`, `squilla_router/`, `router_control.py`, `ensemble_plan.py`, `context_budget.py`, `result_budget.py`, `token_estimation.py`, `usage_reasons.py` — a tiered model router with per-step context/result budgets. | yes |
| **Aider** (`Aider-AI/aider` `5dc9490bb3`) | 37,289 | **bounded scope.** A tree-sitter repo map clamped to **1024–4096 tokens** (`aider/repomap.py:19,49,70`; `aider/models.py:782-789`) and at most **3 reflections** (`aider/coders/base_coder.py:101,939`). | yes |

## Three efficiencies, not one

1. **Routing** (OpenSquilla) — the context is unchanged; the *model or tier* changes per step. This
   costs nothing in capability **when the router is right**, and the entire quality question becomes
   whether it mis-routes. This is the only one that is free.
2. **Scope** (Aider) — 1–4k of repo map and ≤3 reflections. It is lean because **it is doing a
   smaller job**: a pair programmer editing diffs, not an autonomous long-horizon agent. Its 37k is
   not comparable to OpenCode's 227k, because the unit of work differs. Ranking them together
   compares a scalpel with a theatre.
3. **Compaction** (every harness, intent included) — drop context. **This is the one that silently
   costs performance**, and it is the failure class already filed: Hermes replaced an owner's
   `AGENTS.md` with a placeholder over one phrase; intent's `SummarizeOldest` deletes exchanges.

## Why the metric cannot answer the question

**`tokens/request` is invariant to the number of requests**, so it says nothing about cost per task.
A harness that is lean per call and needs ten times the calls is *more* expensive per task.

Worse, **context starvation causes requests.** Measured live on 2026-10-05: the IL5/C TUI run had no
system prompt and no tool named the working directory, and it burned **150 tool calls** guessing a
path. A blind agent is lean per call and expensive per task — so a low `tokens/request` can be the
**signature of a worse harness**, not a better one.

**Consequence:** the "most efficient" harness on the board is the one harness whose mechanism cannot
be inspected at all. Junie's 23,373 is unfalsifiable from this checkout, and it is unfalsifiable in
the stronger sense that there is no runtime to read. Selecting on this axis would be selecting on an
unverifiable number.

## What is worth taking

- **OpenSquilla's router + per-step budgets** — efficiency that does not touch the context. It is the
  same idea as `ROLE-MODEL-GRADIENT` (supervisor ≠ worker ≠ verifier, priced by the span), with tiers
  and an explicit budget per step. Take the mechanism; treat a mis-route as the risk it is.
- **Aider's repo map** — a **bounded orientation**: 1024–4096 tokens of tree-sitter-ranked tags that
  reduce context *without* removing the workspace view. That is the opposite of deletion: a compressed
  spanning set, and the mechanism `CTX/2.2` (bounded initial view) should adopt.
- **Reject** any leanness whose mechanism is dropping the context. Every one of the three above is
  compatible with keeping the record whole; a harness that deletes to save tokens is not efficient,
  it is lossy.

## The measurement that would settle it

The board carries requests and tokens and **no landings**, so "performance" is not measurable from it.
The conditional — *does efficiency make actual performance worse?* — cannot be evaluated with this
data. `CTX/5.2` (gated landings, cost, elapsed, path refusals and repeated reads on matched cheap-model
goals) is the row that turns `tokens/request` into `tokens/landing`.

## The microkernel claim, measured

OpenSquilla's own comparison table calls itself "a **microkernel** with 5-layer separation, an
ultra-compact core orchestrator (~100 lines), all capabilities pluggable" and calls Hermes "a massive
monolithic sync main loop (thousands of lines)". The source inverts it:

| file | lines |
|---|---:|
| `src/opensquilla/engine/pipeline.py` | 133 |
| `src/opensquilla/engine/agent.py` | **17,107** |
| `src/opensquilla/engine/runtime.py` | **15,085** |
| `src/opensquilla/engine/` (all modules) | **47,782** |
| `hermes-agent/agent/context_compressor.py` (the module the table criticises) | 5,612 |

By intent's own bound — 1200 lines per Rust file — OpenSquilla's engine is fourteen caps over, twice.
Its **components** are real and inspectable (`router_tiers.py` with text tiers `c0..c3` and
`image_model`, ensemble selection modes `static_openrouter_b5` / `router_dynamic`;
`memory/dream/`, `memory/embedding.py`; `sandbox/`; `plugins/`), but the **kernel is not small**, so
the word is doing marketing work, not describing the code.

**The concept survives the measurement; the repo does not.** A microkernel is not "few files" — it is
a **minimal generating set** of mechanisms with all policy composed over one interface. That is
exactly the `Λ` claim at a lower layer: the kernel is the spanning set, and every capability is a
policy in its span.

## intent is already shaped like one

The kernel intent already has, and already gates:

| kernel role | intent's mechanism | gate that enforces it |
|---|---|---|
| the one entry | the one loop (`docs/DIRECTION.md`) | `docs/ARCHITECTURE.md` §1 |
| the one syscall | `run_tool_once` — `ToolRunner` named exactly once | `single_dispatch` |
| the record | the append-only event log; `Δ\|record = id` | the receipt rules |
| the ABI | `StablePrefix` / `CacheHash` — the byte-stable prefix | `cache_guard`, the cache law |
| resource kernel | leases and budgets | `budget`, `RESOURCE-LEASE` |
| verifiable core | `#[pure_core]` decisions with register rows | `proof_register` |
| no back door | every executing component is loop-visible | `DIRECTION` #10 |

And the unification: **the kernel's ABI is the cache-stable prefix.** The invariant of a microkernel
is an unchanging interface; the invariant of intent's prompt is the unchanging `a`. A policy that
perturbs `a` is a cache break; a policy that reaches around the seam is a disconnected path. Both are
already refused by a gate. So "kernel interface = `a`; policy components = `b·x`" is not a metaphor —
it is the same rule stated at two layers.

**The same shape at three scales** (`../song`, `../apeiron`): song puts mechanism in an asm core with
policy above it; apeiron puts the verified primitives in a canonical kernel with everything deriving;
intent puts the loop, the seam, the record and the prefix in the core with approvals, compaction,
routing, memory, skills and surfaces as components. One idea, three domains.

**What is missing, and the cost.** Policy still lives *inside* the loop — compaction, approvals,
emission and routing sit in `model_loop.rs` / `host.rs` rather than behind a named kernel interface.
The microkernel move is to name that interface and push policy out. The honest cost is Liedtke's
complaint: a microkernel pays in indirection, and in a harness it also pays in a stable-interface
obligation. A "policy server" for twenty lines is worse than the twenty lines.

