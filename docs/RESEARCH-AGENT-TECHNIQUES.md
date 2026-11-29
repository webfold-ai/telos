# Research-agent techniques to wire (from the SakanaAI / AgentLaboratory / MLR-Copilot / awesome-autoresearch landscape)

**Source repos surveyed (live `raw.githubusercontent.com` pulls,
2026-09-30):**
- `SakanaAI/AI-Scientist` (v1) + `SakanaAI/AI-Scientist-v2` (workshop-level
  agentic tree search)
- `SamuelSchmidgall/AgentLaboratory` (+ AgentRxiv)
- `du-nlp-lab/MLR-Copilot` (3-phase framework)
- `AI4Scientist/awesome-autoresearch` (SakanaAI-curated landscape)
- `WecoAI/awesome-autoresearch` (Weco-curated landscape)
- `Research-Equality/awesome-ai-scientists` (the layered-map curated
  list)

**Rule of evidence:** every technique below names the source repo +
the concrete Peregrine wire it maps to. Benchmarks name the source
repo + the existing Peregrine eval home they land in
(`peregrine-evals`, `agent-evals`, `peregrine-coding-agent/evals/`).

**The frame:** the user wants concrete features / techniques /
benchmarks that map to the meta-improvement wires in
`META-IMPROVEMENT-CONDITIONS.md`. This document is the *technique
sheet* that makes Step 0–9 in the quarter concrete — not a survey.

---

## 1 · The technique categories (what the landscape actually does)

Twelve technique categories emerge from the surveyed repos. Each
appears in three or more systems, which is the bar for "standard
practice" in the field today.

| # | Category | Source systems | Peregrine wire it maps to |
|---|---|---|---|
| 1 | **Agentic tree search / progressive exploration** | AI-Scientist-v2 (BFTS — Best-First Tree Search), AIDE (WecoAI — tree search on training code) | Meta-9 (durable action — the tree is a `WorkOrder` graph) |
| 2 | **Cumulative / shared agent memory** | AgentLaboratory (AgentRxiv), EvoScientist ("persistent memory"), DeepScientist (Findings Memory), Robin (FutureHouse, cumulative cross-publication memory) | Meta-10 (identity-scoped memory via `aim`/`wimse`) |
| 3 | **HITL co-pilot gates** | AgentLaboratory (`--copilot-mode true`), Curie ("rigorous + human-in-the-loop"), QUIT ("human-in-the-loop research automation") | new wire — `telos` agent_checkpoint hook |
| 4 | **Knowledge-graph + adversarial synthesis** | Caesar ("builds knowledge graph during web exploration, refines drafts through adversarial synthesis targeting gaps in the previous draft"), EVO-X | Meta-11 (`service-twin` ontology as the knowledge graph; the audit loop = adversarial synthesis) |
| 5 | **Self-healing / self-evolving loops** | AutoResearchClaw ("multi-agent debate pipeline with self-healing"), EvoScientist ("self-evolving AI scientists"), DeepScientist ("Bayesian optimization") | new wire — `sangsec` sandbox + retry; agent's `on_failure → revise → re-plan` |
| 6 | **Reproduction-first** | DeepScientist ("baseline reproduction → branched experiments → LaTeX paper drafts"), Robin (FutureHouse, real-world biomedical reproduction) | Meta-8 (durable research-agent action — first step is reproduction) |
| 7 | **Bayesian / informed experiment selection** | DeepScientist, AIDE, Kapso (#1 open-source on MLE-Bench/ALE-Bench/RelBench) | (out-of-scope this quarter — `modelfold` spectral fold is the Peregrine-native replacement) |
| 8 | **Retrieval + grounded citation verification** | AI-Scientist-v2 (Semantic Scholar API), Lune Research (full-text CS papers + citation traversal + claim verification), PaperQA2 (FutureHouse, "superhuman synthesis"), STORM (Stanford, multi-perspective question asking) | Meta-1 + Meta-11 (webfold ingest = retrieval; ontology walk = citation verification) |
| 9 | **Topic-description-as-Markdown → JSON research ideas** | AI-Scientist-v2 (`perform_ideation_temp_free.py --workshop-file`), AI-Scientist v1 (`ideas/i_cant_believe_its_not_better.md`), AgentLaboratory (`task-notes` config injection) | Meta-1 (the `webfold`-extracted Block + DocumentGraph region is the structured "idea" artifact) |
| 10 | **Reproduction constraints** | STEER ("agents edit code and train under a frozen task/scorer contract with ledgers and audit gates"), MLR-Copilot ("human feedback and iterative debugging"), Curie | new wire — `telos` + `aim` ledger contract |
| 11 | **Multi-stage review (writing + citation + review as separate models)** | AI-Scientist-v2 (`--model_writeup`, `--model_citation`, `--model_review`), AgentLaboratory (separate `report_writing` agent), AIDE (separate code-iteration agents) | Meta-6 (ai-gateway routes the multi-stage review; one control plane, many models) |
| 12 | **Containerization mandate** | Every system explicit: AI-Scientist v1+2 ("Caution! This codebase will execute LLM-written code"), AgentLaboratory, MLR-Copilot (Docker) | hygiene — peregrine-agent already runs in Docker; document the sandbox policy |

The 12 categories are the *technique vocabulary* for the quarter. Each
maps to one or more meta-improvements in
`META-IMPROVEMENT-CONDITIONS.md`. Several categories map to *new*
wires that aren't in the current 12-wire list — those are flagged as
"new wire" below.

---

## 2 · New wires to add (techniques that don't fit the existing 12)

The current 12 meta-improvements cover context-management / research-agent /
query / hygiene. Three technique categories from the landscape don't
yet have a wire. Add these three:

### Meta-13 · `telos` agent_checkpoint hook for HITL co-pilot mode

**Technique (AgentLaboratory, Curie, QUIT):** before the agent's
loop dispatches a multi-step action, it pauses at a named
checkpoint; a human reviewer either approves or redirects;
`kleis` AOF records the decision + reviewer identity for audit.
The agent cannot proceed past a denied checkpoint.

**Why now:** the user's "co-pilot mode" is the standard for
research-agent HITL across every reviewed system; Peregrine's
`telos` policy gate has the shape; we just don't have the
checkpoint-style hook wired into `peregrine-coding-agent`'s tool_call
path.

**The wire:** a `peregrine gate checkpoint <tool> <payload>` extension
hook (alongside the existing `gate bash`) that returns
`Approve | Redirect | Deny` from a human reviewer (default: timeout to
Deny in agent mode, immediate Approve in solo mode). Writes one
`event.kvlog` line per checkpoint per decision.

**Models after:** AgentLaboratory's `--copilot-mode`, Curie's
"human-in-the-loop checkpoints", STORM's multi-perspective review.

**Effort:** ~3 days. **Wire file:** `extensions/peregrine-gate.ts`
(`checkpoint()` extension) + `crates/peregrine-natives/src/gate.rs`
(new `#[napi] gate_checkpoint`).

### Meta-14 · self-healing loop (`sangsec` + `telos` retry policy)

**Technique (AutoResearchClaw, EvoScientist, DeepScientist):** when a
tool call fails or returns a malformed result, the agent loop
doesn't just retry — it **revises the plan** based on the failure
mode. The plan revision is itself a `WorkOrder` (Meta-9); the
historical plan-revision trace is auditable in `sangdb`.

**Why now:** this is the wire that turns the research agent from
"chat that occasionally fails" into "system that improves itself
per failure." Without it, every multi-step research task that hits a
failure either halts or retries blindly. Every reviewed system that
calls itself "self-healing" or "self-evolving" has this loop.

**The wire:** every tool call's `Err(_)` path in
`peregrine-coding-agent`'s `agentic.rs` loop (cf. syndesi's
`loop_/agentic.rs`) goes through a `sangsec`-sandboxed retry with
`on_failure → plan_revision → re-plan` — the revision is a
`WorkOrder` written to `workflow-worker`, the trace is a
`sangdb` ontology row. `guardfold`'s Jaccard sketch measures
plan-divergence so the loop doesn't spiral.

**Models after:** AutoResearchClaw's multi-agent debate + self-heal;
EvoScientist's self-evolving six-agent team; DeepScientist's
Bayesian-optimization loop (different math, same shape).

**Effort:** ~7 days. **Wire files:** `extensions/peregrine-self-heal.ts`
+ `loop_/agentic.rs` retry policy + `workfold` plan-revision
envelope.

### Meta-15 · reproduction-first workflow (`workfold` step contract)

**Technique (DeepScientist, Robin):** before the agent does anything
novel, its first step is to reproduce the input paper's headline
result. The reproduction is the *ground-truth* the rest of the agent's
work is measured against. If reproduction fails, the agent stops
and reports.

**Why now:** without reproduction-first, every research agent is
hallucinating against an unmeasurable baseline. The DeepScientist /
Robin pattern is what makes the agent's "I improved on the prior
work" claim actually falsifiable.

**The wire:** `peregrine-coding-agent`'s research-agent surface
(`extensions/peregrine-research.ts` — new) gets a `peregrine research
reproduce <paper-url-or-id>` command that: extracts the paper via
`webfold` → identifies the headline metric in the DocumentGraph →
emits a `WorkOrder` to reproduce it on the available compute →
writes the reproduced number back into `sangdb`. The next agent
step (the novel improvement) can only run if the reproduction's
result is within ε of the paper's claimed number.

**Models after:** DeepScientist's reproduction-first stage; Robin's
biomedical-reproduction task pipeline; Kapso's "experience-learn"
loop.

**Effort:** ~10 days. **Wire files:**
`extensions/peregrine-research.ts` + `crates/peregrine-natives/src/research.rs`
(new `#[napi] research_reproduce`).

---

## 3 · Benchmarks to add to `peregrine-evals`

The user explicitly named benchmarks alongside techniques. The
Peregrine eval surface currently has `agent-evals` (110+ adapters,
renamed from `benchfold`), `memorybench`, `peregrine-evals` (16 layers ×
4 modes). The following benchmarks from the surveyed landscape are
*not yet* in Peregrine's eval surface and are the ones that make the
research-agent capability measurable end-to-end.

| Benchmark | Source | What it measures | Peregrine eval home | Effort |
|---|---|---|---|---|
| **AIRS-Bench** | Meta FAIR (`facebookresearch/airs-bench`) | End-to-end AI research abilities of LLM agents | `peregrine-evals/airs-bench/` (new adapter) | ~5 days |
| **BixBench** | Future-House (`Future-House/BixBench`) | Verifiable computational biology / bioinformatics tasks | `agent-evals/bixbench/` | ~3 days |
| **DeepResearch Bench** | `Ayanami0730/deep_research_bench` | Deep-research agent leaderboard (multi-source, multi-step) | `peregrine-evals/deep-research-bench/` | ~5 days |
| **MLGym** | Meta FAIR (`facebookresearch/MLGym`) | AI research agents across ML tasks | `peregrine-evals/mlgym/` | ~7 days |
| **ScholarEval** | Skai Research (`skai-research/ScholarEval`) | Research-idea quality grounded in literature | `peregrine-evals/scholareval/` | ~3 days |
| **scienceboard** | `Agni-bot/scienceboard` | VM-based multimodal autonomous agents on realistic scientific workflows | `peregrine-evals/scienceboard/` | ~7 days |
| **BrowseComp-Plus** | TIGER-AI-Lab (`TIGER-AI-Lab/OpenResearcher`) | Long-horizon web research | `peregrine-evals/browsecomp-plus/` | ~5 days |
| **MLE-Bench** | OpenAI (referenced by Kapso) | ML engineering agents | `peregrine-evals/mle-bench/` | ~7 days |
| **GAIA** | HuggingFace (general agent benchmark; referenced) | General agentic task suite | `agent-evals/gaia/` | ~3 days |

**Total benchmark-eval effort:** ~45 days. The order of priority (for
the quarter): **AIRS-Bench, DeepResearch Bench, BrowseComp-Plus** —
the three that measure the research-agent capability most directly.
AIRS-Bench is Meta's benchmark for *exactly* the capability we're
shipping (Meta-9 + Meta-13 + Meta-15); DeepResearch Bench covers the
query + research-agent capability (Meta-1 + Meta-6 + Meta-7);
BrowseComp-Plus covers long-horizon web research which is the
research-agent capability that compounds with Meta-8 (durable
action) the longest.

The first three are ~15 days total; they ship by mid-quarter and
become the proof that the capability wires work.

---

## 4 · The "research-agent feature checklist" — concrete features per quarter

This is the per-feature checklist, in capability order, that the
quarter ships against. Each feature names the wire it belongs to
and the benchmark it gets measured against.

### Context-management features (Meta-1, Meta-10, Meta-11)

| # | Feature | Wire | Benchmark |
|---|---|---|---|
| C-1 | `peregrine ingest <url|file>` — extract a page via webfold, write the structured record to the agent's sangdb | Meta-1 | AIRS-Bench (retrieval recall) |
| C-2 | Cross-agent memory via `aim`/`wimse` identity-scoped `kleis` AOF + `sangdb` SQLite (AgentRxiv-shape) | Meta-10 | AIRS-Bench (multi-session recall) |
| C-3 | `service-twin` ontology as the agent's typed world model (what services are deployed, what ontology classes apply) | Meta-11 | BrowseComp-Plus (long-horizon query) |
| C-4 | AT-SPI2-cua into the tool resolver (desktop reach alongside browser) | Meta-5 | (no direct benchmark; tested via the dev-search-bench + AIRS-Bench human-eval path) |

### Research-agent features (Meta-8, Meta-9, Meta-13, Meta-14, Meta-15)

| # | Feature | Wire | Benchmark |
|---|---|---|---|
| R-1 | `Workfold`-shaped durable agent actions (a multi-step plan is a `WorkOrder` graph; survives 2-week clock) | Meta-9 | AIRS-Bench (long-horizon task) |
| R-2 | `peregrine gate checkpoint` HITL hook (co-pilot mode, before any multi-step dispatch) | Meta-13 | AIRS-Bench (HITL task) |
| R-3 | `sangsec`-sandboxed self-heal loop (`on_failure → plan_revision → re-plan`; revision is a `WorkOrder`; trace is auditable) | Meta-14 | AIRS-Bench (resilience task) |
| R-4 | Reproduction-first research workflow (`peregrine research reproduce <paper>` — extract → identify headline metric → reproduce on compute → validate ≤ ε before any novel work) | Meta-15 | AIRS-Bench (reproduction task), Robin benchmark |

### Query features (Meta-6, Meta-7)

| # | Feature | Wire | Benchmark |
|---|---|---|---|
| Q-1 | `ai-gateway` becomes the single LLM plane the agent routes through (one OTel/headroom/telos control plane for every model call) | Meta-6 | DeepResearch Bench (observability surface) |
| Q-2 | `conduit::catalog_server` as the agent's primary tool registry (discoverable, versionable, publishable tools) | Meta-8 | BrowseComp-Plus (tool discovery) |

### Hygiene features (Meta-2, Meta-3, Meta-4, Meta-5, Meta-9)

| # | Feature | Wire | Benchmark |
|---|---|---|---|
| H-1 | `pii-svc::redact` on every model response (inline `SecretLaw` + `PiiLaw`) | Meta-2 | MLE-Bench (security sub-task) |
| H-2 | `corpusforge::scan` on every tool-call response before model sees it | Meta-2 | MLE-Bench (security sub-task) |
| H-3 | `sangsec::agent_scanner` on every URL + every bash command before execution | Meta-5 | MLE-Bench (security sub-task) |
| H-4 | `telos` + `ferrousgate` stacked policy plane (caller + content in one config) | Meta-3 | MLE-Bench (policy sub-task) |
| H-5 | `agent-evals` + `peregrine-evals` as the second CI gate per Peregrine repo (every PR runs the 16-layer × 4-mode sovereign eval stack) | Meta-9 | (CI gate; not a research-agent benchmark) |

---

## 5 · The revised quarter — features + benchmarks at a glance

Re-anchoring `META-IMPROVEMENT-CONDITIONS.md`'s Step 0–10 with this
technique sheet:

| Step | Wire (from META-IMPROVEMENT) | Features (from §4) | Benchmarks (from §3) |
|---|---|---|---|
| **0** | Merge in-flight PRs | — | — |
| **1** | Meta-1 (webfold→RAG) | C-1 | AIRS-Bench (retrieval) |
| **2** | Meta-6 (ai-gateway) | Q-1 | DeepResearch Bench (observability) |
| **3** | Meta-2 + Meta-5 (governance + security) | H-1, H-2, H-3 | MLE-Bench (security sub-task) |
| **4** | Meta-8 (durable action) | R-1 | AIRS-Bench (long-horizon) |
| **5** | Meta-7 (conduit tool registry) | Q-2 | BrowseComp-Plus (tool discovery) |
| **6** | Meta-10 (identity-scoped memory) | C-2 | AIRS-Bench (multi-session) |
| **7** | Meta-11 (service-twin world model) | C-3 | BrowseComp-Plus (long-horizon query) |
| **8** | Meta-3 (telos + ferrousgate) | H-4 | MLE-Bench (policy) |
| **9** | Meta-4 (AT-SPI2-cua) | C-4 | (no direct benchmark) |
| **10** | Gate 4/5/6/7 — packaging + Trust Portal + first external dev + one complete product | — | — |
| **(11)** | **Meta-13 (HITL co-pilot checkpoint)** | R-2 | AIRS-Bench (HITL) |
| **(12)** | **Meta-14 (self-heal loop)** | R-3 | AIRS-Bench (resilience) |
| **(13)** | **Meta-15 (reproduction-first research workflow)** | R-4 | AIRS-Bench (reproduction), Robin |

Steps 11–13 are the new wires from this document, added on top of
the original 10-step quarter. They land late-quarter (after Steps 1–6
have proven the capability surface) and are the differentiators that
make the research-agent capability **composable** (HITL gates) and
**resilient** (self-heal) and **falsifiable** (reproduction-first) —
the three properties every comparable system in the surveyed landscape
has, and that Peregrine doesn't have yet.

---

## 6 · The single change to `META-IMPROVEMENT-CONDITIONS.md`

This technique sheet is an *extension*, not a rewrite. The META
document's gates (durable action / zero-third-party inference /
governance path / packaging / Trust Portal / one external developer /
one complete product) and the 12-wire + 3-new-wire map are unchanged.
The changes this document drives:

1. **Three new wires** (Meta-13 / Meta-14 / Meta-15) — added at the end
   of the meta-improvement list, with their technique provenance from
   the surveyed landscape.
2. **Three priority benchmarks** (AIRS-Bench, DeepResearch Bench,
   BrowseComp-Plus) — added to the quarterly step table as the proof
   surface for Steps 1–7.
3. **The technique vocabulary** (the 12 categories in §1) — referenced
   from every future PR description in the quarter so reviewers can
   locate which technique a given wire implements.

---

## 7 · Why this beats the surveyed landscape (the honest differentiator)

Every system surveyed has at least one of: durable action (Meta-9 /
Meta-14), cumulative memory (Meta-10), knowledge graph (Meta-11), or
governance. **No system has all of them.** The Peregrine capability
surface — once Steps 1–10 land — is the only one with:

- The sovereign substrate (memoryfold / kleis / sangdb / guardfold /
  telos / ferrousgate / transport) behind the agent loop.
- The acquisition pipeline (webfold + superdocuments + corpusforge +
  pii-svc + sangsec) gating every tool call.
- The Lean-proven structural guardrails (Meta-9's workfold +
  guardfold + the webfold proof corpus).
- The zero-third-party inference path *when* Meta-3 (countlm)
  lands.

The differentiator is not any one technique — it's the **combination
of substrate + acquisition + governance + agent** in one Peregrine stack,
under one DoD standard, behind one provenance ledger. Every surveyed
system bolts three or four of those layers onto an OpenAI/Anthropic
substrate; Peregrine is the only one with all of them.

The honest gap: we have zero external developers. The fix is not
another technique; the fix is **shipping Steps 1–7** and getting
Gate 6 (one non-Clay developer). The technique sheet in this document
is the menu; the calendar is in `META-IMPROVEMENT-CONDITIONS.md`'s
Step 1–13.
