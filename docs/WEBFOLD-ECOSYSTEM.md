# Webfold ecosystem — actual state, recorded 2026-09-28

> **Read this first.** This is a *snapshot* from 2026-09-28 and the numbers in it are the numbers of that day. The
> repository identities have been updated since (the `Peregrine` org is `webfold-ai`, `benchfold` is `agent-evals`,
> `Peregrine/margin` is `webfold-ai/telos` at `margin/`), and the org now holds **79 repositories** (measured
> 2026-11-29) rather than the 94 this snapshot counted. Nothing else in the snapshot has been re-measured.

This document records the **actual** state of the Peregrine substrate and what
work is currently in flight, as verified from three sources:

1. `gh api orgs/webfold-ai/repos` — webfold-ai GitHub org (94 repos at the time of this snapshot)
2. `orca orchestration run-list` — 13 active orchestration runs
3. `git log --since="7 days ago"` per repo — recent activity

This is **not** the architecture plan. It is the as-of-now ground truth that
every other Peregrine planning doc should reference.

## webfold-ai GitHub org — 94 repos, 76 pushed in last 7d (as of 2026-09-28)

### Substrate (the Rust-native replace-pi layer) — ACTIVE

| Repo | What it is | Status |
|---|---|---|
| `peregrine-coding-agent` | Peregrine fork of `earendil-works/pi` (oh-my-pi flatten done) | ACTIVE — this repo |
| `peregrine/agent-evals` | Eval suite, 110+ adapters, **renamed from benchfold** | ACTIVE |
| `peregrine/memorybench` | Memory evaluation harness (scifact, LongMemEval) | ACTIVE |
| `peregrine/memoryfold` | Episodic memory + BM25 + FusionModel (RRSI search) | ACTIVE |
| `peregrine/modelfold` | ML primitives — spectral, AutoUnit, countlm | ACTIVE |
| `peregrine/wirefold` | Codec/syntax/error/lock | ACTIVE |
| `peregrine/wirefold-bench` | Bench harness for wirefold (private) | ACTIVE |
| `peregrine/apeiron` | Two-slot algebra, hashmap-trinity | ACTIVE |
| `peregrine/kleis` | AOF KV log (replaces SQLite append-only) | ACTIVE |
| `peregrine/sangdb` | Lorelake ontology store | ACTIVE |
| `peregrine/sangdb-core` | The real DB engine (rel/kv/sql/changelog faces) | ACTIVE |
| `peregrine/sangdb-server` | Sangdb service binary | ACTIVE |
| `peregrine/verdict` | Typed decision layer (formerly `tim`) | ACTIVE |
| `peregrine/guardfold` | Split-conformal admission guard + tier switchyard | ACTIVE |
| `peregrine/telos` | Cedar + ZEN JDM + OPA policy gate (4 sub-crates) | ACTIVE |
| `peregrine/telos-verify` | Formal Lean proofs for telos | ACTIVE |
| `peregrine/sangsec` | SangSec.lean ported to Rust, agent scanner, LSM sandbox | ACTIVE |
| `peregrine/conduit` | MCP federation, hcom, artifact server, code mode, **absorbed syndesi runtime** | ACTIVE |
| `peregrine/transport` | TCP/TLS/DNS/signed-dialkeys (just landed 2026-09-27) | ACTIVE |
| `peregrine/bedrock` | Runtime foundation (HTTP client/router/proxy) | ACTIVE |
| `peregrine/biota` | Application monorepo (sheets/docs — Pillar 8 cell CRDT) | ACTIVE |
| `peregrine/service-twin` | Digital-twin projection loop over ontology | ACTIVE |
| `peregrine/spbench` | Benchmark runner + eBPF observation (subsumes CodSpeed) | ACTIVE |
| `peregrine/ai-gateway` | LLM gateway with OpenTelemetry + headroom + telos | ACTIVE |
| `peregrine/superdocuments` | Doc/media parsing/conversion (webfold facade) | ACTIVE |
| `peregrine/webfold` | URL → clean markdown | ACTIVE |
| `peregrine/webfold-bench` | Webfold testing/chaos engineering | ACTIVE |
| `peregrine/webfold-fleet` | Webfold warm pool, autoscaler, geo-router | ACTIVE |
| `peregrine/web-search-bench` | Web/search + deep-research bench federation | ACTIVE |
| `peregrine/framefold` | HTML-style → video frames (no browser) | ACTIVE |
| `peregrine/transcode` | Pure Rust PNG/JPEG/AAC/AV1/H264/FLAC/MP3 | ACTIVE |
| `peregrine/termfold` | Terminal I/O kernel (raw mode, ANSI, ratatui compat) | ACTIVE |
| `peregrine/glossa` | i18n compiler + spec verification | ACTIVE |
| `peregrine/diagram-design` | textfold diagram/graph layout (split out of syndesi) | ACTIVE |
| `peregrine/investfold` | TWN marketing/sales research (extracted from fold) | ACTIVE |
| `peregrine/seed-format` | (no description) | ACTIVE |
| `peregrine/aim` | NHI provider + RFC 8693 token exchange (WIMSE identity) | ACTIVE |
| `peregrine/wimse` | SPIFFE/WIMSE URI parsing | ACTIVE |
| `peregrine/pii-redactor` | On-device PII/secrets redaction (Dioxus, no network) | ACTIVE |
| `peregrine/pii-svc` | PII service (companion to pii-redactor) | ACTIVE |
| `peregrine/agentvfs` | Agent virtual filesystem | ACTIVE |
| `peregrine/autofold-standalone` | agent-behavior distillation via GBM + conformal guards | ACTIVE |
| `peregrine/swarm` | Swarm prediction in one collapse pass (rotor + hashmap-G) | ACTIVE |
| `peregrine/workfold` | **NEW** — Shared unit-of-work primitives (WorkOrder, WorkItem, Change, tracker ontology) — landed 2026-09-27 | ACTIVE |
| `webfold-ai/workflow-worker` | Long-lived saga-executing daemon (signed-envelope queue); builds on the private `webfold-ai/hosting-core` | ACTIVE |
| `peregrine/fleet-daemon` | Long-lived health-probe + alerting | ACTIVE |
| `peregrine/fleet-health` | Fleet health probes | ACTIVE |
| `peregrine/sre-alerting` | Probe → alert pipeline | ACTIVE |
| `peregrine/relayfold` | (k8s/Helm chart for Peregrine substrate) | ACTIVE |
| `peregrine/relayfold-bench` | Relayfold bench | ACTIVE |
| `peregrine/tokenizer` | (tiktoken-style BPE) | ACTIVE |
| `peregrine/lexigraph` | (no description) | ACTIVE |
| `peregrine/sdirstat` | Cross-platform FS indexer (Rust) | ACTIVE |
| `peregrine/sdirstat-desktop` | Tauri shell for sdirstat | ACTIVE |
| `peregrine/arxiv-search` | arXiv search MCP server (Rust) | ACTIVE |
| `peregrine/youtube-transcript-mcp` | YouTube transcript MCP (270× faster than js) | ACTIVE |
| `peregrine/autonoma-gui` | Open-source Grok Bot alternative | ACTIVE |
| `peregrine/pex` (no github) / `peregrine-experiments` | Rust experiments (moved out of fold/modelfold/examples/) | ACTIVE |
| `peregrine/research` | TWN/SanguineHost research drafts | ACTIVE |
| `peregrine/superdocuments` | Document/media parsing | ACTIVE |
| `peregrine/sentryfold` | (no longer on github — superseded) | DEAD |
| `peregrine/benchfold` | (no longer on github — renamed to `agent-evals`) | DEAD |
| `peregrine/zoetrope` | Claude Code session visualizer | INACTIVE (per user) |
| `peregrine/syndesi` | "Wirefold multi-agent TUI — syndesi (formerly ferrousgate)" — last push 2026-09-22 | DORMANT |
| `peregrine/syndesi-webui` | Syndesi web UI (Rust/Wasm, bedrock::ui/domfold) | ACTIVE |
| `peregrine/foundry` | Stealth venture product repo | ACTIVE |
| `peregrine/foundry-marketing` | Foundry marketing | ACTIVE |
| `peregrine/web-agents-marketing` | Web-agent marketing site | ACTIVE |
| `peregrine/peregrine-website` | Peregrine portfolio | ACTIVE |
| `peregrine/peregrine-webgui` | Peregrine web UI | ACTIVE |
| `peregrine/glossa-website` | Glossa marketing site | ACTIVE |
| `peregrine/webfold-website` | Webfold marketing site | ACTIVE |
| `peregrine/margin-site` | Margin (commercial) marketing site | ACTIVE |
| `peregrine/peregrine-sdk` | (no description) | ACTIVE |
| `peregrine/peregrine-api` | Headless research API on bedrock + fold + wirefold | ACTIVE |
| `peregrine/peregrine-evals` | Sovereign eval orchestration, 16 layers × 4 modes | ACTIVE |
| `peregrine/peregrine-experiments` | Rust experiments (self-contained examples) | ACTIVE |
| `peregrine/peregrine-coding-agent-wizard` | External agent-CLI setup (claude/codex) | ACTIVE |
| `peregrine/peregrine-webgui` | Peregrine web GUI | ACTIVE |
| `peregrine/appfold` | (TWN app scaffold) | ACTIVE |
| `peregrine/au-opendata-ontology` | (data ontology) | ACTIVE |
| `peregrine/caretaker` | caretaker — self-hosted, forge-neutral maintenance control plane | ACTIVE |
| `peregrine/intent` | Rust-native RRSI agent core; **now in `telos`** (`telos-core`, `telos-pure-core`, `telos-agent`, `telos-runtime`). The intent CLI/TUI/harness surfaces were removed from this repository, not ported | MIGRATED |
| `peregrine/margin` | Autonomous P&L business operator on Circle Arc (gate stack, ledger, attribution, evidence dashboard); **now in `webfold-ai/telos` at `margin/`** (own workspace, history preserved; moved there from this repository's `crates/margin/` on 2026-11-26, telos `MIGRATION.md` step (b); first imported @ 031339d, 2026-10-23). The `webfold-ai/telos` repo is **RETIRED**; `peregrine/margin-site` is still its own repo | MIGRATED |
| `peregrine/margin-site` | (commercial) | ACTIVE |
| `peregrine/domain-ontologies` | Domain ontologies extracted from bedrock | ACTIVE |
| `peregrine/ontology-forecast` | (ontology work) | ACTIVE |
| `peregrine/pademelon` | (small utility) | ACTIVE |
| `peregrine/peregrine-ng` | (migrated from old peregrine-trainer) | ACTIVE |
| `peregrine/ruler` | (textfold Ruler/Box/AFM) | ACTIVE |
| `peregrine/sentryfold` | (deprecated) | DEAD |
| `peregrine/tas-media-proxy` | Sovereign pure-Rust media proxy (Tasmanian Cloud) | ACTIVE |
| `peregrine/json-render` | (json output rendering) | ACTIVE |
| `peregrine/ferrousgate` | (renamed to syndesi) | DEAD |
| `peregrine/devux-marketing` | (marketing) | ACTIVE |
| `peregrine/AT-SPI2-cua` | AT-SPI2 bus for desktop agent interaction | ACTIVE |
| `peregrine/NLspec-Factory` / `NLSpec-MarketingSales` | (TWN internal) | ACTIVE |
| `peregrine/ml-marketing` | (TWN internal) | ACTIVE |
| `peregrine/fold` | (deprecated — replaced by extracted substrate) | DEAD |
| `peregrine/.github` | Org profile | ACTIVE |
| `peregrine/winget-pkgs` | (mirror for winget) | ACTIVE |
| `peregrine/service-planes` | (multi-tenant service plane) | ACTIVE |
| `peregrine/fold` | (the old monorepo, mostly dead) | DEAD |

## Active orchestration runs (orca CLI)

13 active runs. Coordinator terminals are other Pi/Claude sessions working
in parallel with this one. Each is a real piece of work, not a stub.

| Run ID | Coordinator | Objective (truncated) |
|---|---|---|
| `run_0869121a3b6c` | THIS Pi | "Consolidate memory-evaluation work from webfold-ai/memorybench into webfold-ai/agent-evals" (the cohesive-binary work; benchfold → agent-evals) |
| `run_23f12ce9b044` | `term_ff41a606` | "Integrate Webfold's existing Rust FlareSolverr service into the MCP scrape fallback" |
| `run_a61077079cde` | `term_335923ed` | "webfold housekeeping: move benchmarks/competitive to web-agents-marketing" |
| `run_79d8c1e9750c` | `term_7b7ebaa7` | "Ship Jev: HTTP service (jev_serve) on modelfold runtime" |
| `run_5f800c3f9294` | `term_8ae4e20a` | "Build lead-saturation map for crm: Prisma geocode schema, webfold+ABR backfill" |
| `run_54956d8134ca` | `term_bdbccb8b` | "Rewire memfold to persist through apeiron/wirefold O(1) disk-streaming" |
| `run_5f3b1d32de20` | `term_24c36e96` | "Syndesi capability subsumption: SWOT, RFC 2119, STE writing rules, Sol/Luna" |
| `run_055174ea4ce5` | `term_a962683e` | "Coordinate PostHog access diagnosis + Hogsend Docker/Ansible deploy" |
| `run_76b3840c909c` | `term_d9261a07` | "Central coordination: dedupe across 11 agent panes (syndesi-gate, webfold MCP)" |
| `run_8e3f1a71b341` | `term_9364b4ad` | "Resolve Webfold MCP hardening items 1-8 with review sidecars" |
| `run_a23083b66b90` | NONE | "SWOT + feature-gap: conduit + telos vs sondera-coding-agent-hooks (dead repo, lessons only)" |
| `run_b929735c05d4` | NONE | "Recovered orchestration work from a contract update" |
| `run_legacy_local` | NONE | "Legacy orchestration state (adopted; inspect only)" |

## Subsumed (per user direction)

- **syndesi (TUI agent) → conduit**: most of syndesi's runtime pieces
  (hcom, artifact server, agent_skill, federation, codemode, hooks, MCP)
  are now in `conduit`. The standalone `webfold-ai/conduit` repo (which absorbed syndesi) is dormant
  (last push 2026-09-22) and a few of its modules are still being
  absorbed. The TUI surface is `webfold-ai/peregrine-agent` (pi fork) and
  `webfold-ai/conduit` (web UI). Per user: "most of the code from
  syndesi is now in conduit".
- **benchfold → agent-evals**: the `benchfold` repo is DEAD. The
  repo was renamed to `webfold-ai/agent-evals` (description: "Fold-native
  agent eval suite. Single binary, 110+ adapters (MMLU, GPQA, agentbench,
  webarena, GAIA, etc). Closed-form scoring via memoryfold::qa::judge.
  **Renamed from benchfold.**"). The 81-crate memorybench workspace
  collapsed into a single `memorybench` binary; the 75-binary benchfold
  collapsed into a single `agent-evals` binary.
- **zoetrope** — present in repo list but per user "isn't really being used".
  The Claude Code session visualizer is not part of the active surface.
- **caretakers** (the maintenance plane) is the active fleet tooling —
  24 crates, OSSF Scorecard automation, evidence integration, campaign
  engine. Not a substrate primitive — it's an operator/control plane.
- **intent** (Rust RRSI agent core) is the substrate's own agent-loop
  evolution work. The core lives in `telos` (`telos-core`, `telos-pure-core`,
  `telos-agent`, `telos-runtime`; the consolidation is recorded in telos's
  `MIGRATION.md`). It is no longer in this repository: `crates/intent/` was
  removed, and its CLI, TUI and harness surfaces were not ported. The vendored
  legacy SubZeroClaw ELF experiment (`vendor/agent_loop/legacy`) moved with the
  core into telos.
- **margin** (autonomous P&L operator on Circle Arc: on-chain budget ->
  Cedar -> ZEN rules -> P&L constraint -> planner, event-sourced ledger,
  attribution holdouts, evidence dashboard) lives in `webfold-ai/telos` at
  `margin/` (moved there from this repository's `crates/margin/` on 2026-11-26 with its
  history; own Cargo workspace, excluded from the root one). The old repo
  is retired. `peregrine/margin-site` (marketing site) is a separate repo and
  was not migrated.
- **workfold** (just landed 2026-09-27) is the **canonical unit-of-work
  primitive** (WorkOrder, WorkItem, Change, tracker ontology). Per
  user: the metaharness subsumption plan is `intent + margin + telos`,
  with workfold providing the WorkOrder/WorkItem layer that those
  three share.
  The intent core is in `telos`, a sibling repo. This workspace takes only
  `telos-policy` and `telos-signature` from it, not the core. `margin` is
  in telos too (`margin/`, an excluded Cargo workspace; it moved from this repository on 2026-11-26). How margin's gate stack maps onto the agent harness is
  in `margin/docs/margin-in-the-harness.md` in telos.
- **conduit** is the canonical MCP/hcom/artifact server. The peregrine
  extensions in this repo already wired through conduit in commits
  `3733063` (artifact), `7cdc83f` (hcom), `fc62f83` (mcp).

## peregrine-agent's relationship to all this

- peregrine-coding-agent = the **pi-coding-agent fork** (oh-my-pi flattened
  in commit `d154bb75f6`). Substrate underneath: memoryfold, modelfold,
  kleis, wirefold, apeiron, sangdb, verdict, telos-policy, sangsec.
- The 15 Peregrine extensions (`extensions/peregrine-*.ts`) hook into the
  pi lifecycle events and dispatch into the Peregrine substrate.
- Future work (rust core rewrite) extends what we did with `crates/`
  in this repo — move pi-natives pieces into Peregrine substrate
  crates, subsume omp.sh TS+Python with Peregrine Rust.

## What to look at next (concrete)

- benchfold → agent-evals rename — done, just record in PeregrineCoding
- workfold landing — pull it in as a path-dep for peregrine-coding-agent
- transport landing — pull it in as the canonical socket layer
- memfold rewire (run_54956d8134ca) — wait for completion, then inherit
- syndesi capability subsumption (run_5f3b1d32de20) — wait for SWOT
- caretakers push to webfold-ai/caretaker (gitlab-only remote — needs
  caretakers-mediated push)
- memorybench cohesive-binary branches still need to be pushed to
  github.com/webfold-ai/memorybench
- agent-evals cohesive-benchfold branch still needs to be pushed to
  github.com/webfold-ai/agent-evals
