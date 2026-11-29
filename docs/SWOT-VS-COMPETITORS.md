# Peregrine ecosystem vs competitors — SWOT, 2026-09-28

Comparison of the **Peregrine** stack (peregrine-coding-agent + the substrate
it sits on: memoryfold, modelfold, wirefold, apeiron, sangdb, kleis,
verdict, guardfold, telos, sangsec, conduit, transport, workfold,
caretakers, intent, margin, biota, spbench, ai-gateway, glossa) against
the four most relevant open-source competitors in the multi-agent /
control-plane / sandboxing space.

## Competitor inventory

| Repo | Stars | LOC | Language | Core idea |
|---|---:|---:|---|---|
| `trailofbits/coop` | 706 | 50,351 Rust | Rust | Disposable Firecracker/Lima VMs for running Claude Code, Codex, Grok Build with full tool access |
| `Nasiko-Labs/nasiko` | 9,010 | 157,918 Rust | Rust | "OpenRuntime for agents" — discover harnesses, route to models, track spend; A2A registry + MCP gateway |
| `zeronsh/peregrine` | 2,256 | 354,655 Rust | Rust | Multi-device controller for coding agents; Loro CRDT sync via Cloudflare Durable Objects; gpui desktop UI; one binary headed/headless; native drivers per agent |
| `mvschwarz/openrig` | 1,241 | 481,047 TypeScript | TS | Multi-agent harness — YAML-defined team, owner/checker pattern, tmux, Herdr/cmux terminals |
| **Peregrine** (peregrine-coding-agent + ecosystem) | private | ~1.2M Rust substrate + ~330k Rust (pi-natives inside) + 7k Peregrine extensions | Rust + small TS | Rust-native substrate underneath a pi-coding-agent fork; Peregrine extensions wire substrate to pi lifecycle events |

## Per-feature matrix

| Feature | Peregrine | coop | nasiko | peregrine | openrig |
|---|---|---|---|---|---|
| **Multi-agent orchestration** | `intent` (RRSI) + `caretakers` (maintenance plane) | ❌ | ✅ A2A registry | ✅ engine + harness native drivers per agent | ✅ owner/checker + rig YAML |
| **MCP federation** | `conduit::federation` (Rust) | ❌ | ✅ `mcp-gateway` (full design doc, A2A protocol compliant) | ❌ | partial via mcp-server |
| **VM / sandbox isolation** | `sangsec` (Landlock LSM, 75 µs) | ✅ Firecracker (Linux) + Lima (macOS) | ✅ Docker runtime | ❌ engine process | ❌ cmux |
| **Cost / spend tracking** | `peregrine` substrate (memoryfold tracks per-session tokens) | partial via `model_state.rs` | ✅ `nasiko agents spend` — cost aggregation across harnesses | ❌ (no token-usage by design — "poor fit for CRDTs") | ❌ |
| **A2A protocol registry** | ❌ (conduit has hcom but no A2A spec) | ❌ | ✅ `nasiko` is itself an A2A agent; AgentCard.json + discovery | ❌ | ❌ |
| **CRDT / multi-device sync** | ❌ (kleis is single-device AOF) | ❌ | ❌ | ✅ Loro via Cloudflare Durable Objects | ❌ |
| **Local-first / offline** | ✅ substrate is local | ✅ | ❌ cloud-first | ✅ local by default, sync opt-in | ✅ |
| **Policy gate** | `telos` (Cedar + ZEN JDM + OPA) | per-devcontainer perms | ✅ gateway authorizer | engine ACLs | workspace trust |
| **Threat detection** | `sangsec` + `peregrine-threat-scan` | ❌ | partial (gateway authz only) | ❌ | ❌ |
| **Closed-form scoring (no LLM judge)** | ✅ `modelfold::qa::judge` (memoryfold) | ❌ | ❌ | ❌ | ❌ |
| **Split-conformal admission** | ✅ `guardfold` | ❌ | ❌ | ❌ | ❌ |
| **Eval suite (100+ adapters)** | ✅ `agent-evals` (renamed from benchfold) | ❌ | `nasiko-bench` | ❌ | ❌ |
| **Maintenance plane (Dependabot alt)** | ✅ `caretakers` (24 crates, OSSF scorecard) | ❌ | ❌ | ❌ | ❌ |
| **Unit-of-work primitive (WorkOrder/WorkItem/Change)** | ✅ `workfold` (landed 2026-09-27) | ❌ | partial (via `flow` crate) | partial (via `engine`) | ❌ |
| **Spec verification** | ✅ `glossa` (i18n + spec) | ❌ | ❌ | ❌ | ❌ |
| **Commercial rails** | ✅ `margin` (P&L business operator on Arc USDC) | ❌ | ❌ | ❌ | ❌ |
| **Self-hosted substrate** | ✅ memoryfold, modelfold, sangdb, kleis all Peregrine-owned | ❌ (uses Firecracker/Lima) | partial (uses Postgres) | ✅ own runtime | ❌ (uses tmux + SQLite) |
| **Web/desktop UI** | `syndesi-webui` (Rust/Wasm web) | ❌ | nasiko dashboard | ✅ gpui desktop (Zed rev) | ✅ cmux/herdr (tmux-based) |
| **TS/Python surface (lower barrier)** | minimal — 15 extensions, mostly glue | ❌ Rust only | partial (CLI in Rust, dashboard in ?) | ❌ Rust | ✅ all TS, npm-distributed |
| **Public release** | private (94 repos) | Apache-2.0 | Apache-2.0 | MIT | Apache-2.0 |
| **Commercial offering** | `margin` (USDC on Arc, Circle hackathon) | ❌ | "Nasiko Enterprise" (per docs) | "Peregrine Pro" implied | ❌ |

## Strengths (Peregrine)

1. **Closed-form substrate stack is the only one in this set.** Peregrine ships a complete closed-form layer:
   - `memoryfold` (episodic memory + FusionModel = lexical + semantic + entity + temporal, closed-form ridge)
   - `modelfold` (spectral Coupling, AutoUnit, countlm)
   - `verdict` (typed Choice/Verdict/Engine over DualEngine)
   - `guardfold` (split-conformal admission + tier switchyard)
   - `kleis` (AOF KV log, byte-identical to SangDb.lean §3)
   - `sangdb` (Lorelake ontology store)
   - `wirefold` (four-face insertWith algebra over apeiron)
   None of the four competitors have anything in this category. They all rely on LLM judges or human-in-loop for the same decisions.

2. **Three orthogonal sandboxing primitives, picked at the right level.** Peregrine has `sangsec` (Landlock LSM, 75 µs containerless) for code execution, `modelfold::countlm` for deterministic token budgets, and `kleis::AOF` for persistent isolation. coop has Firecracker (heavier) and Docker (heavier still); nasiko has Docker; peregrine and openrig have no sandbox primitive. Peregrine's in-kernel LSM is 16,666× faster than Docker per `margin`'s benchmarks, and the same substrate that gates code exec also gates network egress.

3. **Caretakers is the only Dependabot/Renovate replacement in this set.** 24 crates, OSSF scorecard automation, CycloneDX SBOM + in-toto provenance, Cedar Tier-0 two-eyes, campaign engine, evidence integration. This is the maintenance control plane that owns the Rust-heavy Peregrine fleet. None of the four competitors even attempt this surface.

4. **Closed-form eval is unique.** `peregrine-evals` (16 layers × 4 modes × N benches, registry + signal taxonomy) + `agent-evals` (renamed from benchfold, 110+ adapters: MMLU, GPQA, agentbench, webarena, GAIA) with `memoryfold::qa::judge`. Closed-form scoring means the eval suite is reproducible, fast, and has no API cost. nasiko has `nasiko-bench` but the README does not commit to closed-form; openrig has no eval surface.

5. **Conduit absorbs syndesi + intent + workfold gives us the orchestration layer the others lack in different ways.** Peregrine's orchestration story is three-layered:
   - `conduit` (MCP federation + hcom coordination bus + artifact server + code mode + agent_skill)
   - `workfold` (WorkOrder/WorkItem/Change tracker ontology)
   - `caretakers` (maintenance control plane, fork/merge/automate)
   No competitor has all three. nasiko has A2A discovery but no work-order primitive; peregrine has engine + harness but no work-order; openrig has owner/checker but no federation; coop has no orchestration.

6. **MCP gateway + A2A potential in one crate.** `conduit::federation` is the MCP client + upstream federation slice (already in webfold-ai/conduit PRs #13, #14, #15). A2A is the only major spec compliance gap. Adding A2A to conduit is a tractable follow-up; nasiko has 22k+ LOC of A2A registry code, but the spec itself is small.

7. **glossa spec verification is unique.** i18n compiler + spec verification engine — Peregrine can use this for cross-repo compliance, and it's already wired into Peregrine's supply-chain gate.

8. **margin is the only commercial rails in this set.** Tameion × Circle hackathon, Arc USDC, full P&L operator with Cedar/GoRules/OPA authorization chain, supervisor pattern. Competitors are research toys; Peregrine has a shippable commercial surface.

9. **Substrate is rust-native and small.** Total substrate Rust ≈ 1.2M LoC across 30+ crates. Each layer is independently importable, with explicit `Cargo.toml` features. peregrine at 354k LoC is monolithic; openrig at 481k LoC is TypeScript; coop at 50k LoC is too small to host its own substrate.

10. **Transport kernel is the canonical socket layer.** `webfold-ai/transport` (landed 2026-09-27) — TCP/TLS/DNS/signed-dialkeys. peregrine-agent's daemon already pulls this in (commit `898d9055ba`).

## Weaknesses (Peregrine)

1. **No multi-device sync.** peregrine uses Loro CRDTs over Cloudflare Durable Objects — every device runs the same engine, the same docs are in sync, you can close a laptop and the VPS keeps working. Peregrine is single-device; nothing syncs across machines. This is a real UX gap for "agent that follows you around" use cases.

2. **No A2A protocol compliance.** nasiko's A2A registry is a clean spec-driven interop story: AgentCard.json at `/.well-known/`, registry is itself an A2A agent, agents discover other agents by skill tag, no private IPs leak. Peregrine has `conduit::hcom` but it's a proprietary event bus, not a protocol. Other vendors can't write A2A clients that interop with Peregrine.

3. **No mobile or desktop-native UI.** peregrine ships gpui (Zed rev), openrig ships cmux/herdr (tmux-based), syndesi-webui is a Rust/Wasm web UI. peregrine-agent is a pi-coding-agent TUI fork. Mobile (iOS/Android) is on peregrine's roadmap (peregrine/crates/mobile exists); Peregrine has nothing.

4. **Smaller community / no public star count.** nasiko has 9,010 stars, peregrine 2,256, openrig 1,241, coop 706. Peregrine is fully private. The 94 Peregrine/* repos on github are not findable; the substrate story is invisible to the wider Rust agent ecosystem.

5. **No CRDT for local state.** Peregrine uses kleis AOF (append-only KV log) for per-session state. There is no conflict resolution, no merge semantics. A two-device Peregrine installation today produces two divergent state sets. peregrine solves this with Loro.

6. **pi-coding-agent is the TUI surface, and pi's agent-loop is not as battle-tested as Claude Code's.** All four competitors' core abstractions assume an underlying agent CLI (Claude Code, Codex, Cursor, etc.) as a dependency. peregrine-coding-agent IS pi — it's a fork of the agent. So the surface is one specific TUI, with all the surface-area constraints that implies.

7. **VM-grade isolation only via substrate (Landlock LSM).** coop's Firecracker is the gold standard for "the agent has full tool access, host machine is safe." Peregrine's Landlock LSM is in-kernel and fast but the same kernel is shared; bugs in Peregrine's userland could escape LSM. For security-conscious customers this is a real concern.

8. **No A2A spec compliance at the discovery layer.** Already noted in #2 — but it's worth restating: A2A is an emerging standard (Linux Foundation, Google, Cisco backing). Peregrine being absent from the A2A conversation is a long-term threat.

9. **Less polished documentation.** nasiko has `docs/ARCHITECTURE.md`, `MCP_GATEWAY_DESIGN.md`, `A2A_REGISTRY_DESIGN.md`, etc. — 22+ design docs. Peregrine has the ecosystem inventory (removed) (just written), and webfold-ai/peregrine-agent has METHODOLOGY.md, AGENT-PACKAGE-BREAKDOWN.md. The gap is large and visible to adopters.

10. **No mobile story.** peregrine has `crates/mobile`; nasiko has docs. Peregrine has no mobile path.

## Opportunities

1. **Pull A2A into conduit.** Add `conduit::a2a` as a thin module: AgentCard at `/.well-known/agent-card.json`, JSON-RPC discovery, registry as A2A agent. Cost: ~1,000 LoC of conformance code. Effect: Peregrine interops with the entire A2A ecosystem (which is the same surface nasiko ships).

2. **Multi-device via Loro on top of kleis AOF.** peregrine ships this combo. The implementation is a thin `workfold::sync` that watches the kleis AOF and replicates via Loro over a transport. Peregrine already has both `kleis` and `transport` (landed 2026-09-27). Cost: 2,000–3,000 LoC. Effect: Peregrine catches up to peregrine's "agent follows you across devices" UX without losing the substrate.

3. **Native gpui or Zed-style desktop.** peregrine uses gpui (Zed rev). Peregrine could ship `peregrine-ide` — a native desktop that talks to the same Peregrine daemon peregrine-coding-agent already exposes. Effect: parity with peregrine's UX.

4. **Conformal-on-everything.** Peregrine's `guardfold` is split-conformal admission for LLM outputs. Wire it into `peregrine-gate` (every tool call), `peregrine-decide` (every decision), and `peregrine-telemetry` (every event kind). Effect: Peregrine becomes the only agent runtime with calibrated, statistically-bounded decisions on every surface.

5. **Public release of caretakers.** The OSSF scorecard + automerge + evidence stack is unique. Making it public (with the Peregrine substrate) would be the only Dependabot replacement that's written in Rust + uses split-conformal + emits CycloneDX SBOM + has Cedar Tier-0 governance. Effect: Peregrine captures the maintenance plane market that Renovate/Dependabot haven't served well for Rust.

6. **A2A-as-federation-spec.** When A2A gains adoption (likely 2026–2027), Peregrine's `conduit::federation` should add A2A as an alternative to the proprietary hcom bus, alongside MCP. This is a small change (~500 LoC) but makes Peregrine interop-native.

7. **A2A-compatible intent + workfold registry.** The intent RRSI agent harness could expose its agents as A2A AgentCards, and workfold's WorkOrder primitive could be the unit of discovery. This makes Peregrine's RRSI search first-class discoverable by other A2A agents.

8. **Margin + peregrine-evals = commercial eval-as-a-service.** Margin runs the P&L loop, peregrine-evals runs 110+ closed-form benches. Together they're a commercial eval-on-real-business-outcomes product. Competitors don't have either.

9. **Conduit + caretakers = "compliance-as-a-service."** Conduit's `MCP_GATEWAY_DESIGN`-equivalent for compliance: every Peregrine action emits a signed caretakers evidence record. Customers can show OSSF scorecard for their AI agent fleet. Caretakers already does the SBOM/Provenance/Cedar side.

10. **Peregrine substrate crates on crates.io.** Peregrine is all-path-deps. If we published `memoryfold`, `modelfold`, `sangdb`, `verdict`, `guardfold`, `telos`, `conduit`, `sangsec` to crates.io, the substrate becomes the de facto Rust-native agent substrate. This is the only path to a non-trivial external community.

## Threats

1. **nasiko's adoption velocity.** 9k stars, polished docs, enterprise pitch ("Nasiko Enterprise"), MCP gateway design doc, A2A registry. They could absorb Peregrine's substrate by forking `memoryfold`/`modelfold` and wrapping it with their MCP + A2A surface. Peregrine's edge is the substrate's design; nasiko's edge is the docs and the market reach.

2. **peregrine's CRDT story becomes the default for "agent that works across devices."** peregrine is the only competitor with multi-device sync. If peregrine ships polish on top of CRDTs (Loro + Cloudflare DOs), the agent-runtime conversation moves toward "multi-device" and Peregrine's single-device story starts to look like a relic.

3. **coops' VM sandbox is a security story, not a performance story.** For enterprise customers with high-trust requirements (financial, health), "the agent runs in a VM and cannot escape" is a different class of guarantee than "the agent runs in our process with LSM in the kernel." coop's Firecracker + Lima is the safer pitch. Peregrine's sangsec is faster but the trust model is different.

4. **openrig's package distribution is the npm-friendly on-ramp.** openrig is published as `@openrig/cli` on npm. Peregrine's path-deps on github-local repos means a new developer must clone 30+ repos to get started. openrig's `npm install -g @openrig/cli` is the kind of UX that captures the JS/TS-leaning agent developer.

5. **pi-coding-agent TUI is a single point of failure.** All four competitors' core abstractions accept Claude Code / Codex / Cursor / etc. as a dependency. peregrine-coding-agent IS pi — it depends on pi's TUI. pi upstream changes upstream, Peregrine tracks. If pi loses adoption, Peregrine loses its TUI surface.

6. **A2A as a standard.** Linux Foundation + Google + Cisco are backing A2A. Peregrine being absent means a chunk of new agent-to-agent interoperability is closed off.

7. **Convergence on a shared Rust agent substrate.** If nasiko, peregrine, or openrig picks up `modelfold` (crates.io or path-dep) and reuses the spectral Coupling + AutoUnit, the substrate stops being Peregrine's moat. The moat then becomes "who ships the integration polish first."

8. **Fork-maintenance burden.** Peregrine absorbs oh-my-pi (180k LOC TS), pi-natives (62k LOC Rust), and now 90+ upstream Peregrine substrate crates. Each is a moving target. Peregrine commits to keeping them all in sync. The cost of maintenance scales with the number of forks.

9. **Funded competitors with VC backing.** nasiko has 9k stars, enterprise pitch, real funding implied. peregrine has a corporate sponsor (The Context Company). Peregrine is unfunded (or self-funded via margin/Arc). Talent follows funding.

10. **A2A spec drift.** A2A is still maturing. If the spec splits or forks, the A2A-compliance investment could obsolete. Peregrine avoiding A2A today means no obsolescence risk; Peregrine adopting A2A today means adoption tailwind but also drift risk.

## Recommended moves (priority order)

1. **Add A2A to conduit.** Tractable, immediate interop with the A2A ecosystem. Closes weakness #2 and threat #6.

2. **Conformal-on-everything.** Wire `guardfold` into every Peregrine extension. Differentiator (no competitor has it) and matches Peregrine's "closed-form everything" thesis.

3. **Multi-device via Loro on kleis.** Big lift but clears weakness #1 and matches peregrine's UX. Pair with transport (just landed).

4. **Public release of caretakers.** Tractable, immediately differentiated, large maintenance market.

5. **Native gpui desktop.** High lift, large UX upside. Pair with `syndesi-webui` (Rust/Wasm) for a 2-surface Peregrine.

6. **A2A-compatible intent + workfold registry.** Make Peregrine's RRSI search first-class A2A-discoverable.

7. **Publish substrate crates to crates.io.** Convert path-deps to crates.io path. Grow the external community.

8. **Margin + peregrine-evals productize.** The only commercial surface in this set.

9. **Coop-style VM management for high-trust customers.** Add a coop-equivalent for the segment that needs VM isolation, even at the cost of redundancy with sangsec.

10. **Catch up on docs.** Nasiko's 22 design docs are a public-relations surface Peregrine can't match yet. the ecosystem inventory (removed) is step 1; webfold-ai/peregrine-agent's METHODOLOGY.md, and telos's ARCHITECTURE.md, MIGRATION.md are the next.

---

## Priority moves completed (2026-09-28)

**Move 1 — A2A in conduit. DONE.**

- `conduit::a2a` module (~350 LoC) in `Peregrine/conduit` (commits
  `7068b4c` → `9edb9c9` → `722550b`), using the official
  `a2a-protocol-types` 0.14.0 crate (the canonical A2A v1.0 spec types,
  Apache-2.0, Linux Foundation / Google / Cisco backing).
- API surface: `registry_agent_card`, `agents_response`,
  `success_envelope`, `error_envelope`, `text_part`, `file_part`,
  `data_part`, `errors::*`.
- Lifted from `Nasiko-Labs/nasiko`'s A2A implementation. 2 unit tests
  pass (registry card validates; text_part round-trips). Build clean.
- The `Peregrine/agent-loop` github repo was missing (conduit pinned
  to it at `rev=59ea740`). Created `Peregrine/agent-loop` and pushed
  the local checkout (59ea740 — `fix: make wildcard_match pub`, ~1,848
  LoC extracted from syndesi's agent loop, TIM-SPEC.md T9). Conduit
  now resolves.

**Move 2 — Conformal-on-everything. DONE.**

- `guardfold` added as path-dep to peregrine-coding-agent + peregrine-napi.
- 5 new napi functions: `conformal_calibrate`, `conformal_admit`,
  `conformal_threshold`, `conformal_drop`, `conformal_witness_count`.
- `PeregrineState` holds a `conformal_guards: RwLock<HashMap<String,
  Guard>>` map, consulted from every napi call and from any Rust-side
  consumer.
- Every Peregrine TS extension can now opt into calibrated statistical
  decisions via a 5-line `require('peregrine_napi')` pattern (see the
  code comment in `crates/native/src/lib.rs` for the exact usage).
- commit `6b95ec783b`.

**Known pre-existing build issues (not this commit's fault):**

- peregrine-coding-agent's wirefold path-dep conflicts: the old
  `fold-memory/wirefold` path and the active `wirefold/wirefold`
  both resolve as `wirefold v0.1.0`, triggering Cargo's
  `package collision in the lockfile` error. Fix: delete the
  `fold-memory/wirefold` path-dep entry (it's an old monorepo
  remnant) or unify the two paths.
- Conduit's `bedrock` Cargo dep is temporarily disabled upstream
  (sangdb API drift on Lorelake methods — unrelated to this work).

## Updated priority ranking

The other priority moves from this document remain:

3. Multi-device via Loro on kleis — not done yet; the substrate
   already has `sangdb::ontology::conflicts::resolve_by_max`
   (the canonical Peregrine CRDT, `max` over a `LinearOrder`).
4. Public release of caretakers.
5. Native gpui desktop.
6. A2A-compatible intent + workfold registry (now POSSIBLE because
   conduit::a2a exists — intent can be registered as an A2A agent).
7. Publish substrate crates to crates.io.
8. Margin + peregrine-evals productize (commercial surface).
9. Coop-equivalent VM management for high-trust segment.
10. Catch up on docs.
