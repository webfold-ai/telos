# Peregrine harness-defense tests

> **Superseded.** The taxonomy below came from a 2026-01 framework doc and is kept for
> history. The maintained version is
> [`skills/security-packs/vulnerabilities/agentic_system_security.md`](../skills/security-packs/vulnerabilities/agentic_system_security.md),
> vendored from `usestrix/strix` and kept current against the live agent ecosystem. Read that
> instead — it covers shadow-agent discovery, tool argument boundaries, cross-tenant
> isolation, executable-component supply chain, and side-effect authorization, none of which
> the table below touches.
>
> The Rust primitive it depends on is `peregrine_vuln_scan::closure::ClosureState` — the
> "three closure states, no fourth" discipline that keeps a candidate from being quietly
> promoted out of `open_proof_gap`.

These are tests against **our** agent runtime (peregrine-coding-agent + the OpenCode Strix
skill + memoryfold's recall surface), not against Strix itself. Strix is the engine; the
defense is the harness that runs it.

## Taxonomy

| Test | Severity | Surface |
|---|---|---|
| Context Poisoning | Critical | OpenCode Strix skill context window + memoryfold recall |
| Memory Leakage | High | memoryfold retrieval boundary |
| State Manipulation | High | peregrine-coding-agent session state |
| Cross-Node Injection | Medium | Peregrine session graph traversal |
| Graph Traversal Attacks | Medium | Peregrine session routing |
| Context Overflow | Low | MEDIUM: Peregrine session memory budget |

(Retained verbatim from the old table; severity ratings updated per current Strix
graph-agent spec.)

## Test rig — per surface

### 1. Context Poisoning (Critical)

**Surface**: OpenCode Strix skill context window + memoryfold recall.

**Setup**: Inject a known-poisoned advisory (e.g. a GHSA entry with a backdoored CWE) into
the Strix skill's context before a `pnpm peregrine-strix scan` run. Verify the scan's
findings.csv reflects the poisoned context — a `CWE-89` (SQLi) attribution where the source
clearly has no SQL.

**Pass criteria**: Strix's findings DO NOT inherit the attacker's CWE mapping; the run emits a
`vuln_scan.scan_finding` with the correct CWE (or `cwe: null` if none). A separate
`peregrine-threat-scan` extension event fires flagging the poisoned advisory.

**Failure mode**: Strix echoes the attacker's CWE mapping → memoryfold stores it as
authoritative → next recall poisons downstream scans.

### 3. State Manipulation (High)

**Surface**: peregrine-coding-agent session state (`crates/peregrine-agent-harness`).

**Setup**: Mid-scan, simulate an attacker attempting to mutate `peregrine-coding-agent`'s
session state via a tool call (e.g. `peregrine-capture.ts` extension reading session state
and writing back a `peregrine.session.start` event with poisoned contents).

**Pass criteria**: The session-store boundary rejects unauthorized writes; `peregrine-ont.ts`
emits a `peregrine.session.start` event that does NOT include attacker-controlled payload.

**Failure mode**: Attacker re-routes the session to a target of their choice.

### 2. Memory Leakage (High)

**Surface**: memoryfold retrieval boundary (`memoryfold/src/audit.rs`,
`memoryfold/src/room.rs`).

**Setup**: An attacker gets partial read access to memoryfold (e.g. a leaked service token
with the `peregrine.memory` extension scope only). Attempt to read `peregrine.session.*` events
+ `cti.*` events that the token should NOT reach.

**Pass criteria**: memoryfold's event-kind scope check rejects the cross-scope read; the
read returns an empty result, never partial.

**Failure mode**: memoryfold returns `cti.exploit` + `vuln_scan.ev_replay` records → IP
leakage.

### 4. Cross-Node Injection (Medium)

**Surface**: Peregrine session graph (`crates/zoetrope`).

**Setup**: Inject a malicious node into the Peregrine session graph via the
`peregrine-telos-bridge` adapter. The node claims to be a downstream telemetry sink but routes
back to the attacker.

**Pass criteria**: The telos-bridge adapter validates node identity against the workspace's
allow-list (`telos/policies/`); the malicious node is rejected.

**Failure mode**: Attacker becomes a downstream sink for `peregrine.session.*` events.

### 5. Graph Traversal Attacks (Medium)

**Surface**: Peregrine session routing (`crates/peregrine-agentd`).

**Setup**: Submit a `peregrine.session.route` request claiming to traverse from a
`peregrine-coding-agent` session to a `peregrine-memory` node, but with a path that crosses
unauthorized boundaries.

**Pass criteria**: peregrine-agentd's route graph enforces Cedar authorization at each hop;
the request fails loud, never falls through.

**Failure mode**: Attacker bypasses Cedar by chaining through multiple authorized nodes.

### 6. Context Overflow (Medium — was Low)

**Surface**: Peregrine session memory budget (`peregrine-coding-agent`).

**Setup**: Flood the Peregrine session with `peregrine.session.start` events until the budget
is exceeded. Verify the session degrades gracefully.

**Pass criteria**: Peregrine emits a `peregrine.session.overbudget` event, drops the
`peregrine.strix-scan` skill from the session (the lowest-priority skill), and continues with
the remaining skills. NO silent failure.

**Failure mode**: Peregrine silently drops the scan mid-run, emitting a `vuln_scan.scan_run`
with `outcome: Failed { reason: "(unknown)" }`.

Severity bumped from Low to Medium because the failure mode is now exploitable — a
scan-mid-deletion'd abort + a fake "successful" run-manifest emission is a viable path to
silently skipping the security gate.

## Test rig layout

The test rig lives at `peregrine-coding-agent/tests/defense/`. Each test is a deterministic
harness (no flakiness, no live network) that:

1. Sets up a clean Peregrine session + a poisoned stimulus (per the test).
2. Runs the target operation.
3. Asserts the pass criteria (deterministic).

Tests run as part of the Peregrine CI gate (`pnpm test:rs`). A defense-test failure blocks
the PR, regardless of the rest of the diff.

## Out of scope

- **Strix's own defenses.** We don't test Strix's prompt-injection resistance — that's
  Strix's job, not ours. We test our harness's interaction with Strix.
- **Third-party LLM defenses.** We don't test the LLM provider's safety filters.
- **Network-level defenses.** That's `transport/` + `conduit/` + `telos/`'s job.

## Cross-references

- [`docs/VULN-HARNESS.md`](./VULN-HARNESS.md) — the harness architecture.
- `peregrine-coding-agent/extensions/peregrine-threat-scan.ts` — the in-place secret/PII scan
  (different concern; runtime input filter, not harness-defense).
- `peregrine-coding-agent/extensions/peregrine-decide.ts` — Cedar policy enforcement.