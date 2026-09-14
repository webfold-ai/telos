> **Provenance:** received 2026-09-12 from Clay via syndesi (clay_doc2.md, 31,572 bytes) — full variant incl. references.
> **Status:** research input — canonical version of the interface architecture: Mattermost shell, Evidence embed flow, TrueForge runtime, delegation model, data contracts, failure handling, delivery stages.
> **Repo mapping:** integrations/mattermost-plugin-margin + services/conversation-gateway (stage 1); services/evidence-gateway (stage 2); services/trueforge-adapter + packages/agent-profiles (stage 3); routines/delegation inheritance (stage 4).

# Margin Interface Architecture: Mattermost, Evidence and TrueForge

## Executive decision

Margin should use **Mattermost as the primary human workspace**, **Evidence as the embedded analytical surface**, and **TrueForge as the agent-execution runtime**. The useful product concepts from Rakazo—persistent teammates, scoped spaces, conversations, routines, isolated computers and agent delegation—should become Margin’s domain model rather than forcing Margin’s existing engine into another product’s internal state model.

The intended separation is:

```text
Mattermost = interaction, collaboration and operational visibility
Evidence   = governed reports, charts and analytical drill-down
TrueForge  = model/tool/subagent execution and session runtime
Margin     = economic authority, planning, P&L, policy and delegation
```

TrueForge exposes its execution loop through a chat UI, HTTP API, TypeScript SDK and embeddable UI SDK; the runtime manages model calls, MCP tools, skills, sandboxing, context and sessions. Margin should primarily use the HTTP or TypeScript SDK path so that TrueForge sessions remain subordinate to Margin’s typed action and budget model.[^1][^2]

## System boundaries

| Layer | Owns | Must not own |
|---|---|---|
| Margin engine | Opportunities, P&L objective, action portfolio, budgets, attribution, ZEN eligibility, Cedar authorization requests, receipts | Chat rendering, chart rendering, raw model loops |
| Mattermost | Users, teams, channels, threads, messages, commands, notifications, plugin UI | Financial truth, policy truth, agent memory, execution authority |
| Evidence | SQL/Markdown report definitions, visualizations, filters, analytical pages | Canonical financial events, business workflow state, authorizations |
| TrueForge | Agent definitions, execution sessions, model calls, tools, skills, subagents, sandbox runtime, streamed run events | Economic priority, permissions beyond the supplied scope, P&L attribution |
| Memory/graph | Durable entities, claims, relationships, episodes and retrieved context | Settlement truth and authorization decisions |
| Event/ledger layer | Costs, revenues, settlements, action events, experiment assignments and append-only receipts | Presentation-specific state |

The most important invariant is:

\[
\operatorname{Authority}(Mattermost)=0,
\quad
\operatorname{Authority}(Evidence)=0,
\quad
\operatorname{Authority}(TrueForge)\subseteq\operatorname{ActionPacket}
\]

Mattermost transports intent and renders results. Evidence presents governed facts. TrueForge chooses execution steps only within a Margin-issued action envelope.

## Rakazo-like domain model

The Rakazo repository demonstrates a useful user model: persistent bots have conversations, memory, routines and history; bots can use shared or isolated computers and can delegate to peers or short-lived subagents. Margin can reproduce these semantics with its existing engine, Mattermost and TrueForge without adopting a second authoritative orchestration layer.[^3]

### Core entities

| Concept | Margin entity | Mattermost representation | TrueForge representation |
|---|---|---|---|
| Organization | `Tenant` | Team or explicitly mapped tenant | Credential and connector namespace |
| Business function/project | `Space` | Channel | Agent/session metadata and resource scope |
| Persistent teammate | `AgentProfile` | Bot identity plus custom profile card | Saved agent specification |
| Conversation | `Conversation` | Thread | Resumable session |
| Routine | `TriggerDefinition` | Scheduled notification/result thread | New turn or session invocation |
| Shared computer | `ExecutionTarget` with `space` scope | Status card only | Shared permitted sandbox/connector |
| Private computer | `ExecutionTarget` with `action` scope | Status card only | Ephemeral isolated sandbox |
| Delegation | `DelegationEdge` | Child thread or linked post | Dynamic subagent or separate child session |
| Artifact | `ArtifactManifest` | Custom post attachment/link | Session artifact/tool output |
| Decision history | `DecisionReceipt` | Custom post type | Run/event references |
| Memory | `MemoryScope` | Search/result cards only | Retrieved context supplied to the session |

A TrueForge agent is a reusable definition containing a model, instructions, tools, skills and runtime behaviour. Its API exposes options such as per-server tool filters, approval policies, iteration limits, context management and response formats. Margin should compile `AgentProfile` into a TrueForge agent specification, but the Margin record remains authoritative.[^4]

### Persistence rules

- `AgentProfile` MUST be versioned and immutable once used by a production action; updates create a new version.
- `Conversation` MUST bind to one tenant, one space and one data-classification ceiling.
- `Routine` MUST emit an opportunity or action proposal; it MUST NOT directly spend money or expand scope.
- `ExecutionTarget` MUST identify its image, network policy, credential leases, tenant, expiry and permitted action classes.
- `DelegationEdge` MUST preserve the parent action ID, inherited budget ceiling and reduced resource scope.
- `DecisionReceipt` MUST be append-only and MUST include the exact versions of the agent, policies, evidence and tools used.
- Mattermost deletion or retention settings MUST NOT delete authoritative Margin records.

## Mattermost product shell

Mattermost plugins can extend the web and desktop clients without maintaining a source fork. A web-app plugin can add React components to headers, sidebars and root views, and can replace the renderer for a custom post type. This gives Margin a native-feeling interface while keeping Mattermost upgrades manageable.[^5][^6]

### Plugin structure

```text
mattermost-plugin-margin/
  plugin.json
  server/
    api.go
    auth.go
    webhooks.go
    websocket.go
    evidence_embed.go
    margin_client.go
  webapp/
    src/
      plugin.tsx
      components/
        margin_sidebar/
        evidence_frame/
        action_receipt_post/
        agent_session_post/
        pnl_snapshot_post/
        delegation_graph/
      reducers/
      selectors/
      actions/
  contracts/
    post-types.ts
    api.ts
```

The server component should be the only Mattermost component that communicates with Margin and requests Evidence embed sessions. Browser code must never receive Margin service credentials, Evidence management credentials or unrestricted TrueForge credentials.

### Native surfaces

Use four complementary Mattermost surfaces:

1. **Right-hand sidebar:** persistent Margin cockpit for the current channel/space.
2. **Full-screen root component:** Evidence report explorer and agent topology.
3. **Custom post types:** durable summaries for actions, P&L snapshots, research reports, policy denials and run completions.
4. **Slash commands/dialogs:** explicit queries and structured scoping, not confirmation gates.

Mattermost supports root React components and custom post renderers through its plugin registry. Interactive dialogs can gather structured input after a slash command or message action supplies a trigger ID. Since Margin is intended to operate autonomously, dialogs should define objectives or inspect state rather than approve each execution.[^6][^7][^5]

### Commands

```text
/margin status
/margin pnl 30d
/margin explain <action-id>
/margin evidence <report-or-action-id>
/margin research <objective>
/margin agent list
/margin agent inspect <agent-id>
/margin run inspect <run-id>
/margin stop <action-id>
/margin quarantine <agent-id>
```

Mattermost slash commands are suitable for external-service actions and can return text, rich content, buttons or forms to the channel. `stop` and `quarantine` are emergency controls; the ordinary execution path remains policy-driven and does not wait for a manual confirmation.[^8]

### Channel semantics

A Mattermost channel should map to exactly one Margin `Space`, but a `Space` may optionally project into more than one channel for different audiences.

```text
~margin-executive     -> enterprise-level P&L and portfolio
~margin-research      -> claims, papers, reproduction and evidence
~margin-web           -> web opportunities, experiments and releases
~margin-operations    -> backend actions and incidents
~margin-audit         -> receipts, policy results and settlement events
```

Each bot post should include `tenant_id`, `space_id`, `conversation_id`, `action_id`, `agent_profile_version` and `classification` in post properties. The custom renderer can hide raw identifiers while keeping them available for links and audit queries.

## Evidence embedding

Evidence should produce two kinds of output:

- **Snapshot:** a compact PNG, SVG or HTML summary posted into a channel for fast scanning and durable discussion.
- **Interactive report:** an authenticated Evidence page embedded inside the Margin plugin sidebar or root view.

This avoids loading a full analytical application for every message while preserving drill-down when a user opens the report.

### Preferred embed flow

Evidence’s managed embedded-analytics flow uses a backend request to create a user-specific embed URL, followed by an iframe load in the client. The returned URL contains a single-use nonce; user attributes are encrypted, and row-level access rules can filter the rendered data.[^9]

```mermaid
sequenceDiagram
    participant U as Mattermost user
    participant P as Margin plugin UI
    participant S as Margin plugin server
    participant M as Margin API
    participant E as Evidence embed API

    U->>P: Open report
    P->>S: POST /embed-session(report_id)
    S->>S: Validate Mattermost session
    S->>M: Resolve principal, tenant and space
    M-->>S: Authorized report scope
    S->>E: Request nonce URL with scoped attributes
    E-->>S: Single-use embed URL
    S-->>P: Short-lived URL
    P->>E: Load iframe
    E-->>P: Tenant-filtered report
```

The management API key MUST remain server-side. The plugin server MUST derive tenant and user attributes from authenticated server records rather than accepting those attributes from the browser. Evidence recommends short TTLs, backend-only key handling, authenticated-user validation and row-level security for embedded pages.[^9]

### Self-hosted pattern

For a fully self-hosted deployment, Evidence Core can build the report application while an owned gateway provides authentication and tenancy. Use:

```text
Mattermost plugin
    -> margin-report-gateway
        -> authenticate Mattermost user
        -> authorize with Cedar
        -> resolve tenant/space
        -> issue short-lived signed report token
        -> serve/proxy Evidence build
        -> expose only governed tenant views
```

Do not pass raw database credentials to the browser. Do not rely on URL query parameters as the sole tenant boundary. If the self-hosted Evidence build cannot enforce the required per-user data isolation, use one of these strategies:

- Build separate tenant-specific artifacts from tenant-specific governed views.
- Put a query API behind Evidence that applies tenant predicates server-side.
- Restrict the embedded dashboard to internal operators and publish redacted customer views separately.

The report frame should use a restrictive content-security policy, explicit `frame-src`, protected cookies, short-lived tokens and an allow-list for report origins. The plugin should also handle expired sessions by requesting a new embed URL rather than persisting the original URL.

### Mattermost component

```tsx
function EvidenceFrame({reportId}: {reportId: string}) {
  const [src, setSrc] = useState<string>();

  useEffect(() => {
    marginApi.createEvidenceSession(reportId).then(({embedUrl}) => {
      setSrc(embedUrl);
    });
  }, [reportId]);

  if (!src) return <ReportSkeleton />;

  return (
    <iframe
      src={src}
      title="Margin evidence report"
      sandbox="allow-scripts allow-same-origin allow-forms allow-downloads"
      referrerPolicy="no-referrer"
      className="margin-evidence-frame"
    />
  );
}
```

The exact iframe sandbox permissions should be reduced after testing Evidence’s export, navigation and interaction requirements. No wildcard origin should be introduced simply to make embedding work.

### Report catalogue

```text
/evidence/
  executive/
    current-position
    portfolio
    cash-and-runway
  actions/
    action-detail
    attribution
    comparable-history
  agents/
    cost-quality
    tool-usage
    delegation
    failures
  research/
    claim-ledger
    source-provenance
    validity
    reproductions
  web/
    acquisition
    conversion
    retention
    experiments
  audit/
    decisions
    zen-results
    cedar-results
    settlements
```

Each report must accept stable identifiers such as `tenant_id`, `space_id`, `action_id`, `agent_id` and `period`, but the trusted backend must determine which values the viewer may use.

## TrueForge integration

TrueForge should be deployed as a headless runtime behind Margin. Its core server manages streaming execution, context compaction, subagents and persistent sessions; its SDK permits any UI capability to be driven programmatically. This is preferable to exposing TrueForge’s native chat UI as the main product because Mattermost already owns the conversation and collaboration experience.[^2]

### Control flow

```mermaid
sequenceDiagram
    participant MM as Mattermost
    participant MG as Margin
    participant Z as ZEN
    participant C as Cedar
    participant TF as TrueForge
    participant T as Tools
    participant EV as Event store

    MM->>MG: Objective or trigger context
    MG->>MG: Rank opportunity and allocate budget
    MG->>Z: Evaluate business eligibility
    Z-->>MG: Eligible + rule evidence
    MG->>C: Authorize agent/action/resources/context
    C-->>MG: Permit
    MG->>TF: Create bounded session + ActionPacket
    TF->>T: Execute permitted tool calls
    T-->>TF: Results
    TF-->>MG: Stream run events and artifacts
    MG->>EV: Record costs, outcomes and receipts
    MG-->>MM: Custom posts + Evidence links
```

### Agent compilation

A Margin `AgentProfile` should compile into a TrueForge agent specification:

```json
{
  "name": "margin.website.v7",
  "model": "router:balanced",
  "instructions": "skill://website-manager@sha256:...",
  "mcp_servers": [
    {"name": "github", "tool_allow": ["branch", "commit", "open_pr"]},
    {"name": "posthog", "tool_allow": ["query", "create_flag", "create_experiment"]}
  ],
  "skills": [
    "rfc2119",
    "asd-ste100",
    "margin-action-receipts"
  ],
  "iteration_limit": 40,
  "context_management": {
    "compaction": true,
    "max_tokens": 120000
  },
  "dynamic_subagents": true,
  "response_format": "margin_run_result_v1"
}
```

TrueForge supports saved reusable agents and stores the same agent specification whether created by UI or SDK. Margin should use immutable names containing a semantic version or digest because TrueForge agent names are immutable while their stored manifests can be updated; an external version discipline prevents historical ambiguity.[^4]

### Action packet

```json
{
  "action_id": "act_01...",
  "tenant_id": "ten_01...",
  "space_id": "spc_web",
  "agent_profile": "margin.website.v7",
  "objective": "Improve qualified signup contribution profit",
  "constraints": {
    "maximum_cost_usdc": 25,
    "maximum_wall_seconds": 3600,
    "maximum_iterations": 40,
    "data_classification": "internal",
    "network_allow": ["github.com", "posthog.internal"],
    "write_resources": ["repo:web", "posthog:project:main"]
  },
  "success": {
    "metric": "incremental_contribution_profit",
    "minimum_lcb": 0
  },
  "requirements": ["MAR-WEB-0021", "MAR-OBS-0004"],
  "policy_bundle": {
    "zen_decision_id": "zen_...",
    "cedar_snapshot": "sha256:..."
  },
  "expiry": "2026-09-15T04:00:00Z"
}
```

TrueForge receives credentials as short-lived leases scoped to the packet. It must not receive Margin’s wallet root authority, policy-administration credentials or unrestricted database access.

### Run streaming

Map TrueForge events into a stable Margin vocabulary before posting them to Mattermost:

```text
trueforge.session.created       -> margin.run.started
trueforge.model.started         -> margin.run.step.started
trueforge.tool.requested        -> margin.tool.proposed
trueforge.tool.completed        -> margin.tool.completed
trueforge.subagent.created      -> margin.delegation.created
trueforge.artifact.created      -> margin.artifact.created
trueforge.session.completed     -> margin.run.completed
trueforge.session.failed        -> margin.run.failed
```

This adapter insulates Margin from changes to the execution runtime and makes historical reports independent of TrueForge’s internal event names.

## Delegation semantics

Margin should support both persistent teammates and ephemeral subagents.

### Persistent teammates

Persistent teammates have:

- A versioned `AgentProfile`.
- A stable Mattermost bot presentation.
- One or more permitted spaces.
- A long-lived memory scope.
- A defined tool ceiling.
- A cost and quality history.
- Recurring routines.

Examples are Research, Website, Analytics, PR/Release and Operations.

### Ephemeral subagents

Ephemeral subagents exist only for a child objective. Their scope must be narrower than the parent:

\[
Resources(child)\subseteq Resources(parent)
\]

\[
Budget(child)\le BudgetRemaining(parent)
\]

\[
Expiry(child)\le Expiry(parent)
\]

\[
Classification(child)\le ClassificationCeiling(parent)
\]

Dynamic subagents are a TrueForge capability, but Margin should receive the proposed child specification and enforce these inheritance rules before privileged tools become available.[^4]

### Mattermost rendering

A parent action gets one root post. Child agents appear as:

- Thread replies for step-level progress.
- A compact delegation tree in the custom post.
- Links to each child receipt and Evidence run report.
- Final roll-up of child cost, latency, outcome and unused budget.

Do not mirror every token or model thought into Mattermost. Stream meaningful state transitions and retain detailed traces in Langfuse or the execution event store.

## Data model

### Primary tables

```sql
create table agent_profile (
  agent_profile_id uuid primary key,
  tenant_id uuid not null,
  name text not null,
  version integer not null,
  spec_digest text not null,
  trueforge_agent_id text,
  state text not null,
  created_at timestamptz not null
);

create table conversation (
  conversation_id uuid primary key,
  tenant_id uuid not null,
  space_id uuid not null,
  mattermost_channel_id text,
  mattermost_root_post_id text,
  trueforge_session_id text,
  classification text not null,
  created_at timestamptz not null
);

create table action_run (
  run_id uuid primary key,
  action_id uuid not null,
  parent_run_id uuid,
  agent_profile_id uuid not null,
  trueforge_session_id text,
  status text not null,
  budget_usdc numeric not null,
  cost_usdc numeric not null default 0,
  started_at timestamptz,
  ended_at timestamptz
);

create table evidence_report (
  report_id uuid primary key,
  tenant_id uuid not null,
  report_type text not null,
  evidence_page_id text,
  report_path text not null,
  subject_type text not null,
  subject_id uuid not null,
  data_version text not null,
  created_at timestamptz not null
);
```

### Custom post contract

```json
{
  "type": "custom_margin_action_receipt",
  "props": {
    "schema": "margin.action-receipt.v1",
    "tenant_id": "ten_...",
    "space_id": "spc_...",
    "action_id": "act_...",
    "run_id": "run_...",
    "status": "verified_profitable",
    "expected_profit_lcb": 18.2,
    "realized_profit": 27.4,
    "cost": 6.1,
    "evidence_report_id": "rep_...",
    "classification": "internal"
  }
}
```

The Mattermost post is a projection. If it conflicts with the ledger or receipt store, the ledger and receipt store win.

## Identity and policy

Mattermost identity must map to a Margin principal through a server-maintained binding:

```text
mattermost_server_id + user_id
    -> margin_principal_id
    -> tenant memberships
    -> role and attribute set
```

Cedar then evaluates whether the principal may view a report, inspect a run, interrupt an action or submit a new objective. GoRules ZEN evaluates business eligibility such as minimum historical accuracy, minimum margin, evidence count, drift and task/project boundaries. Mattermost roles must not be copied directly into Cedar without an explicit mapping and versioned policy.

### Security requirements

- The Mattermost plugin server MUST validate the authenticated user for every request.
- The plugin MUST NOT trust tenant, role or report-scope values from browser payloads.
- Evidence embed credentials MUST remain server-side.
- Evidence URLs MUST be short-lived and scoped to one viewer and permitted report context.
- TrueForge credentials MUST be short-lived and resource-scoped.
- TrueForge MUST NOT receive policy-administration credentials.
- Every tool call with a protected effect MUST pass Cedar authorization at execution time.
- Every state transition with a commercial boundary MUST pass the applicable ZEN rule.
- Cross-tenant cache keys MUST include tenant and authorization-scope digests.
- Custom Mattermost posts MUST avoid secrets, raw chain-of-thought and restricted source data.

## Evidence views

Evidence should query governed views rather than raw operational schemas:

```text
vw_margin_current_position
vw_margin_portfolio
vw_action_economics
vw_action_comparable_history
vw_agent_cost_quality
vw_agent_tool_usage
vw_delegation_tree
vw_research_claim_validity
vw_policy_decisions
vw_settlement_reconciliation
```

### Executive report

The executive page should show:

- Realized contribution profit.
- Attributed incremental profit.
- Protected reserve.
- Current committed capital.
- Expected profit lower bound.
- Active action count.
- Failed or quarantined actions.
- Profit by agent and action class.
- Forecast versus actual.

### Agent report

For each persistent teammate:

- Versioned specification.
- Success rate and confidence interval.
- Contribution margin distribution.
- Cost per verified outcome.
- Tool and model mix.
- Delegation depth.
- Rework and failure rates.
- Policy denials.
- Context and token cost.
- Comparable production-event count.

### Action receipt

For each action:

- Trigger and objective.
- Evidence available at decision time.
- Statistical metrics.
- ZEN decision and matched rules.
- Cedar authorization results.
- Agent/profile version.
- Tool calls and material effects.
- Cost accumulation.
- External verification.
- Realized and attributable P&L result.
- Settlement references.

## Performance and cost

The interface should be event-driven and progressively rendered.

### Cost controls

- Post snapshots into Mattermost and load live Evidence only when opened.
- Cache report manifests, not unrestricted report data.
- Reuse TrueForge sessions only when tenant, space, classification and agent version match.
- Compact Mattermost thread context before supplying it to TrueForge.
- Store stable facts in the graph/ledger and retrieve them instead of replaying full conversations.
- Route status and lookup commands directly to Margin APIs without invoking an LLM.
- Use model execution only for interpretation, planning or generation.
- Deduplicate equivalent routine triggers and research requests.
- Batch Evidence builds when several events affect the same report.

The total action cost remains:

\[
C_{total}=C_{model}+C_{tool}+C_{compute}+C_{data}+C_{verification}+C_{rework}+E[C_{failure}]
\]

Mattermost rendering and Evidence refresh cost should be attributed to the action or management overhead pool so the platform cannot make its own operating cost disappear from P&L.

## Failure handling

| Failure | Required behaviour |
|---|---|
| Evidence unavailable | Show cached snapshot with freshness timestamp; do not fabricate current values |
| Embed nonce expired | Request a new server-generated URL |
| Mattermost plugin unavailable | Margin continues operating; queue notifications |
| Mattermost message deleted | Authoritative receipt remains intact |
| TrueForge session lost | Reconcile from persisted run events; resume only if idempotency permits |
| Tool call times out | Record indeterminate state and verify external side effects before retry |
| ZEN rule changes mid-run | Re-evaluate at the next protected business transition |
| Cedar policy changes mid-run | Re-authorize every later protected tool call |
| Budget exhausted | Stop or degrade safely; child agents cannot borrow from other actions |
| Cross-tenant scope mismatch | Fail closed and emit a security event |

## Repository topology

```text
margin/
  services/
    engine/
    conversation-gateway/
    trueforge-adapter/
    evidence-gateway/
    statistical-service/
    event-projection/
  packages/
    action-contracts/
    agent-profiles/
    policy-contracts/
    mattermost-contracts/
    evidence-contracts/
  agents/
    research/
      agent.yaml
      SKILL.md
    website/
      agent.yaml
      SKILL.md
    analytics/
      agent.yaml
      SKILL.md
    pr-release/
      agent.yaml
      SKILL.md
  evidence/
    pages/
    sources/
    components/
  policies/
    cedar/
    zen/
  integrations/
    mattermost-plugin-margin/
  docs/
    architecture/
    requirements/
```

Agent, report and policy changes should enter through pull requests. Production records, secrets and runtime state must remain outside the Git repository.

## Build sequence

### Stage one: native shell

- Create the Mattermost server/web-app plugin.
- Map users, teams and channels to Margin principals, tenants and spaces.
- Add `/margin status`, `/margin explain` and `/margin evidence`.
- Implement custom P&L snapshot and action-receipt post types.

### Stage two: Evidence

- Define governed analytical views.
- Build executive, agent and action reports.
- Implement the server-side embed-session endpoint.
- Add the right-hand Evidence sidebar and full-screen explorer.
- Add snapshot generation and freshness indicators.

### Stage three: TrueForge

- Implement immutable `AgentProfile` compilation.
- Create bounded TrueForge sessions from `ActionPacket` objects.
- Normalize run events into Margin events.
- Render run progress and delegation trees in Mattermost.
- Connect receipts to Evidence action pages.

### Stage four: persistence

- Add persistent teammate profiles and routines.
- Add conversation-to-session mapping.
- Add scoped shared and ephemeral execution targets.
- Add memory retrieval and delegation inheritance.
- Add emergency stop and quarantine operations.

## Acceptance criteria

### Mattermost

- A user can open a Margin Evidence report without a second login.
- A user cannot alter the tenant or subject ID to view unauthorized data.
- A custom action post survives report rebuilds and links to the correct immutable receipt.
- A deleted post does not delete or mutate Margin’s receipt.
- Mattermost downtime does not stop autonomous Margin execution.

### Evidence

- Every displayed financial value reconciles to a governed view.
- Every report shows its data freshness and version.
- Tenant isolation is enforced server-side.
- A snapshot and an interactive report resolve to the same data version.
- Evidence cannot write to the canonical ledger.

### TrueForge

- Every production session originates from a valid `ActionPacket`.
- A child agent cannot exceed the parent’s remaining budget, scope, expiry or classification.
- A session cannot use an MCP tool omitted from its compiled agent specification.
- Run events reconcile to Margin’s recorded model, tool and compute costs.
- Retrying an indeterminate external write cannot create a duplicate side effect.

### Autonomy

- Normal actions do not require a user confirmation.
- Business eligibility is enforced through ZEN.
- Security access is enforced through Cedar.
- Financial and compute ceilings are enforced outside the model.
- Operators can stop or quarantine activity without becoming part of the normal approval path.

## Target operating model

```text
                         Mattermost
        channels | threads | commands | native plugin UI
                              |
                 +------------+-------------+
                 |                          |
        Evidence report frame       Agent/run projections
                 |                          |
           Evidence gateway          Conversation gateway
                 |                          |
                 +----------- Margin -------+
                    P&L | portfolio | policy
                              |
           +------------------+------------------+
           |                  |                  |
      Statistical facts   GoRules ZEN       Cedar PDP
           |                  |                  |
           +------------- ActionPacket ----------+
                              |
                       TrueForge runtime
          saved agents | sessions | tools | skills | subagents
                              |
                      Sandboxes/backends
                              |
                 Event store / graph / ledger
                              |
                      Evidence projections
```

This model preserves the strongest Rakazo-like concepts while avoiding a duplicated control plane. Mattermost becomes the collaborative shell already used by the business; Evidence supplies native analytical depth; TrueForge supplies a production-grade execution loop; and the mostly completed Margin engine remains the only system that decides which work is economically valid and authorized.

---

## References

1. [truefoundry/trueforge: The open-source agent harness](https://github.com/truefoundry/trueforge) - TrueForge runs the agent execution loop for you - model calls, MCP tools, skills, sandboxing, approv...

2. [Introducing TrueForge: the open-source agent harness ...](https://www.truefoundry.com/blog/engineering/trueforge-open-source-agent-harness/) - Open-source, vendor-neutral agent harness for production AI agents. Run any model on your own infra,...

3. [GitHub - elie222/rakazo: Open-source Grok Bot alternative. Choose ...](https://github.com/elie222/rakazo) - elie222 / **
rakazo ** Public

**68 ** Branches **8 ** Tags

4. [Create an Agent - TrueForge](https://trueforge.dev/create-agent/overview)

5. [Web app plugins](https://docs.mattermost.com/developers/integrate/plugins/components/webapp) - Web app plugins extend and modify the Mattermost web and desktop apps, without having to fork and re...

6. [Web app plugin SDK reference | Mattermost Documentation](https://docs.mattermost.com/developers/integrate/reference/webapp) - Visit the Plugins section to learn more about developing Mattermost plugins and our recommended deve...

7. [Use interactive dialogs | Mattermost Documentation](https://docs.mattermost.com/developers/integrate/plugins/interactive-dialogs) - Interactive dialogs let applications gather structured input from Mattermost users and submit it bac...

8. [Slash Commands | Mattermost Documentation](https://docs.mattermost.com/integrations-guide/slash-commands) - Execute actions with simple commands inside Mattermost. Learn how to run Mattermost slash commands.

9. [Embedded Analytics - Evidence Docs](https://docs.evidence.dev/features/embedded)

