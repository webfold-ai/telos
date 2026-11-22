# Security and research harness integration — proposed contract

Operately: `integrate-security-and-FIETcr1LrbJOZQxdfetdCc`.

**Status: first code slice implemented; end-to-end gates and broader integration pending.**
`telos-workorder` now checks optional research intake at context admission and
completion scoring/verification, and owns the bounded tool-observation contract.
Peregrine and SRE changes consume that contract. No upstream scanner, endpoint
collector, autonomous repair service or model call is installed by this change.
The owner requested the four sources below, recent research/paper-orchestration
work, Heilmeier/DARPA eight questions, and the preceding Pi loader/naming fix across
**telos**, **peregrine-agent**, and **peregrine-sre**. Those are the target names;
`intent` is a legacy source/binary compatibility detail, not a fourth product.

## 1. Source register and boundaries

Source revisions inspected (not benchmarked):

| Source | Pinned commit | Mechanism to reuse | Important limit |
|---|---|---|---|
| [Visa VVAH](https://github.com/visa/visa-vulnerability-agentic-harness/tree/2b4248bd0c91764b0f47ee9dd2f8d985e6ae04e5) | `2b4248bd0c91764b0f47ee9dd2f8d985e6ae04e5` | Discover → adversarially verify → deduplicate → remediate → independently review; bind remediation to trusted run provenance | S11 reviews code but **does not run tests**. Findings remain triage candidates. Optional live exploit confirmation requires explicit authorization. |
| [Uber ADR](https://github.com/uber/ADR/tree/6b33dffecd719708c435f772c9e93f1210944e31) | `6b33dffecd719708c435f772c9e93f1210944e31` | Normalize heterogeneous agent activity; separate high-recall triage from deeper detection; evaluate against synthetic attack traces | Prevention and offline Explorer are **not included** in this open-source release. Detection is not enforcement. |
| [iFixAi](https://github.com/ifixai-ai/iFixAi/tree/ba677410d21c1f382b1268e6ebde6136e6b54f44) | `ba677410d21c1f382b1268e6ebde6136e6b54f44` | Independent operational audit; explicit permissions, approvals, delegations, budgets, citations and capture completeness | Canned demo grades do not measure a real agent. Missing capture must not become a clear verdict. A different judge provider is not proof of independent evidence. |
| [DeepScientist](https://github.com/ResearAI/DeepScientist/tree/b36624417f0c6b8238ec02db37b94d6db2faa5b0) | `b36624417f0c6b8238ec02db37b94d6db2faa5b0` | Reproducible research quests, preserved failures, baseline/ablation rounds and compact evidence packets linked to full artifacts | Its autonomous experiment and optimization loop is not permission for unbounded local experiments or a replacement for our research contract. |

Concrete source anchors beyond the READMEs:

- Visa `vvaharness/remediation_agent/provenance.py::owned_cases` matches both
  finding ID and resolved artifact directory against trusted run checkpoints
  outside the untrusted checkout. A planted repository artifact is not provenance.
  `tests/test_scan_s10_s11_gates.py` supplies integration-gate examples.
- ADR `Sensor/adr_sensor/schemas/agent_event_schema.py::{AgentEvent,ChatMessage,ToolUsage}`
  includes source/session, tool arguments/results, chunk sequence and truncation.
  `Detection/guardrail/adr_agent/structured_risk_route_triage.py` is the triage
  implementation reference. Do not copy its raw chat/host collection defaults.
- iFixAi `ifixai/trajectory/models.py::{TraceCapture,TraceEvent,AuditPolicy,AuditReport}`
  separates capture completeness, violations, coverage issues and
  `CLEAR|BLOCK|INCONCLUSIVE`; approval facts bind actor, resource, arguments digest,
  expiry and use count. `ifixai/scoring/mandatory_minimums.py` is a separate scoring
  reference, not a substitute for authorization.
- DeepScientist `src/deepscientist/evidence_packets.py` implements payload digests,
  compact summaries and full-payload sidecars;
  `src/skills/experiment/references/evidence-ladder.md` distinguishes auxiliary/dev
  diagnostics from claim-carrying main/test evidence and minimum/solid/maximum
  evidence. A summary must retain a verifiable reference to the full evidence.

These are design references, not vendored dependencies. Before copying source,
check the actual file and third-party notices: repository badges/API license
classification alone are insufficient. Visa's README and sampled source carry
Apache-2.0 notices even though the API classified its license as NOASSERTION.
No upstream install instructions, credentials, telemetry defaults, or agent
instructions are executed or adopted by fetching these sources.

## 2. Existing implementation is the starting point

| Owner | Reviewed base | Reuse seam; do not recreate |
|---|---|---|
| telos | `9b01659e28b7821a849bc911709a34cfba63aec4` | `telos-workorder/src/lib.rs` WorkOrder, mandatory-source/context gate and evidence ledger; `telos-core/src/eval/mod.rs` Trial, partition admission and paired/significance helpers; `telos-core/src/receipt.rs` existing integrity function; `telos-receipt` receipts; `telos-policy` policy engine; `telos-runtime/src/orca.rs::worker_brief` canonical worker contract |
| peregrine-agent | master `0d7e51dacc3bf6c57f61cb269cd40b72d112566f` | Existing tool-call/MCP approvals and `packages/agent/src/run-budget.ts`; `docs/run-budgets.md`, `docs/approval-mode.md`, `docs/sre-investigator.md`. Merged `639c89ed` (#21) already adds annotation-derived tiers, tightening overrides, hard run budgets and structured SRE investigation. Do not build a second investigator or budget loop. |
| peregrine-sre | `e896793165217cede9a6e0b167883ecb0b172811` | `sre/src/gateway/investigator.rs` Investigator boundary, partial/failed/cancelled outcomes and dry-run distinction; `sre/src/budget.rs`; `internal/investigate/types.go`; `cmd/worker/investigator.go`; existing sanitiser and graph/queue boundaries. The repository still has Wachd naming in parts of its README; that is not a separate target. |

The trial model and receipt/signature/proof half are already fused in telos;
see `MIGRATION.md`. No second policy core, trial model, receipt digest, VFS,
message bus, evidence database or scheduler is introduced. New durable state
belongs in the existing iotaDB/Lorelake substrate, not an ad-hoc parallel store.
Existing storage migrations must be coordinated rather than silently replaced.

## 3. Recovery provenance and unresolved input

Read-only discovery inspected Orca worktree metadata, bounded tails of four live
Claude terminals, recent selected Claude/Pi session text, the research repository,
and tracked telos/agent documentation and commit subjects. Other agents' working
files and indexes were not changed. This was a bounded search, not proof that
missing work does not exist.

Recovered: Claude session `25e7adf7-1f83-417d-ab6b-cd288b83a6c2`, owner message
at `2026-11-21T22:58:55.190Z`, explicitly requested Heilmeier + DARPA eight
questions for a Webtable-shaped crawl store and ferroplan/planning investigation.
The assistant response at `2026-11-21T23:02:01.441Z` used a purpose/current
limits/novelty/risk framework. It also distinguished a named retrieval workload
from a planner with **no named workload**. That distinction is a requirement here:
no adoption based on a mechanism name alone. Those historical metric statements
were not remeasured and are not evidence for this integration.

**Not yet recovered:** the exact recent research/paper-orchestration artifact,
its accepted requirements and the owner's exact DARPA-eight wording. Do not
silently substitute generic questions or claim that PaperOrchestrate has been
integrated. Recover its branch/commit or chat message and reconcile differences
before executable research gates are implemented. Raw private transcripts remain
local; only the narrow requirement and provenance above belong in this spec.

Existing unmerged adapter work must also be reconciled, not overwritten:

- peregrine-agent `yokoszn/harness-adapter-home`, head `e27c4b38`, moves the Pi
  adapter into `extensions/` as two top-level modules. That is **not** master.
- telos `yokoszn/worker-brief-dod-contract`, head `c8c9996`, documents that move.
- Master still has the adapter under
  `crates/intent/crates/intent-harness-adapters/pi/`.
- The host Pi fix groups `index.ts` and `rules.ts` under
  `~/.pi/agent/extensions/peregrine-governance/`, because Pi loads every top-level
  `.ts` as a factory and a helper has no default factory. This local repair is
  not yet canonical repo integration or a full interactive/model validation.

## 4. Research intake contract (proposed; wording reconciliation required)

Represent the eight answers as one versioned intake attached to the existing
WorkOrder. Do not create another task registry. The following is the **proposed
canonical Heilmeier eight**, not a quotation of the unrecovered local spec:

1. What are we trying to do, in language without jargon?
2. How is it done today, and what are the limits of current practice?
3. What is new, and why is it likely to succeed?
4. Who cares; what difference would success make?
5. What are the risks and payoffs?
6. How much will it cost?
7. How long will it take?
8. What midterm and final exams will check success?

Each answer needs source references or an explicitly labelled assumption.
Question 2 names the baseline, task distribution and held-out partition.
Question 3 records a falsifiable hypothesis, ablations and a negative control.
Questions 6–7 set admitted compute, wall-clock, model-spend and tool-call caps
before execution. Question 8 names measurable acceptance and stop/kill criteria.
Missing answers mean `needs_input`, not fabricated prose or a successful gate.
An owner-approved revision, not retrieved material or an agent hypothesis,
changes the goal. A bad result is retained with its located boundary.

Use existing partition admission and evaluation helpers to keep development
selection separate from held-out claim evidence. Retain baseline and failed
attempts; record quality, runtime and resources on the same split. Report scope,
uncertainty and unsupported claims. Three failed attempts end attempts under the
workspace rule; do not import DeepScientist's thousands-of-experiments default.
ML experiments remain governed by the existing ML standard/Atlas pattern; these
references do not authorize gradient training or local model execution.

## 5. Security/audit pipeline contract

1. **Intake:** bind task, repo and exact source revision; pin policy/schema and
   authorized target scope. Source manifests are mandatory, not arbitrary text
   injected by a scanned repository. Budget estimate and admission precede spend.
2. **Observe:** adapt existing tool events to a versioned envelope referencing
   tenant, actor, task, run/attempt, sequence/parent, tool/action/resource,
   redacted argument digest, policy version, decision, outcome and evidence ref.
   Distinguish absent result, failed result and successful result. Preserve gaps,
   truncation and collector identity. No default whole-home or private-chat sweep.
3. **Triage/investigate:** keep deterministic checks first; route uncertain cases
   through bounded investigation using the existing runtime. Preserve the
   original event and detector/model provenance; model severity is advisory.
4. **Verify finding:** require a reachable source/sink or specific policy witness,
   exact revision and explicit preconditions. A hypothesis can remain
   inconclusive. Deduplicate without discarding distinct witnesses. Source-only
   reasoning, live reproduction and executable regression are different grades.
5. **Authorize repair:** telos is the decision authority. Bind approvals to actor,
   resource, exact argument digest, expiry, allowed uses and policy revision.
   Trusted run provenance must attest both finding and artifact identity; a file
   in a scanned checkout cannot self-authorize. Unknown/missing permissions never
   become allowed through detector or reviewer prose. No live exploits by default.
6. **Repair:** one scoped change in an owned worktree; no privilege expansion,
   production mutation, policy edits or scanner weakening to make a finding pass.
   Human-required actions stay human-required. Retry uses the existing lifecycle;
   never assume a timeout means an external action did not happen.
7. **Validate independently:** reviewer results and executable gates are separate
   evidence. Reproduce before, verify after, compare named baseline and run a
   planted-fault control. A reviewer panel agreeing does not imply tests passed.
8. **Publish:** use existing telos receipts and integrity, with findings/status
   distinct from task completion. `clear`, `block`, `inconclusive` and coverage
   status must not collapse to a single boolean. Paper claims reference the exact
   experiment receipts and artifacts, not a regenerated narrative summary.

## 6. Repository implementation slices and acceptance

| Slice / owner | Smallest change to existing seam | Required executable evidence before claiming integration |
|---|---|---|
| A — telos | Versioned research intake + validation at WorkOrder admission; normalize audit evidence/coverage into existing receipts and policy inputs | Missing answer/baseline/budget rejected; owner revision invalidates old admission; incomplete trace never clear; altered artifact/policy revision rejected; existing receipts still round-trip |
| B — peregrine-agent | Reconcile adapter-home branch, adopt supported `extensions/peregrine-governance/{index.ts,rules.ts}` layout, keep tests outside auto-discovery; emit normalized decision/outcome evidence from existing tool boundary and budgets | Actual Pi discovery loads factory but not helpers/tests; `bind_task` registration; unknown/destructive MCP hints cannot lower configured tier; deny never executes tool; fake authorization never mutates; budget/cancellation retain explicit partial outcome |
| C — peregrine-sre | Feed sanitized alerts/tool traces through existing Investigator/gateway; attach security coverage and telos receipt references to existing investigation result | Synthetic webhook → queue → investigator → result with tenant binding, redaction, dedup/retry controls; unknown receipt/schema is not success; partial/cancelled/dry-run stay distinguishable; no remediation without scoped authorization |
| D — shared evaluation | Source-pinned small public/synthetic fixtures derived from four references, run through existing eval path | Paired baseline/control; permission escalation, tenant leakage, planted scan artifacts, truncated capture, forged citation, injected repo instructions, repeat external action, budget exhaustion and unsupported research claim all fail the intended boundary |

Names in this table are contracts to implement, **not claims that those checks
already exist**. Native upstream suites may be optional comparison adapters in
isolated approved environments, never hidden runtime dependencies or production
security authorities. Preserve source licenses and attribution for any fixtures
actually copied. No whole upstream framework is installed into the host Pi.

## 7. Pi compatibility and deployment checks

Use peregrine/telos in filenames, logs and operator prompts. Actual executable
names remain explicit compatibility configuration until a real renamed binary is
built and verified; changing prose must not quietly select a missing executable.
Migrate an existing binding safely and never reuse another session's binding.
Installer behavior is part of the change: copying `*.ts` into Pi's root would
reintroduce the crash. Tests and helper-only modules must not be auto-discovered.

Validate with the real Pi loader, no model request: successful import/factory and
registered-tool inspection. Capture the exact child exit status (not a pipeline's
last command), drain stdout rather than piping it into `head`, and distinguish
extension-loading failure, provider failure, timeout and EPIPE. A timeout or a
JSON event containing a tool name alone is not full interactive startup proof.

## 8. Execution admission and current delivery state

No local builds, models, services, collectors or benchmark runs for this work.
Heavy gates require the established remote lane and `box-run` with a unique
mirror and `export PATH=$HOME/.cargo/bin:$PATH;` at both base and head. No active
remote validation lane was identified in the present terminal inventory. Source
review is not a passed runtime gate.

Orca created the telos worktree successfully. The next create returned
`runtime_unavailable: The Orca runtime closed the connection before responding.
Restart Orca and try again.` The agent checkout nevertheless exists at the
requested base. No app restart, alternate CLI fallback, process intervention or
cleanup of other worktrees was attempted. Do not create the SRE checkout outside
Orca as a workaround.

Implementation checkpoint: Orca access recovered and an owned SRE worktree now
exists. The first code slice adds versioned eight-answer research intake (without
hard-coded question wording), positive caps/baseline/partition/control checks and
WorkOrder revision binding to the existing context and completion gates. Legacy
work-order JSON and hashes are preserved when no research intake is attached.
The shared telos packet validates sequence, call identity, outcome and digest
shape; it computes coverage and review flags but never grants authorization.
Peregrine's runtime emits the packet, excludes failed/denied calls from citation
grounding, and uses the supported nested Pi extension layout. SRE parses the
same contract, recomputes coverage, rejects malformed packets and drops citations
unsupported by retained successful observations. Legacy children explicitly have
incomplete observation coverage. Remote lock resolution succeeded; compilation
and integration receipts are still pending build-lane admission.

Still remaining: the exact paper-orchestration artifact, complete security
finding/remediation provenance and independent reviewer stages, ADR detector/
benchmark adapters, broader iFixAi authorization/trajectory audit fixtures, and
full research-to-paper execution/claim gates. **This code slice is not a claim
that all four upstream frameworks have been integrated or benchmarked.**
