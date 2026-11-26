> **Provenance:** received 2026-09-12 from Clay via syndesi (clay_doc1.md, 21,958 bytes) — compact variant.
> **Status:** research input — normative for the Mattermost/Evidence/TrueForge interface layer, Rakazo-style domain model, event normalization and acceptance criteria.
> **Note:** fuller variant with references archived as margin-interface-architecture.md; corrected policy-layer semantics in matraitx-trueforge-layer-model.md.

# Margin Interface Architecture

## Mattermost, Evidence and TrueForge

## Decision

Margin SHOULD use **Mattermost as its primary operator workspace**, **Evidence as its embedded analytical surface**, and **TrueForge as its bounded agent-execution runtime**. Margin MUST remain the sole economic and policy authority.

The useful Rakazo-style concepts—persistent teammates, scoped spaces, conversations, routines, isolated computers and delegation—SHOULD become Margin domain objects. Margin SHOULD NOT add another authoritative orchestration layer.

```text
Mattermost = collaboration, commands, notifications, operational UI
Evidence   = reports, charts, analytical drill-down, decision evidence
TrueForge  = model/tool/subagent execution, sandboxes and sessions
Margin     = P&L authority, planning, budgets, policy and attribution
```

TrueForge exposes its execution loop through an HTTP API, TypeScript SDK, chat UI and embeddable UI SDK. It manages model calls, MCP tools, skills, sandboxing, context and sessions.[cite:175][cite:181]

## Authority boundaries

| Layer | Authoritative for | Not authoritative for |
|---|---|---|
| Margin | Opportunities, P&L, budgets, action portfolio, attribution, ZEN results, Cedar requests and receipts | Chat or chart rendering |
| Mattermost | Teams, channels, threads, messages and plugin UI | Financial truth, policy or execution authority |
| Evidence | Versioned SQL/Markdown reports, components, charts and filters | Ledger events, authorization or workflow state |
| TrueForge | Agent runs, model/tool loops, skills, subagents, sandboxes and streamed run events | Economic priority, P&L attribution or expanded permissions |
| Memory/graph | Entities, claims, relationships, episodes and reusable context | Settlement truth |
| Event/ledger | Costs, revenue, settlements, experiment assignments and immutable receipts | Presentation state |

The governing invariant is:

\[
Authority(Mattermost)=0
\]

\[
Authority(Evidence)=0
\]

\[
Authority(TrueForge)\subseteq ActionPacket
\]

Mattermost transports intent. Evidence renders governed facts. TrueForge chooses implementation steps only inside a Margin-issued action envelope.

## Rakazo-style model

Rakazo models persistent bots with conversations, memory, routines and history, plus shared or isolated computers and delegation to peers or temporary subagents.[cite:1] Margin can reproduce those product semantics through Mattermost and TrueForge.

| Product concept | Margin entity | Mattermost projection | TrueForge projection |
|---|---|---|---|
| Organization | `Tenant` | Team or mapped tenant | Credential/connector namespace |
| Project/function | `Space` | Channel | Session metadata and resource scope |
| Persistent teammate | `AgentProfile` | Bot identity and profile card | Saved agent specification |
| Conversation | `Conversation` | Thread | Resumable session |
| Routine | `TriggerDefinition` | Scheduled result thread | Session invocation |
| Shared computer | `ExecutionTarget(space)` | Status card | Permitted shared sandbox |
| Private computer | `ExecutionTarget(action)` | Status card | Ephemeral isolated sandbox |
| Delegation | `DelegationEdge` | Child thread or linked post | Child session or subagent |
| Artifact | `ArtifactManifest` | Attachment/link | Run output |
| Decision history | `DecisionReceipt` | Custom post | Run and event references |

### Persistence requirements

- `AgentProfile` MUST be versioned. A production action MUST retain the exact version used.
- `Conversation` MUST bind to one tenant, one space and one classification ceiling.
- `Routine` MUST emit an opportunity or proposal. It MUST NOT directly expand authority.
- `ExecutionTarget` MUST specify image, network policy, credentials, expiry and action classes.
- A `DelegationEdge` MUST preserve the parent action and inherit a reduced scope.
- `DecisionReceipt` MUST be append-only.
- Mattermost retention or message deletion MUST NOT alter authoritative Margin records.

## Mattermost shell

Mattermost web-app plugins can register React components in headers, sidebars and root views and can supply custom renderers for post types without maintaining a Mattermost source fork.[cite:402][cite:403]

### Plugin topology

```text
mattermost-plugin-margin/
  plugin.json
  server/
    api.go
    auth.go
    margin_client.go
    evidence_embed.go
    websocket.go
  webapp/src/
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
  contracts/
    post-types.ts
    api.ts
```

The plugin server MUST be the only Mattermost component that holds Margin service credentials or Evidence management credentials.

### Native surfaces

1. **Right sidebar:** Current channel/space P&L, active actions, incidents and agents.
2. **Root view:** Full Evidence explorer and agent/delegation topology.
3. **Custom posts:** Action receipts, P&L snapshots, policy denials, research findings and run completion.
4. **Slash commands:** Explicit inspection and objective submission.
5. **Interactive dialogs:** Structured scope definition, emergency stop and quarantine—not routine approvals.

Mattermost interactive dialogs can collect structured input following a slash command or message action.[cite:408] Slash-command integrations can return rich messages, buttons and forms.[cite:411]

```text
/margin status
/margin pnl 30d
/margin explain <action-id>
/margin evidence <report-id>
/margin research <objective>
/margin agent inspect <agent-id>
/margin run inspect <run-id>
/margin stop <action-id>
/margin quarantine <agent-id>
```

`stop` and `quarantine` are emergency controls. Normal Margin execution MUST NOT wait for human confirmation.

### Channel mapping

```text
~margin-executive  -> P&L, portfolio and treasury
~margin-research   -> claims, papers, provenance and reproductions
~margin-web        -> web interventions, experiments and PRs
~margin-operations -> backend actions and incidents
~margin-audit      -> receipts, policies and settlements
```

Each post SHOULD carry `tenant_id`, `space_id`, `conversation_id`, `action_id`, `agent_profile_version` and `classification` in its properties.

## Evidence embedding

Evidence SHOULD produce:

- A compact snapshot for fast channel scanning.
- An interactive authenticated report in the sidebar or root view.

Evidence’s embedded-analytics flow uses a backend-generated, user-specific iframe URL. The URL contains a single-use nonce; user attributes can be encrypted, and row-level access rules can filter the report.[cite:393]

### Managed embed flow

```mermaid
sequenceDiagram
    participant U as Mattermost user
    participant P as Margin plugin UI
    participant S as Plugin server
    participant M as Margin
    participant E as Evidence

    U->>P: Open report
    P->>S: Request report session
    S->>S: Validate Mattermost session
    S->>M: Resolve principal and permitted scope
    M-->>S: Tenant, space and report authorization
    S->>E: Request scoped single-use URL
    E-->>S: Embed URL
    S-->>P: Short-lived URL
    P->>E: Load iframe
    E-->>P: Filtered report
```

The Evidence API key MUST remain server-side. The server MUST derive identity and report scope from authenticated records, not from browser-supplied tenant attributes. Evidence recommends backend-only key handling, short TTLs, user validation and row-level access rules.[cite:393]

### Self-hosted pattern

```text
Mattermost plugin
  -> Margin report gateway
      -> authenticate Mattermost user
      -> authorize with Cedar
      -> resolve tenant and space
      -> issue short-lived report token
      -> serve/proxy Evidence
      -> expose governed tenant views only
```

If Evidence Core cannot enforce required per-user isolation, Margin MUST use tenant-specific builds, a server-side query service with mandatory tenant predicates, or restricted internal dashboards with separately generated customer views.

### Frame component

```tsx
function EvidenceFrame({reportId}: {reportId: string}) {
  const [src, setSrc] = useState<string>();

  useEffect(() => {
    marginApi.createEvidenceSession(reportId)
      .then(({embedUrl}) => setSrc(embedUrl));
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

The deployed iframe permissions MUST be reduced to the minimum Evidence needs. The report origin MUST be allow-listed explicitly.

### Report catalogue

```text
/evidence/
  executive/
    current-position
    action-portfolio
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
    claims
    provenance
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

Evidence MUST query governed views rather than raw transactional schemas.

```text
vw_margin_current_position
vw_margin_action_portfolio
vw_action_economics
vw_action_comparable_history
vw_agent_cost_quality
vw_agent_tool_usage
vw_delegation_tree
vw_research_claim_validity
vw_policy_decisions
vw_settlement_reconciliation
```

## TrueForge runtime

TrueForge SHOULD run headlessly behind Margin. Its server manages streaming execution, sessions, subagents and context compaction, while its API/SDK permits the runtime to be driven from an external UI.[cite:181]

```mermaid
sequenceDiagram
    participant MM as Mattermost
    participant M as Margin
    participant Z as ZEN
    participant C as Cedar
    participant TF as TrueForge
    participant T as Tools
    participant EV as Event store

    MM->>M: Objective or inspection request
    M->>M: Rank opportunity and allocate budget
    M->>Z: Evaluate business eligibility
    Z-->>M: Decision and evidence
    M->>C: Authorize principal/action/resources/context
    C-->>M: Permit
    M->>TF: Start bounded session
    TF->>T: Execute permitted calls
    T-->>TF: Results
    TF-->>M: Stream events and artifacts
    M->>EV: Record costs, outcomes and receipts
    M-->>MM: Post projections and Evidence links
```

### Agent compilation

TrueForge supports reusable agent specifications containing a model, instructions, tools, skills and runtime behaviour. Its API exposes tool filters, iteration limits, approval policy, context management and response formats.[cite:399]

```json
{
  "name": "margin.website.v7",
  "model": "router:balanced",
  "instructions": "skill://website-manager@sha256:...",
  "mcp_servers": [
    {"name": "github", "tool_allow": ["branch", "commit", "open_pr"]},
    {"name": "posthog", "tool_allow": ["query", "create_flag", "create_experiment"]}
  ],
  "skills": ["rfc2119", "asd-ste100", "margin-receipts"],
  "iteration_limit": 40,
  "context_management": {"compaction": true, "max_tokens": 120000},
  "dynamic_subagents": true,
  "response_format": "margin_run_result_v1"
}
```

Margin SHOULD assign an immutable version or digest to every production agent definition.

### Action packet

```json
{
  "action_id": "act_01...",
  "tenant_id": "ten_01...",
  "space_id": "spc_web",
  "agent_profile": "margin.website.v7",
  "objective": "Improve qualified-signup contribution profit",
  "constraints": {
    "maximum_cost_usdc": 25,
    "maximum_wall_seconds": 3600,
    "maximum_iterations": 40,
    "classification": "internal",
    "network_allow": ["github.com", "posthog.internal"],
    "write_resources": ["repo:web", "posthog:project:main"]
  },
  "success": {
    "metric": "incremental_contribution_profit",
    "minimum_lcb": 0
  },
  "requirements": ["MAR-WEB-0021", "MAR-OBS-0004"],
  "zen_decision_id": "zen_...",
  "cedar_snapshot": "sha256:...",
  "expiry": "2026-09-15T04:00:00Z"
}
```

TrueForge MUST receive short-lived scoped credentials. It MUST NOT receive wallet root authority, policy-administration credentials or unrestricted financial-database access.

### Event normalization

```text
trueforge.session.created   -> margin.run.started
trueforge.model.started     -> margin.run.step.started
trueforge.tool.requested    -> margin.tool.proposed
trueforge.tool.completed    -> margin.tool.completed
trueforge.subagent.created  -> margin.delegation.created
trueforge.artifact.created  -> margin.artifact.created
trueforge.session.completed -> margin.run.completed
trueforge.session.failed    -> margin.run.failed
```

Margin SHOULD normalize runtime events so reports and receipts do not depend on TrueForge’s internal event vocabulary.

## Delegation model

### Persistent teammates

Persistent teammates SHOULD have:

- A versioned `AgentProfile`.
- A stable Mattermost identity.
- Explicit permitted spaces.
- A long-lived memory scope.
- A tool ceiling.
- Cost and quality history.
- Recurring routines.

Initial teammates:

- Research Agent
- Website Agent
- Analytics Agent
- PR/Release Agent
- Operations Agent

### Ephemeral subagents

A child agent MUST be narrower than its parent:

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

TrueForge supports dynamic subagents, but Margin MUST enforce inheritance before a child receives protected tools.[cite:399]

A parent action SHOULD have one Mattermost root post. Child runs SHOULD appear as thread replies, a compact delegation tree, and links to immutable receipts and Evidence reports.

## Data contracts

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

### Post projection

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

The post is a projection. The ledger and immutable receipt win if a projection conflicts with authoritative state.

## Identity and enforcement

```text
mattermost_server_id + mattermost_user_id
  -> margin_principal_id
  -> tenant memberships
  -> role and attributes
```

- Cedar MUST authorize report viewing, run inspection, interrupts and protected tool calls.
- GoRules ZEN MUST evaluate business, project and statistical eligibility.
- Mattermost roles MUST pass through an explicit, versioned mapping before use in Cedar.
- The plugin MUST NOT trust browser-provided tenant or role fields.
- Cross-tenant cache keys MUST include tenant and authorization-scope digests.
- Custom posts MUST NOT contain secrets, raw chain-of-thought or restricted source data.

## Performance model

- Post static snapshots first; load Evidence only when opened.
- Route deterministic status queries directly to Margin APIs.
- Invoke models only for interpretation, planning or generation.
- Compact Mattermost context before sending it to TrueForge.
- Store stable facts in the graph and ledger instead of replaying full threads.
- Deduplicate equivalent routines and research requests.
- Batch Evidence rebuilds for related events.
- Attribute UI, report and runtime costs to actions or management overhead.

\[
C_{total}=C_{model}+C_{tool}+C_{compute}+C_{data}+C_{verification}+C_{rework}+E[C_{failure}]
\]

## Failure behaviour

| Failure | Required behaviour |
|---|---|
| Evidence unavailable | Show a cached snapshot with freshness time; do not claim it is current |
| Embed URL expired | Request a new server-generated URL |
| Mattermost unavailable | Margin continues; notifications queue |
| Mattermost post deleted | Authoritative receipt remains |
| TrueForge session lost | Reconcile persisted events and resume only if idempotent |
| Tool timeout | Verify external side effects before retry |
| ZEN changed mid-run | Re-evaluate at the next protected business transition |
| Cedar changed mid-run | Re-authorize each later protected call |
| Budget exhausted | Stop or degrade safely |
| Tenant mismatch | Fail closed and emit a security event |

## Repository layout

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
    website/
    analytics/
    pr-release/
    operations/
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

Agent, report and policy definitions SHOULD change through pull requests. Runtime state, production data and credentials MUST stay outside Git.

## Delivery stages

### Stage 1: Mattermost shell

- Build the server/web-app plugin.
- Map users, teams and channels to principals, tenants and spaces.
- Add `status`, `explain` and `evidence` commands.
- Add custom P&L and action-receipt posts.

### Stage 2: Evidence

- Create governed analytical views.
- Build executive, agent and action reports.
- Implement the server-side embed endpoint.
- Add the Evidence sidebar and full-screen explorer.
- Add snapshot generation and data-freshness indicators.

### Stage 3: TrueForge

- Compile immutable `AgentProfile` definitions.
- Start bounded sessions from `ActionPacket` objects.
- Normalize run events.
- Render progress and delegation in Mattermost.
- Link receipts to Evidence action pages.

### Stage 4: Persistent teammates

- Add routines and conversation/session mapping.
- Add shared and ephemeral execution targets.
- Add scoped memory retrieval.
- Add delegation inheritance.
- Add emergency stop and quarantine.

## Acceptance criteria

### Mattermost

- Users can open permitted Evidence reports without a second login.
- Changing a tenant or subject identifier cannot reveal unauthorized data.
- Deleting a post cannot mutate the corresponding receipt.
- Mattermost downtime does not stop autonomous execution.

### Evidence

- Every financial value reconciles to a governed view.
- Every report displays data freshness and version.
- Tenant isolation is server-enforced.
- Snapshot and interactive report use the same data version.
- Evidence cannot write to the canonical ledger.

### TrueForge

- Every production session originates from a valid `ActionPacket`.
- Child agents cannot exceed parent budget, scope, expiry or classification.
- Sessions cannot invoke unlisted MCP tools.
- Model, tool and compute costs reconcile to Margin events.
- Retrying an indeterminate write cannot duplicate the side effect.

### Autonomy

- Normal actions require no human confirmation.
- ZEN enforces business eligibility.
- Cedar enforces security authorization.
- Financial and compute ceilings exist outside the model.
- Operators can stop or quarantine activity without becoming a normal approval gate.

## Target topology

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
          agents | sessions | tools | skills | subagents
                              |
                      Sandboxes/backends
                              |
                 Event store / graph / ledger
                              |
                      Evidence projections
```

This design preserves the strongest persistent-teammate concepts while avoiding a duplicated control plane. Mattermost is the collaborative product shell, Evidence supplies analytical depth, TrueForge supplies execution, and Margin remains the sole system that decides which work is economically valid and authorized.
