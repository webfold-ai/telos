# Context Management — headroom-style compression across the loop

> **Status:** architecture spec (sibling of `llm-gateway.md`, `verification-benchmarking.md`).
> **Headroom facts verified against** `headroomlabs-ai/headroom` README @ https://github.com/headroomlabs-ai/headroom (fetched 2026-09-14, Apache-2.0) and https://docs.headroomlabs.ai/docs. Margin-specific stage budgets and the compression ladder are **design**, not measurement — see §7 (honesty table).
> **Rule zero:** context that reaches a model is a **paid input**. Every byte sent is a token bought under one of the five plans (`llm-gateway.md`), so context management is cost engineering, not cosmetic. Compression never touches money values (§2.4).

## Contents

1. [Stage context budgets](#1-stage-context-budgets)
2. [Compression ladder](#2-compression-ladder)
3. [Where compression lives](#3-where-compression-lives)
4. [Memory interplay](#4-memory-interplay-fold-memory-adapter)
5. [Token accounting](#5-token-accounting)
6. [Context window per plan class](#6-context-window-per-plan-class)
7. [Honesty table: verified vs design](#7-honesty-table-verified-vs-design)

## 1. Stage context budgets

The loop's twelve stages do not deserve equal context. Three questions size each stage's budget: does the stage's output feed a **binding verdict** (policy, verification)? does it feed a **planning decision**? or is it **evidence gathering** where the token mass is repetitive payload? Binding verdicts get lossless context; planning gets the compressed ladder of §2; evidence gathering gets headroom-style compression applied to the raw payload before it ever reaches a prompt.

### 1.1 Budget table

Context class: **V** = verbatim / lossless, **E** = structured extract, **S** = scalar deltas, **H** = headroom-compressed raw. LLM-touch = whether an LLM sees this stage's context at all (much of the loop is deterministic Rust and spends zero tokens).

| Stage | Context class | LLM-touch | What the model actually sees | Working budget / cycle |
|---|---|---|---|---|
| OBSERVE | E → S | low | Ledger events, invoices, balances arrive as raw artifacts; the LLM never sees raw HTML/email. It sees the fold `webfold` structured extract plus scalar balances (decimal strings). | ≤ 8k tok in |
| RECONCILE | S | **none** | Deterministic double-entry reconciliation in `services/ledger`. Zero LLM context by construction. Divergences surface as scalar deltas into DIAGNOSE. | 0 |
| DIAGNOSE | S + E + precedents | yes | Scalar P&L deltas, data-quality report, top-N structured extracts for the leaking area, plus memory precedents (§4). Raw receipts stay out. | ≤ 12k tok in |
| GENERATE | E + precedents | yes | Diagnosis digest, opportunity schema, 3–5 precedent digests. Hypotheses are born structured (`expected_upside/downside/cost/time_to_evidence/attribution_method`). | ≤ 10k tok in |
| RESEARCH | **H** (raw-ish) | yes, heavy | The one stage allowed to swallow raw payloads — pages, filings, API dumps, crawler output — *after* headroom-style compression client-side (§3). Long-context plans carry it (§6). | ≤ 60k tok in |
| SIMULATE | E | yes | Task contracts + cohort definitions in, structured result panels out. Personas are simulated customers, never evidence of traction (README rule). | ≤ 8k tok in |
| SELECT | S | **mostly none** | Constrained portfolio selection is an optimizer problem in `services/planner`, not a chat. The LLM may explain the chosen portfolio afterwards from scalar inputs; it never "helps" solve it. | ≤ 2k tok (explanations only) |
| AUTHORIZE | **V** | **none for the verdict** | Cedar + ZEN + P&L gates are code. The rule versions and policy text in a denial explanation are quoted **verbatim** — a paraphrased policy clause is a receipt-faithfulness failure (R2 suite). | 0 for verdict; verbatim quotes in receipts |
| EXECUTE | V (small) | minimal | Capability contracts (`describe/quote/preflight/execute/verify/compensate`) are small and sent verbatim — contracts must round-trip exactly. | ≤ 4k tok in |
| VERIFY | **V** | low | External-state evidence — tx receipts, delivery artifacts, analytics events — enters **verbatim and uncompressed**. Evidence that has been summarized before verification is not evidence. | ≤ 6k tok in (raw evidence) |
| ATTRIBUTE | S | yes | Numeric panels: holdout vs baseline, confidence intervals, Wilson-LCB rates. Attribution math is code; the LLM narrates from scalars. | ≤ 4k tok in |
| LEARN | V(receipt) + E(history) | yes | The decision receipt is authored verbatim (schema-pinned), but the *prior cycles'* history it learns from is a structured digest from memory, not replayed transcripts. | ≤ 8k tok in |

Total worst-case LLM input per 90-min cycle under this budget: **~120k tokens** across all stages, dominated by RESEARCH. Without the OBSERVE/RECONCILE/SELECT/ATTRIBUTE discipline (deterministic-first), naive agents replay the full ledger and tool transcripts into every prompt — the failure mode headroom exists to prevent.

### 1.2 The two invariants behind the table

1. **Deterministic stages spend zero context.** RECONCILE and AUTHORIZE's verdict, SELECT's optimization, ATTRIBUTE's math are Rust. The event brief's stack list is explicit that we are *not* rebuilding the ledger/policy substrate to be LLM-driven (`docs/ARCHITECTURE.md` layer status). LLM context is reserved for the stages whose job is judgment under ambiguity: DIAGNOSE, GENERATE, RESEARCH, LEARN.
2. **Money values never ride through compression.** Any decimal that enters a ledger path — amounts, balances, bounds — travels as verbatim decimal strings in structured extracts or scalars. Compression (§2) may only ever touch prose, logs, and bulk payload *around* the numbers, never the numbers themselves. A model seeing a rounded balance is a solvency bug, not a style choice.

## 2. Compression ladder

Every artifact Margin handles has a place on a four-rung ladder. Which rung a given context uses is a **stage policy**, declared per stage in §1, not an ad-hoc choice by whichever component holds the text.

```text
rung 0  VERBATIM RECEIPT        raw artifact, byte-identical, immutable, hash-anchored
        (ledger events, decision receipts, external verification evidence,
         Cedar/ZEN rule text, capability contracts)
          │  extract — fold webfold/transcode or schema-pinned structuring; lossless on
          │  the fields that matter, drops layout noise
          ▼
rung 1  STRUCTURED EXTRACT      typed record per packages/schemas (invoice fields,
        opportunity hypothesis, receipt digest) — money fields verbatim decimals
          │  fold — deterministic aggregation over time/records
          ▼
rung 2  SCALAR DELTAS           numbers with provenance: ΔP&L by account, Wilson-LCB
        rates, balances, confidence intervals — every scalar carries {source:
        receipt_id | tx_hash | eval_run_id}
          │  (optional, research-class payloads only) statistical compression
          ▼
rung 3  COMPRESSED RAW (H)      headroom-style compression of repetitive bulk payload —
        JSON arrays, log lines, fetched pages — before it enters a prompt
```

### 2.1 The rungs in one line each

- **Rung 0 verbatim** — the audit substrate. Everything that anchors to Arc, everything a reviewer must replay, every external verification artifact (`verification-benchmarking.md`: "nothing is claimed that a reviewer cannot replay"). Never compressed, never paraphrased.
- **Rung 1 structured extract** — the working form. `fold webfold`+`transcode` is the proven example: hostile HTML in, typed fields out, <0.14% hard-gate fail across 2,496 URLs (README). Extraction may drop layout, never meaning-bearing financial fields.
- **Rung 2 scalar deltas** — the decision form. A DIAGNOSE prompt contains `Δ receivables = +412.00 USDC overdue >30d {receipt:…}`, not fifty invoice objects. Scalars keep their provenance IDs so any number can be walked back to rung 0 in one hop.
- **Rung 3 compressed raw** — the research form. When raw bulk must be read (a filing, a log dump, a SERP page), a headroom-style compressor shrinks it first (§3). This is the only lossy-for-prose rung, and it never carries money values.

### 2.2 Lossless-for-planning rule

Compression is allowed to be lossy **only** where the loop can prove the loss doesn't move decisions. The rule, inherited from `verification-benchmarking.md` §4:

> **Compression lift GATE:** tokens-in vs tokens-to-model measured per boundary; quality delta on the frozen golden set must be **≥ −1% decision-quality**, else policy **tightens to lossless-for-planning** (drop to a lossless rung for that stage).

Concretely:

- **Planning-feeding stages** (DIAGNOSE, GENERATE, SELECT inputs, LEARN) default to rungs ≤ 2 (lossless). Rung 3 is *opt-in per payload class* and only survives while the golden-set decision-quality delta stays ≥ −1%.
- **Research payloads** may use rung 3 by default — but any quoted fact that reaches an opportunity hypothesis must cite the rung-0 source; the citation is written before the fact is used.
- **Anything downstream of AUTHORIZE** (contract text, policy text, verification evidence) is always rung 0. No exceptions, no eval can loosen this.
- The −1% is evaluated on the R2 `decision-quality` suite (G-Eval + exact-match ≥ 0.90 vs golden labels), per the three-column discipline: quality, speed, baseline on the same held-out data.

### 2.3 Provenance chains

Any context at rung 2 or 3 must be able to answer "show me the original" in one hop: scalar → `receipt_id`/`tx_hash`/`eval_run_id` → rung-0 artifact. This mirrors headroom's CCR (Compressed Context Retrieval): compressed in the prompt, original cached and retrievable on demand (README, "Reversible (CCR)"). Margin's equivalent is not a new cache — it is the ledger itself; the receipts ARE the originals, hash-anchored on Arc.

### 2.4 What compression may never touch

- Money decimals (`rust_decimal` strings), account IDs, tx hashes, policy/rule versions, Cedar verdicts.
- Any field pinned by `packages/schemas/decision-receipt.schema.json`.
- The FATAL-line principle: headroom's demo compresses a 10,144-token log to 1,260 tokens and *the same `FATAL` is still found* — the anomaly survives because SmartCrusher keeps error items and out-of-range values (README, "What's inside"). Margin's analogue: an outlier transaction, a breach, a denial reason must survive compression to rung 3 verbatim. If the compressor would drop it, the payload drops to rung 1.


## 3. Where compression lives

`llm-gateway.md` rule 4 already fixes the placement: *"Headroom (context compression) sits client-side before the gateway call or as sidecar proxy — Bifrost stays clean of compression."* This section makes that concrete.

### 3.1 The decision, and why

```text
┌─────────────────────────────── same host / same trust boundary ───────────────────────────────┐
│                                                                                                │
│  Rust stage code (services/*)                                                                 │
│    │  builds context per §1 budget                                                            │
│    │  rung selection per §2 (verbatim / extract / scalars / compressed-raw)                   │
│    ▼                                                                                           │
│  context compiler  ← the ONLY new component this doc introduces                               │
│    │  per-stage: picks rung, applies lossless checks (§2.2), attaches provenance IDs          │
│    │  rung-3 payloads routed through the headroom-style compressor (library or sidecar)       │
│    ▼                                                                                           │
│  [option A] inline library call        [option B] sidecar proxy                               │
│  compress(messages) before the         headroom proxy mode — `headroom proxy --port 8787`     │
│  Bifrost SDK call (zero network        sits between stage client and Bifrost, compresses      │
│  hop)                                  what flows through (zero code changes)                 │
│    │                                        │                                                  │
│    └──────────────────┬─────────────────────┘                                                  │
│                       ▼                                                                        │
│              BIFROST :8080  (NO compression logic — routing, fallback, keys, telemetry only)  │
│                       │                                                                        │
│            opencode go │ anthropic→GLM │ anthropic→Kimi │ openai→MiniMax │ Codex (cond.)      │
└────────────────────────────────────────────────────────────────────────────────────────────────┘
```

- **Option A — inline library (`compress(messages, model=…)`)** is the default for Margin's Rust services: compression happens in-process, before the Bifrost client call, with the rung-3 policy enforced by the context compiler. Zero extra network hops, zero extra processes; the "runs on your machine" property headroom advertises (README) is preserved.
- **Option B — sidecar proxy** covers what Margin doesn't own: the vendored research stack (`references/OpenResearch`, agent CLIs) and any third-party capability whose traffic can't be re-plumbed. A proxy in front of Bifrost compresses whatever passes through, zero code changes upstream — the same argument as headroom's own proxy mode.
- **Never in Bifrost.** The gateway's job is fan-out, fallback, key management, per-call token telemetry (`llm-gateway.md` rules 2–3). Putting compression inside the gateway would (a) blur who owns the compression GATE of §2.2, (b) re-introduce exactly the OmniRoute-style coupling the Bifrost decision rejected, and (a third, subtler reason) make every provider failover also a compression-behavior change — a confounder the A/B protocol can't afford.

### 3.2 Consequences of client-side placement

1. **The ledger sees truth.** Because compression happens before the gateway, tokens-to-model is known at call time by the caller and can be logged to the C_model line (§5) directly — no post-hoc inference from provider telemetry.
2. **Compression config is versioned with policy.** Rung policy per stage lives in the same repo as Cedar/ZEN policies; a compression change is a policy change, reviewed like one, and gets a receipt in the next cycle it affects.
3. **Failure isolation.** Compressor crash ⇒ the stage degrades to the lossless rung (rung ≤ 2) and logs it, it does not take the gateway down. Fail-closed to lossless, never fail-open to silence.
4. **Local-only data.** Headroom runs locally, "no prompt or file content is sent anywhere to be compressed" (README). Margin's private tenant data (dogfood invoices, counterparties) must never ride a hosted compression API — the "Compared to" table in headroom's README is explicit that hosted competitors do exactly that. This is a compliance constraint, not a preference (`docs/compliance/legal-risk-model.md`).


## 4. Memory interplay (fold-memory adapter)

The fold `memoryfold` adapter (`services/memory-adapter`) is the loop's precedent store: an ADD-only episodic store with hashed-feature retrieval fusing lexical + semantic + entity + temporal signals (README, "What already exists"). It interacts with context management at exactly two points in the loop, and is deliberately absent everywhere else.

### 4.1 Where memory is read (retrieval points)

| Stage | What is retrieved | Form it enters the prompt in |
|---|---|---|
| **DIAGNOSE** | Precedent episodes for the current anomaly signature: past diagnoses of similar leakage, past reconciliation divergences, past data-quality failures | 3–5 precedent **digests** (rung 1), each `{episode_id, situation_digest, action_taken, outcome, realized_effect}` — outcomes quoted as scalars with receipt provenance |
| **GENERATE** | Precedent opportunities: what was tried in adjacent situations, what the attribution verdict was (`realized / forecast / inconclusive / disproven`) | Same digest form, cap 5; disproven precedents are explicitly included — knowing what failed is half the value |

Retrieval injects **compressed episodes, never raw history**. This is the same discipline as §1: the store's value is that a whole past cycle reduces to a digest a planner can hold, not that the loop replays its own transcripts.

### 4.2 Where memory is written

LEARN is the only writer: episode = decision receipt digest + attribution outcome + temporal markers, appended ADD-only. Memory is never updated in place, never edited, never garbage-collected during the run — the same append-only discipline as the ledger and the receipts (README: "ADD-only store").

### 4.3 Feature gate and the degrade path

The memory adapter is **feature-gated** and may be unavailable in the public build (private fold substrate; public repo must build standalone). The gate is explicit and the degrade is a designed mode, not an error:

```text
memory adapter available?
├── yes → retrieve precedents at DIAGNOSE/GENERATE (budget: ≤ 5 digests ≈ ≤ 2k tok)
└── no  → NO-PRECEDENT PLANNING (degrade mode)
          ├── DIAGNOSE/GENERATE prompts ship without precedent block
          ├── budgets in §1 still hold (precedent tokens reallocated to extracts)
          ├── cycle proceeds; LEARN still writes receipts (they anchor to Arc regardless)
          └── event logged: memory=absent, cycle counted in the memory-lift baseline
```

This matters because the verification doc already frames memory as a *measured* lift, not an assumed one: "Memory lift (fold-memory adapter): planning quality with/without precedent retrieval on the frozen golden set. GATE: baseline (memory off) recorded first" (`verification-benchmarking.md` §4). The degrade mode is therefore also the **experimental baseline** — the feature gate and the A/B protocol are the same switch, which is exactly what makes the lift claim honest.

### 4.4 Separation of concerns: memory ≠ context cache

The memory adapter and the context compiler (§3) are different components and must not merge:

- **Memory answers "what happened before?"** — episodic, curated by LEARN, gated.
- **Context answers "what does the model see now?"** — per-stage budget (§1), rung policy (§2), compression (§3).

Headroom itself ships a cross-agent memory feature; Margin does not use it for loop state. Loop memory is the fold adapter (proven, benchmarked, ADD-only); headroom-class compressors are payload tools. Keeping them separate keeps the memory-lift GATE attributable to one component.


## 5. Token accounting

Compression is not free just because it saves tokens — it *moves* tokens between ledgers, and Margin's economics require the movement to be visible. Two rules from the sibling docs bind here:

- `llm-gateway.md` rule 2: *"Every gateway call carries a Margin action-id header; … Token counts MUST be recorded per call — no amortized guessing."*
- `verification-benchmarking.md` §4: *"Compression lift (headroom): tokens-in vs tokens-to-model per boundary"* — the GATE metric.

### 5.1 The accounting rule

**Every compression step — every rung transition and every rung-3 pass — logs `tokens_in` / `tokens_out` to the cost ledger's C_model line, tagged with stage, rung, action-id, and the plan that carried the call.**

Concretely, one RESEARCH call through the context compiler produces:

```json
{
  "action_id": "act_20260914_c0142",
  "stage": "RESEARCH",
  "ledger_line": "C_model",
  "rung": 3,
  "tokens_in": 10414,            // what the artifact held before compression
  "tokens_to_model": 1260,       // what actually left for Bifrost
  "tokens_out_model_response": 743,
  "plan": "kimi-coding",         // which of the five plans paid for it
  "compressor": "smartcrusher/json",
  "provenance": "receipt:0x9f2…",
  "ts": "2026-09-14T09:12:04Z"
}
```

(The `tokens_in → tokens_to_model` pair is the exact shape the verification doc's compression-lift metric consumes; the numbers here illustrate the schema, not a measurement — see §7.)

### 5.2 Why both sides of the pipe are booked

1. **C_model reconciles to Bifrost telemetry within 1% per cycle** (gateway acceptance criterion). If compression happened inside the gateway, the ledger would only ever see post-compression counts and the pre-compression volume — the loop's true information diet — would be invisible. Client-side placement (§3) makes both numbers observable at the caller.
2. **Compression savings are a claim, so they get the three-column treatment.** "Saved 57%" is reported as {quality delta on golden set, tokens saved, baseline}, same as any other result (`verification-benchmarking.md` §2.2) — headroom's own proof table does exactly this: 55,957 → 24,340 tokens (57%) on the SRE scenario, with GSM8K/TruthfulQA deltas of ±0.000/+0.030 at N=100, honestly noted as inside the confidence interval (README, "Proof").
3. **Telemetry gaps still book conservative.** If a compression log line is missing for a window, C_model books at the plan-card ceiling for that window — never under-count (`llm-gateway.md` failure table).
4. **The headline ratio stays honest.** Cost per realized dollar = C_total / realized revenue; C_model includes *response* tokens too (output is 5× input on Opus-class models — headroom's output-shaper rationale, README "Output token reduction"). Margin's budget table (§1) caps inputs; response-side frugality (terse stage prompts, structured outputs) is enforced by prompt policy per stage.

### 5.3 What the numbers feed

- **Nightly compression-lift report** per stage × payload class: tokens_in vs tokens_to_model, decision-quality delta vs the −1% GATE (§2.2). A class that breaches the GATE auto-demotes to lossless rung on the next cycle — the tightening is mechanical, not a judgment call.
- **Plan-mix economics**: because every log line carries its plan, the supervisor can see when a stage's cost profile drifts (e.g. RESEARCH creeping from Kimi to a pricier tier) and re-pin the fallback chain (`llm-gateway.md` rule 1 — chain choice is Margin's policy input).
- **Quota-window tracking**: per-plan token sums feed the supervisor's 5h/weekly subscription-window state, which drives demotion in the fallback chain (`llm-gateway.md` rule 3).


## 6. Context window per plan class

The five plans (mapping and fallback chains: `llm-gateway.md`) are not interchangeable context windows. Stage budgets (§1) must fit the plan that will actually carry the call, *after* fallback — a 60k-token RESEARCH prompt that falls back from Kimi to a plan whose window is smaller must fail safe, not silently truncate.

### 6.1 Roles

| Plan (Bifrost route) | Long-context role in Margin | Stages it primarily carries | Budget fit (from §1) |
|---|---|---|---|
| **opencode go** (native) | Long-context planning workhorse; first in the `planner` chain | DIAGNOSE, GENERATE, SELECT-explain, LEARN | all stage budgets ≤ 12k — comfortable |
| **GLM coding** (anthropic + BaseURL) | Long-context second in `planner` and `codegen` chains; first fallback for planning stages | DIAGNOSE, GENERATE, EXECUTE-capability authoring | ≤ 12k — comfortable |
| **Kimi coding** (anthropic + BaseURL) | **Web-scale context** — head of the `research` chain; the only plan whose role is specifically to swallow big raw-ish payloads | RESEARCH (≤ 60k compressed-raw) | the RESEARCH budget exists *because* this plan heads the chain |
| **MiniMax** (token plan) | Cheap extraction/summary/classification tier (`margin/cheap` chain head) | OBSERVE structuring assist, ATTRIBUTE narration, rung-1 extraction passes | ≤ 8k — comfortable |
| **Codex Pro** (conditional passthrough) | Premium tier, human-operator only, pending the OAuth caveat in `llm-gateway.md` | none in the autonomous loop | n/a while conditional |

### 6.2 Window discipline (three rules)

1. **Budgets are declared against the chain, not the head.** A stage's context budget must fit the **smallest window in its fallback chain**, because fallback is the normal case, not the exception (quota windows trip; `llm-gateway.md` rule 3). If the chain's smallest member can't hold the budget, the budget shrinks or the chain grows — the prompt never silently truncates. Silent truncation of a ledger delta is a correctness bug of the same class as a rounded decimal.
2. **Fallback never changes rung policy.** Which plan carries a call can change mid-stream; whether its payload is verbatim/extract/scalar/compressed (§2) cannot. Rung policy is owned by the context compiler client-side (§3) and travels with the payload, not with the provider.
3. **Long-context ≠ license.** Kimi's web-scale window is not permission to skip compression. The RESEARCH budget (≤ 60k *after* rung-3 compression) exists because (a) cost per realized dollar is the headline metric and RESEARCH is the dominant token sink, and (b) the lossless-for-planning GATE (§2.2) applies to any payload that feeds a decision — a 200k raw dump is a planning-quality risk even when the window holds it. Compression first, long-context second.

### 6.3 Honest caveat on window sizes

`llm-gateway.md` verifies the *routing mechanics* (provider config, BaseURL overrides, passthrough) against Bifrost source, but records **no verified context-window numbers per plan** — subscription-plan windows and quota semantics change upstream and were deliberately left as build-phase checks there. This doc therefore declares budgets in tokens and requires the acceptance test below rather than quoting window sizes it cannot cite. Numbers to pin at build phase (day 1–2), from provider docs + a live probe per plan:

- opencode go `/v1/responses` max input; GLM/Kimi/MiniMax Anthropic/OpenAI-compatible endpoint limits per model behind each plan;
- whether truncated-at-provider requests error (then Bifrost fails over — good) or silently clip (then rule 1 above must catch it client-side — enforced by echoing a payload checksum in the first/last bytes and verifying the response engages with both).

**Acceptance criterion (this doc):** every stage × plan-class combination in actual use has a recorded `max_observed_context` and `max_allowed_budget` pair in the supervisor state; any call that would exceed the chain-minimum window is refused **before** the gateway call and logged as `context_overflow {stage, plan_chain, tokens}` — refuse-and-log, never truncate.


## 7. Honesty table: verified vs design

Per the verification doc's discipline — an unverified claim is a liability, not an asset — this table separates what this doc cites from real sources vs what is Margin design awaiting measurement.

| Claim in this doc | Status | Source / evidence |
|---|---|---|
| Headroom exists; local compression layer; library + proxy + MCP modes; Apache-2.0 | **Verified** | `headroomlabs-ai/headroom` README (fetched 2026-09-14) — "compress(messages) in Python or TypeScript", "headroom proxy --port 8787", license badge |
| Headroom pipeline: ContentRouter → SmartCrusher (JSON) / CodeCompressor (AST) / Kompress-v2-base (text); CacheAligner; CCR reversible compression | **Verified** | README "How it works", "What's inside" |
| Headroom proof numbers: 10,144 → 1,260 tokens with same FATAL found; SRE 55,957 → 24,340 (57%); GSM8K ±0.000, TruthfulQA +0.030 @ N=100 (inside CI); compression 0.21 ms p50 @ 10k tokens | **Verified** (as *their* published, seeded, reproducible benchmark; not re-run by Margin) | README "Proof"; `benchmarks/index_proof_table.py --seed 20260902`; `python -m headroom.evals suite --tier 1` |
| Headroom runs locally; no prompt/file content sent anywhere to be compressed | **Verified** (claim) | README intro; "Compared to" table contrasting hosted competitors |
| Margin compression budgets per stage (§1), ~120k tok/cycle worst case | **Design** — working budgets, to be tuned against first dogfood cycles | This doc; GATE mechanism in `verification-benchmarking.md` §4 |
| Four-rung ladder & lossless-for-planning rule (§2) | **Design**, implementing the verified sibling rule: "quality delta ≥ −1% decision-quality, else tighten to lossless" | `verification-benchmarking.md` §4 (compression lift GATE); ladder is this doc's own structure |
| Client-side / sidecar placement, Bifrost stays clean (§3) | **Verified as decision** (already pinned in sibling doc) | `llm-gateway.md` rule 4 |
| Token accounting shape: per-call tokens-in/tokens-out to C_model (§5) | **Verified as decision** (rule exists); JSON schema in §5.1 is **design** | `llm-gateway.md` rule 2; `verification-benchmarking.md` §2.4 |
| fold memoryfold: ADD-only episodic, entity/temporal retrieval, benchmarked | **Verified as substrate claim** (fold is private; Margin cannot independently re-run here) | Margin README "What already exists"; `docs/ARCHITECTURE.md` layer status |
| Feature gate + no-precedent degrade mode (§4.3) | **Design**; doubles as the memory-lift A/B baseline arm | This doc; `verification-benchmarking.md` §4 memory-lift GATE |
| Plan long-context roles (§6.1: Kimi=web-scale research, opencode go/GLM=planning, MiniMax=cheap tier) | **Derived** from chain assignments already pinned in `llm-gateway.md` §Fallback chains — role framing is this doc's | `llm-gateway.md` "Fallback chains" |
| Concrete context-window sizes per plan | **Unverified — deliberately unpinned**; build-phase day 1–2 probe required (§6.3) | No citable source recorded; `llm-gateway.md` likewise defers |
| Whether headroom specifically (vs a headroom-*style* compressor) ships in Margin | **Open** — evaluation candidate, not a commitment; Rust-side integration cost is real (headroom ships Python/TS, not Rust) | README install methods (PyPI/npm/Docker); this doc §3 keeps the seam abstract |

### Sources

- Headroom README (raw, fetched 2026-09-14): https://raw.githubusercontent.com/headroomlabs-ai/headroom/main/README.md — repo: https://github.com/headroomlabs-ai/headroom · docs: https://docs.headroomlabs.ai/docs · model: https://huggingface.co/chopratejas/kompress-v2-base
- `docs/architecture/llm-gateway.md` (Bifrost decision, five-plan mapping, rules 1–4, acceptance criteria)
- `docs/architecture/verification-benchmarking.md` (measurement discipline §2, R2 suites §3, loop benchmarks §4 incl. compression-lift GATE)
- `README.md` (loop, fold substrate claims, hard economic rules) · `docs/ARCHITECTURE.md` (layer status) · `docs/tameion-build-brief.md` (decision cycle §"Decision cycle", Headroom row in system table)

