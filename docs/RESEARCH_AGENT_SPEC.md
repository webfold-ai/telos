# RESEARCH_AGENT_SPEC.md — TWN Research Agent

**Date:** 2026-09-15
**Workspace:** `/home/hermes`
**Stacks:** Operately · Syndesi · Kleis · Webfold · trace review · synthetic personas · benchmarks

---

## 1. Overview

Spec for a persistent research agent that investigates TWN's operating environment using the tools available in the workspace. The agent is invoked on demand, produces a named research artifact, and does not retain state between runs.

**In-scope tools:**
- Operately API (`~/bin/operately.py`, REST `/api/external/v1/*`)
- Syndesi (`~/projects/syndesi-gh/`) — sang-coder agentic coding harness with threat/PII gate
- Kleis (`~/projects/kleis/`) — kv/rel/fold/seal persistence primitives (stub present; real kleis is git-dependent)
- Webfold (`~/projects/fold/`, `webfold` binary) — headless browser, CDP, stealth scraping, markdown extraction
- Trace review — `tmp_trace*.py` scripts in `/home/hermes/`, `bench_webfold.py`
- Synthetic personas — `tmp_golden*.py`, `tmp_q*.py` probe/data scripts
- Benchmarks — `bench_webfold.py` (Firecrawl 819-URL recall benchmark), `benchmark-campaigns` skill

**Out-of-scope:** autonomous long-running agents (see `long-running-agents` skill), Margin hackathon cycles (see `margin-operator` skill).

---

## 2. Research Scenarios

### 2.1 Operately Surface Audit

**Goal:** Enumerate and smoke-test the Operately API surface against the live TWN tenant.

**Steps:**
1. `GET /api/external/v1/people/get_me` — token identity
2. `GET /api/external/v1/spaces/list` — space inventory
3. `GET /api/external/v1/projects/list` — project inventory
4. `GET /api/external/v1/goals/list` — goal inventory
5. `GET /api/external/v1/tasks/list` — task inventory
6. For each: record shape, field names, pagination cursor, error cases

**Output:** `research_operately_api.md` — endpoint inventory, field map, anomaly list.

---

### 2.2 Syndesi Agentic Harness Review

**Goal:** Assess the current state of the sang-coder harness (Syndesi) for TWN use.

**Steps:**
1. Read `~/projects/syndesi-gh/HANDOVER.md` — current capability state
2. Read `~/projects/syndesi-gh/README.md` — setup and invocation
3. Run `gateway --help` (if binary present) or `cargo run --release -- --help` from syndesi-gh
4. List available tools, permission model, threat scan behavior
5. Identify capability gaps vs. the handover spec (2026-06-27)

**Output:** `research_syndesi.md` — capability matrix, gaps, invocation examples.

---

### 2.3 Webfold Benchmark Run

**Goal:** Measure webfold recall/precision against the Firecrawl ground-truth dataset.

**Steps:**
1. Locate `webfold` binary (`~/projects/fold/target/release/webfold` or `which webfold`)
2. Run: `python3 /home/hermes/bench_webfold.py --webfold-bin <path> --fastcrw-bin <path> --compare`
3. Collect: pass rate, 5-gram recall, latency distribution, error breakdown
4. Compare against last recorded baseline if `results/` exists in fold repo

**Output:** `research_webfold_bench.md` — score table, error analysis, regression vs. baseline.

---

### 2.4 Kleis KV + Fold Primitives Audit

**Goal:** Verify kleis kv/fold/seal capabilities and integration points with the fold stack.

**Steps:**
1. Read `~/projects/kleis/README.md` or `AGENTS.md`
2. List all kv, rel, fold, seal operations available
3. Check if the stub in `src/lib.rs` differs from the real implementation (git-dependent)
4. Identify any `TODO` or `FIXME` in the stub
5. Attempt to run `cargo test -p kleis` if possible

**Output:** `research_kleis.md` — capability inventory, stub vs. real delta, integration notes.

---

### 2.5 Synthetic Persona Benchmark (Qwen Probe)

**Goal:** Evaluate current Qwen model configurations on synthetic persona tasks.

**Steps:**
1. Read `config_Qwen_*.json` in `/home/hermes/` — model configs
2. Run probe: `python3 qwen3_probe.py` (if binary/endpoint available)
3. Score responses against expected persona behavior
4. Compare across Qwen3-8B, Qwen3-30B-A3B, Qwen3-235B-A22B configs

**Output:** `research_qwen_persona.md` — per-model accuracy, latency, config differences.

---

### 2.6 Trace Review (Fold Stack)

**Goal:** Validate recent fold stack traces against expected invariants.

**Steps:**
1. List `tmp_trace*.py` files in `/home/hermes/`
2. Run each trace script, capture output
3. Check for invariant violations (zero-count, negative latency, missing fields)
4. Cross-reference against `fold/STATE.md` or `fold/dod/` if present

**Output:** `research_trace_review.md` — invariant pass/fail table, anomaly detail.

---

## 3. Invocation

The research agent is **not a persistent daemon** — it is invoked per scenario:

```bash
# Smoke test Operately
hermes "Run research scenario 2.1 (Operately Surface Audit) and write research_operately_api.md to /home/hermes/"

# Run webfold benchmark
hermes "Run research scenario 2.3 (Webfold Benchmark) against ~/projects/fold/target/release/webfold, write research_webfold_bench.md"

# Full research sweep
hermes "Run all research scenarios from RESEARCH_AGENT_SPEC.md section 2, write artifacts to /home/hermes/research/"
```

Each scenario is independent; run one or many.

---

## 4. Output Naming Convention

```
/home/hermes/research/
  research_operately_api.md
  research_syndesi.md
  research_webfold_bench.md
  research_kleis.md
  research_qwen_persona.md
  research_trace_review.md
  research_MANIFEST.json   # index of all artifacts: scenario, date, status, file
```

---

## 5. Quality Bar

- Every artifact includes a **Findings Summary** section (≥3 bullets, specific)
- Every claim is backed by a command output or file excerpt (cite `file:line` or `cmd:output`)
- No LLM guesswork — if a tool fails, report the error and skip that check
- If a scenario cannot run (missing binary, network, auth), write a `research_<name>.BLOCKED.md` noting the blocker

---

## 6. Dependencies

| Dependency | Source | Status |
|---|---|---|
| Operately API token | `~/.hermes/.env` (`OPERATELY_API_TOKEN`) | ✅ configured |
| webfold binary | `~/projects/fold/target/release/webfold` | needs build |
| syndesi binary | `~/projects/syndesi-gh/` (`cargo build --release`) | needs build |
| Kleis real implementation | `~/projects/kleis/` (git-dependent) | stub only |
| Qwen probe | `qwen3_probe.py` in `/home/hermes/` | present |
| Firecrawl dataset | `bench_webfold.py` (auto-downloads) | present |
