# MatrAIx, Persona 8B and TrueForge in the Autonomous P&L Architecture — corrected layer model

> **Provenance:** fetched 2026-09-14 from Clay (CloudFront-signed URL, 3a3e9ab6.md, 30,588 bytes).
> **Status:** research input — normative for the policy service (ZEN/Cedar/statistical-gate separation), evidence gates (Wilson LCB, n_eff, promotion ladder), ActionPacket contract, and runtime sequence.
> **Repo mapping:** services/policy implements §Combined decision algebra; services/planner consumes Admissible(a,t); TrueForge is the execution substrate candidate; MatrAIx stays preflight-only.


## Corrected layer model

The architecture should use **TrueForge as the agent runtime**, **MatrAIx/Persona 8B as a pre-production heterogeneous evaluation and experiment-design subsystem**, **GoRules ZEN as the human-readable business eligibility and operating-boundary engine**, and **Cedar as the security authorization layer enforced at every privileged boundary**. Cedar should not decide whether a campaign is commercially sensible; ZEN should not decide whether a workload identity may access a wallet, secret, tenant resource or sandbox capability.

The corrected control path is:

```text
P&L controller
  -> proposes EconomicAction
  -> ZEN evaluates business/task/project admissibility
  -> statistical gate validates historical evidence
  -> optimizer allocates capital and capacity
  -> Cedar authorizes principal/action/resource/context
  -> TrueForge executes the bounded agent loop
  -> sandbox/MCP/wallet/contract enforcement applies the authorization
  -> verifier establishes technical completion
  -> accounting/attribution establishes economic outcome
  -> memory updates action-class evidence
```

MatrAIx runs before, beside and after parts of this path, but never becomes a source of realized revenue or historical production accuracy. It is evaluation infrastructure that instantiates sampled persona records as LLM-driven users across survey, chatbot, web and native-app environments.[^1][^2]

## Layer responsibilities

| Layer | Decides | Must not decide |
|---|---|---|
| P&L controller | Which economic outcome to pursue; action portfolio; capital allocation | Raw filesystem, secret or wallet permissions |
| MatrAIx/Persona 8B | Which heterogeneous user cohorts to simulate; expected failure distribution; segment sensitivity | Production authorization; realized traction; realized P&L |
| GoRules ZEN | Human-readable commercial eligibility, evidence thresholds, task boundaries, project boundaries, operating procedures | Identity authentication; low-level resource access; causal truth |
| Statistical gate | Whether historical evidence is sufficient and robust enough to promote an action class | Whether a principal is authorized to execute it |
| Cedar | Whether principal `p` may perform action `a` on resource `r` in context `c` | Margin forecasts, project prioritization or general workflow orchestration |
| TrueForge | How the model/tool loop runs: model calls, MCP, skills, subagents, context, sessions and sandbox use | Business objective selection; accounting truth; formal authorization semantics by itself |
| Sandbox/workload runtime | Process, filesystem, network, time, CPU, memory and secret isolation | Commercial eligibility |
| Wallet/Arc contract | Irreducible monetary limits and settlement | Model planning or business policy interpretation |
| Verifier | Whether the required technical state or artifact exists | Whether it caused incremental profit unless designed as an economic verifier |
| Ledger/attribution | What was committed, paid, collected and causally attributable | Security permission decisions |

Cedar’s own security guidance defines it as an authorization system: default deny, explicit permits, forbid-overrides-permit and least privilege are central semantics. GoRules describes ZEN/JDM as a business-rules system based on human-readable decision graphs, decision tables, expressions, switches and functions, stored in portable JSON models.[^3][^4][^5][^6]

## MatrAIx and Persona 8B

### What they actually are

Persona 8B is not an 8-billion-parameter model. It is a population representation containing 8.3 billion persona records described by 1,290 categorical dimensions; MatrAIx turns selected records into simulated users by pairing them with an LLM and a reproducible task. The public system supports survey, conversational, web and native application trials, with each task defining its cohort, scenario, target outcome and verifier.[^2][^7][^1]

This means the economically relevant primitive is not “ask Persona 8B whether an idea is good.” It is a controlled trial:

```text
trial_i = (
    persona_i,
    cohort_i,
    task,
    target surface,
    agent/model,
    random seed,
    trajectory,
    verifier result,
    self-report,
    cost
)
```

The paper’s architecture connects population construction, cohort retrieval, persona execution, task-owned verification and population-level reporting. That is valuable because it forces simulation into an explicit experimental contract rather than an unstructured panel discussion among fictional users.[^2]

### Its role here

For economic action `a`, MatrAIx produces **simulation evidence**:

```text
S_a = {
    usability completion rate,
    simulated conversion intent,
    objection distribution,
    price sensitivity by cohort,
    trust/recovery behavior,
    task failure modes,
    trajectory friction,
    segment variance
}
```

This evidence affects priors, experimental design and downside estimates:

```text
prior_before_sim(a) -> posterior_after_sim(a)
```

It must not directly satisfy the production history requirement:

```text
n_historic(a) excludes MatrAIx trials
realized_profit(a) excludes simulated purchases
traction(a) excludes persona responses
```

Tameion explicitly requires genuine usage by a real business and does not count synthetic data as traction. MatrAIx is therefore a preflight and robustness mechanism, not a substitute for customers.

### Economic value

Let:

```text
C_sim(a)       = cost of the persona trial
L_without(a)   = expected loss from launching without simulation
L_with(a)      = expected loss after applying simulation findings
I_sim(a)       = value of information produced by simulation
```

Then:

```text
I_sim(a) = L_without(a) - L_with(a)
NetSimulationValue(a) = I_sim(a) - C_sim(a)
```

Run MatrAIx only when:

```text
E[NetSimulationValue(a)] > 0
```

A more decision-theoretic form compares expected value with and without being allowed to condition the launch decision on the simulation result:

```text
EVSI(a) = E_s[max_d E(U(d,a) | s)] - max_d E_s[E(U(d,a) | s)]
```

where `s` is a possible simulation result and `d` is launch, modify, segment or reject. The trial is justified when:

```text
EVSI(a) > C_sim(a) + opportunity_cost(delay_a)
```

### Cohort construction

Do not sample Persona 8B uniformly. The P&L controller should derive a target market distribution:

```text
W = {w_1, ..., w_K},  Σ_k w_k = 1
```

where each `w_k` is the expected commercial exposure of segment `k`. For each outcome `y`:

```text
population_estimate(y) = Σ_k w_k mean(y_k)
```

But averages can conceal a catastrophic subgroup. Add coverage constraints:

```text
for every critical cohort k:
    n_k >= minimum_cohort_trials_k
    lower_bound(success_k) >= cohort_threshold_k
```

For example, an invoice-collection message might pass overall but fail for long-standing customers, non-native English speakers or high-value accounts. The correct output is not necessarily reject; ZEN can route different approved variants by cohort.

### Persona validation

MatrAIx reported behavioral adherence rather than perfect human fidelity; task quality and the persona-driving model still matter. Therefore every reusable persona task needs calibration metadata:[^2]

```text
PersonaCalibration = {
    target_behavior,
    production_reference_set,
    simulated_distribution,
    observed_distribution,
    calibration_error,
    model_version,
    prompt_version,
    task_version,
    cohort_version
}
```

Use simulation as a production gate only if:

```text
calibration_error <= ε_task
and persona_adherence_LCB >= α_persona
and task_verifier_pass_rate_LCB >= α_verifier
```

If no real reference data exists, label the result **uncalibrated simulation evidence** and let it influence only the exploration budget, not production approval.

### Action lifecycle

MatrAIx fits into four stages:

```text
1. Discovery:
   find objections, segments and failure modes

2. Preflight:
   evaluate candidate offers, messages, interfaces and workflows

3. Experiment design:
   select cohorts, holdouts, variants and metrics for the real deployment

4. Postmortem:
   replay production failures against matched personas and revise the task
```

It should not sit in the synchronous path of every small action. Cache task results by a versioned equivalence key:

```text
sim_key = hash(
    action_class,
    artifact_version,
    target_surface_version,
    cohort_definition,
    persona_model,
    task_version,
    verifier_version
)
```

Invalidate the evidence when any economically material component changes.

## TrueForge

### What it contributes

TrueForge is a vendor-neutral agent harness. Its open-source runtime provides model calls, MCP tools, git-backed skills, sandbox-as-a-tool, subagents, deferred tool loading, Code Mode, large-result offloading, context compaction, checkpoints and persistent session state; it exposes the runtime through chat, an HTTP API and TypeScript SDK. It supports local SQLite operation and hosted operation with Postgres, Redis, Docker Compose or Helm.[^8][^9]

That makes it a strong implementation substrate for this project, especially because the proposed stack has many expensive tools and large outputs. Deferred tool loading, subagents and large-result offloading reduce context pollution, while Code Mode can aggregate multiple MCP calls inside a sandboxed script.[^10]

### What it does not contribute

TrueForge runs the plan–tool–result loop, but the economic controller must remain above it. The official architecture says the harness manages planning, tool calling, context, approvals, state and observability. It does not provide a canonical P&L objective, causal attribution, historical-profit promotion gates, autonomous opportunity discovery, dynamic treasury reserves or proof that a business outcome occurred.[^11][^10]

The separation is:

```text
TrueForge answers:
    How is this bounded agent run executed reliably?

P&L controller answers:
    Why should this run exist, how much may it cost,
    what economic evidence justifies it, and when is it finished?
```

### Fully autonomous mode

TrueForge’s human checkpoint facility should be disabled or bypassed for actions already covered by machine-enforceable policies. “No manual confirmation” should be expressed as:

```text
if ZEN == ELIGIBLE
and statistics == PASS
and optimizer == SELECTED
and Cedar == ALLOW
and sandbox_profile exists
and wallet/contract constraints == PASS:
    TrueForge.execute(action_spec)
else:
    replan_or_stop(reason)
```

This still permits a `BLOCKED` terminal state, but not a routine “ask user?” state. A blocked action returns to the economic controller, which may reduce scope, choose another capability, change supplier, gather more evidence or abandon the action.

### Liveness supervisor

An agent harness can persist a session yet still accept the model’s own assertion that it is done. Add an external supervisor whose stop rule is:

```text
DONE iff
    technical_verifier == PASS
    and economic_evidence_state in {
        MEASUREMENT_PENDING,
        ECONOMICALLY_VERIFIED,
        ECONOMICALLY_FAILED
    }
    and ledger_reconciled == true
    and receipt_committed == true

BLOCKED iff
    no admissible recovery action exists
    or hard policy denies every recovery path
    or remaining budget < minimum recovery cost
    or deadline expired
```

The harness turn may end; the economic action does not end until the supervisor reaches one of those states. This prevents “plausible response generated” from becoming the project completion condition.

### Execution contract

TrueForge should receive a compiled, immutable action packet rather than an open-ended business goal:

```text
ActionPacket = {
    action_id,
    tenant_id,
    project_id,
    objective,
    allowed outputs,
    allowed capabilities,
    forbidden capabilities,
    maximum cost,
    maximum turns,
    maximum wall time,
    sandbox profile,
    network destinations,
    secret handles,
    verifier,
    recovery policy,
    Cedar context,
    ZEN decision id,
    statistical evidence snapshot,
    idempotency key
}
```

Every tool invocation derives from the packet. The model cannot add tools, widen network access, change the success definition or increase its budget.

## Cedar boundary

### Correct function

Cedar is the security and authorization policy decision point. It evaluates:

```text
Authorize(principal, action, resource, context) -> Allow | Deny
```

AWS describes Cedar as fine-grained access control decoupled from application logic, supporting role- and attribute-based models. It should authorize access to tenant data, MCP tools, wallets, secrets, sandboxes, networks, repositories, deployment targets, channels and destructive operations.[^12][^13]

Example entities:

```text
Principal:
    AgentInstance::"run_01"
    WorkloadIdentity::"executor_04"
    Service::"trueforge"

Action:
    Tool::Invoke
    Secret::Read
    Wallet::Transfer
    Sandbox::Create
    Network::Connect
    Repository::Write
    Deployment::Apply

Resource:
    MCPTool::"crm.update_contact"
    Secret::"circle_wallet_signer"
    Wallet::"tenant_ops"
    Domain::"api.customer-crm.example"
    Repository::"campaign-assets"
```

### Sandbox enforcement

Cedar itself returns an authorization decision; the sandbox, MCP gateway, secret broker, filesystem proxy and wallet signer must enforce it. The request path is:

```text
TrueForge tool request
  -> authenticated workload identity
  -> normalized authorization tuple
  -> Cedar decision
  -> enforcement point
  -> capability invocation or deny
```

Use Cedar for rules such as:

```text
- This run may create an ephemeral sandbox but not a persistent privileged pod.
- This workload may read the CRM token only through the CRM broker.
- This project may connect only to declared domains.
- A marketing action cannot invoke payroll or treasury-rebalance tools.
- A collection agent may send messages but cannot modify invoice principal.
- No agent may obtain the raw private key.
- A tenant principal cannot address another tenant’s resources.
```

Cedar schemas should validate entity and context types, and policy inputs must be protected from agent modification; Cedar’s security guide explicitly warns that the application must supply complete, normalized and trustworthy authorization data.[^5]

### Not a commercial engine

Do not encode the following in Cedar:

```text
- campaign needs at least 100 comparable historical events
- lower confidence accuracy must exceed 85%
- median gross margin must exceed 30%
- task must belong to an approved quarterly project
- customer segment requires a specific communication treatment
- failed experiment must remain under its exploration budget
```

Those are business and statistical eligibility rules. Cedar may check that a signed `BusinessDecision` exists and matches the action, but it should not calculate that decision.

## GoRules ZEN boundary

### Correct function

ZEN evaluates human-readable operating logic:

```text
BusinessDecision(facts, evidence, project, task) -> {
    eligible,
    mode,
    budget_class,
    required_verifiers,
    max_scope,
    stop_conditions,
    reason_codes
}
```

GoRules decision tables evaluate conditions into outcomes and can use first-hit or collect policies; JDM decision graphs are human-readable, portable and version-controllable. This makes ZEN appropriate for rules that finance, operations, project owners and auditors should be able to inspect without reading security policy syntax or orchestration code.[^14][^4][^6]

### Example rule families

```text
Business boundary:
    Only improve contribution P&L, working capital, risk-adjusted yield,
    or validated operating capacity.

Project boundary:
    Acquisition actions may affect only Project::Growth-Q4 resources
    and must charge its cost centre.

Task boundary:
    Email collections may alter tone and timing but not principal,
    bank destination or contracted payment terms.

Evidence boundary:
    Production eligibility requires at least 100 comparable verified events
    and a conservative performance threshold.

Economic boundary:
    Expected incremental contribution profit must be positive after
    execution cost, failure cost, refunds and opportunity cost.

Rollback boundary:
    Suspend an action class if rolling loss, error or complaint limits trip.
```

### Decision output

ZEN should return a signed, versioned decision object:

```json
{
  "decision": "eligible",
  "mode": "production",
  "actionClass": "invoice-reminder:v3",
  "historyCohort": "au-smb/net15-45/email/v3",
  "maxInstances": 25,
  "maxSpendCents": 4000,
  "requiredAccuracyLCB": 0.85,
  "requiredMarginLCB": 0.30,
  "minimumHistoricInstances": 100,
  "requiredVerifier": "invoice-payment-attribution:v2",
  "reasonCodes": ["HISTORY_PASS", "MARGIN_PASS", "PROJECT_BOUNDARY_PASS"],
  "ruleVersion": "sha256:..."
}
```

Cedar then authorizes whether this specific run may consume the decision and touch the required resources.

## Historical evidence gates

### First define the event

“100 historic instances” is meaningless until equivalence is defined. Every event must have an immutable class and context signature:

```text
EventClass = hash(
    action type,
    action version,
    target segment,
    channel,
    geography,
    economic regime,
    verifier version,
    attribution method,
    material execution parameters
)
```

Examples that should normally be different classes:

```text
invoice-reminder:v2 vs invoice-reminder:v3
email vs SMS
AU SMB vs US enterprise
cold lead vs existing customer
model A vs materially different model B
30-day attribution window vs 7-day window
```

A hierarchy can pool related evidence, but silent mixing produces false confidence.

### Raw accuracy is insufficient

For `n` Bernoulli outcomes with `k` verified successes:

```text
observed accuracy = p_hat = k / n
```

Do not enforce only:

```text
n >= 100 and p_hat >= x
```

At `n = 100`, an observed 85% is still an estimate. Use a lower confidence bound. For two-sided confidence level `1 - α`, the Wilson lower bound is:

```text
WilsonLCB =
[p_hat + z²/(2n) - z sqrt(p_hat(1-p_hat)/n + z²/(4n²))]
/ [1 + z²/n]
```

NIST documents Wilson confidence limits for binomial proportions and notes their use as an alternative to the basic Wald interval. The business rule should be:[^15][^16]

```text
n_eligible >= 100
and WilsonLCB(success_rate, confidence=95%) >= required_accuracy
```

This is stricter and more defensible than using the point estimate alone.

### Define success precisely

Accuracy must be action-specific:

```text
research extraction:
    success = all required fields externally verified correct

invoice matching:
    success = correct invoice/payment/entity reconciliation

collection message:
    success = compliant delivery with no false balance or recipient

forecast:
    success = outcome falls within declared interval or error <= tolerance

computer-use task:
    success = verifier confirms intended state and forbidden state absent
```

A task may require several dimensions:

```text
success_i =
    technical_correct_i
    and policy_compliant_i
    and financially_reconciled_i
```

Do not let an LLM judge its own success.

### Margin gate

For event `i`, define realized contribution margin:

```text
m_i = (incremental_revenue_i + verified_saving_i
       - variable_cost_i - failure_cost_i - refund_i)
      / max(incremental_revenue_i + verified_saving_i, ε)
```

The simplest historical rule is:

```text
n >= 100
and mean(m_i) >= target_margin
```

But the robust rule should use a lower confidence bound and downside condition:

```text
MarginLCB_95 >= target_margin
and loss_rate_UCB_95 <= maximum_loss_rate
and cumulative_realized_profit > 0
```

For skewed monetary outcomes, calculate `MarginLCB` by tenant-stratified bootstrap rather than assuming normality. Preserve each tenant or customer as a cluster so repeated events from one account do not masquerade as independent evidence.

### Accuracy and margin together

A production promotion gate can be:

```text
Promote(action_class) iff
    n_independent >= 100
    and WilsonLCB_95(accuracy) >= x_accuracy
    and BootstrapLCB_95(mean contribution margin) >= x_margin
    and BootstrapLCB_95(mean incremental profit) > 0
    and loss_rate_UCB_95 <= x_loss
    and maximum_drawdown <= x_drawdown
    and no critical policy violation
    and evidence_recency <= maximum_age
    and segment_coverage == PASS
```

This prevents a high-accuracy but unprofitable task from scaling, and prevents a profitable but operationally unreliable task from scaling.

### Independent instances

One hundred rows are not necessarily one hundred independent observations. Define an effective sample size:

```text
n_eff = (Σ_i w_i)² / Σ_i w_i²
```

Weights can include recency, attribution confidence and similarity:

```text
w_i = recency_i * attribution_confidence_i * similarity_i
```

Require:

```text
raw_n >= 100
and n_eff >= configured_minimum
and independent_tenants >= tenant_minimum
```

For example, 100 reminders to one debtor are not equivalent to 100 comparable debtors.

### Recency and drift

Use exponential decay for historical relevance:

```text
recency_i = exp(-λ age_i)
λ = ln(2) / half_life
```

Store both all-time and rolling evidence:

```text
all_time_gate == PASS
and recent_window_gate == PASS
```

Suspend production if recent performance materially degrades even when lifetime history remains strong.

### Promotion ladder

A practical autonomous ladder is:

| State | Evidence | Allowed behavior |
|---|---|---|
| `SIMULATION_ONLY` | MatrAIx evidence only | No real external effect |
| `SHADOW` | Technical verifier passes on live inputs | Read-only recommendations; no customer or money effect |
| `EXPLORATION` | Positive prior; bounded maximum loss | Small real cohort funded by exploration budget |
| `PROVISIONAL` | Minimum real sample and no critical violations | Limited production scope and low caps |
| `PRODUCTION` | At least 100 comparable real instances plus conservative accuracy and margin bounds | Normal autonomous execution within ZEN and Cedar limits |
| `SCALED` | Multi-segment stability and larger evidence base | Higher throughput/capital caps |
| `SUSPENDED` | Drift, loss, violation or failed bounds | No new execution; diagnose and requalify |

MatrAIx can move an action from `IDEA` to `SIMULATION_ONLY`; it cannot move it to `PRODUCTION`.

## Combined decision algebra

For candidate action `a` at time `t`, define:

```text
Z_a = ZEN(facts_t, history_a, project_a, task_a)
S_a = StatisticalGate(history_a)
C_a = Cedar(principal_a, execute, resources_a, context_a)
W_a = WalletAndContractConstraints(a)
V_a = VerifierAvailable(a)
```

Admissibility is:

```text
Admissible(a,t) =
    Z_a.eligible
    and S_a.pass_for(Z_a.mode)
    and C_a == ALLOW
    and W_a == PASS
    and V_a
```

The portfolio optimizer then selects only admissible actions:

```text
maximize over z_a:
    Σ_a z_a [E(ΔΠ_a) - λ DownsideRisk_a + ν InformationValue_a]

subject to:
    z_a <= Admissible(a,t)
    cash_after_actions >= dynamic_reserve
    project_budget_constraints
    action_concentration_constraints
    TrueForge_capacity_constraints
```

A selected action becomes an immutable `ActionPacket`, is re-authorized by Cedar at execution time, and is run by TrueForge.

## Runtime sequence

```text
1. Observe
   Reconcile ledger, CRM, product, web, vendor and treasury state.

2. Generate
   OpenResearch and specialist agents propose EconomicActions.

3. Simulate when valuable
   MatrAIx tests heterogeneous reactions and failure modes.

4. Classify
   Map proposal to a versioned EventClass and project/task boundary.

5. Evaluate business rules
   ZEN returns mode, limits, evidence requirements and stop rules.

6. Evaluate history
   Statistical service computes raw count, n_eff, confidence bounds,
   drift, segment coverage, drawdown and attribution quality.

7. Optimize
   Select the risk-adjusted action portfolio.

8. Authorize
   Cedar decides access for the run and again for each privileged operation.

9. Execute
   TrueForge runs the bounded model/MCP/subagent/sandbox loop.

10. Enforce
    Sandbox, secret broker, MCP gateway, network proxy, wallet and Arc
    contracts enforce actual capabilities and monetary limits.

11. Verify
    Technical verifier confirms the target state and forbidden-state absence.

12. Measure
    Wait for the economic attribution window and reconcile external events.

13. Learn
    Update the temporal memory and historical evidence store.

14. Re-rule
    ZEN automatically scales, constrains or suspends the action class.
```

## Example rule

Suppose `invoice-reminder:v3` may autonomously send payment reminders.

Historical state:

```text
raw events                    = 137
eligible comparable events    = 118
effective sample size         = 104.6
verified correct events       = 112
observed accuracy             = 94.9%
Wilson accuracy LCB           = computed by statistics service
mean contribution margin      = 71%
bootstrap margin LCB          = computed by statistics service
critical violations           = 0
recent drift                  = false
```

ZEN decision logic:

```text
if comparable_n < 100:
    mode = EXPLORATION
else if n_eff < 100:
    mode = PROVISIONAL
else if accuracy_lcb < 0.90:
    mode = SUSPENDED
else if margin_lcb < 0.30:
    mode = SUSPENDED
else if critical_violations > 0:
    mode = SUSPENDED
else:
    mode = PRODUCTION
    max_batch = 25
    max_daily_cost = configured project limit
```

Cedar logic remains security-specific:

```text
permit AgentRun::invoice-reminder-v3 to invoke Messaging::Send
only for Tenant::A recipients included in its immutable batch resource;
forbid access to Wallet::Treasury, Payroll resources, raw secrets,
and recipients outside Tenant::A.
```

TrueForge then executes message generation, CRM retrieval and sending inside that envelope. The verifier checks the correct recipient, amount, invoice reference, approved template constraints and delivery result. Payment collection is measured later and posted separately; the message’s attributed profit is not known merely because the send succeeded.

## Architecture correction

The previous framing combined Cedar with business constraints too loosely. The precise separation is:

```text
ZEN:
    Is this kind of work commercially, statistically and procedurally allowed?

Cedar:
    May this authenticated agent instance perform this operation on this
    resource under this exact context?

TrueForge:
    Execute the allowed work reliably with models, tools, skills,
    subagents, context management and isolated compute.

MatrAIx:
    Estimate heterogeneous user response and discover failure modes before
    spending scarce real-world risk budget.

Statistical gate:
    Prove that the stated historical threshold is actually supported by
    enough comparable, recent, independent and externally verified events.
```

This separation preserves human readability without weakening the security boundary. It also prevents generated simulation results, model confidence or task completion from being mistaken for production accuracy or realized margin.

---

## References

1. [MatrAIx-ai/MatrAIx-Persona-8B: Simulate Before Reality. - GitHub](https://github.com/MatrAIx-ai/MatrAIx-Persona-8B) - Simulate Before Reality. . Contribute to MatrAIx-ai/MatrAIx-Persona-8B development by creating an ac...

2. [MatrAIx: Simulating the World with 8.3 Billion Persona Agents](https://arxiv.org/html/2608.04205v1)

3. [gorules/zen: Open-source Business Rules Engine ...](https://github.com/gorules/zen) - ZEN Engine is a cross-platform, open-source Business Rules Engine (BRE) written in Rust, with native...

4. [Key concepts](https://docs.gorules.io/learn/getting-started/key-concepts) - Learn the building blocks of GoRules: decision graphs, decision tables, expressions, and functions. ...

5. [Security | Cedar Policy Language Reference Guide](https://docs.cedarpolicy.com/other/security.html) - Cedar security

6. [JDM Standard](https://docs.gorules.io/developers/jdm/standard) - JDM (JSON Decision Model) is the file format used by GoRules to represent decision graphs. It's a hu...

7. [MatrAIx-Persona-8B/docs/application/task-guide.md at main ...](https://github.com/MatrAIx-ai/MatrAIx-Persona-8B/blob/main/docs/application/task-guide.md) - Simulate Before Reality. . Contribute to MatrAIx-ai/MatrAIx-Persona-8B development by creating an ac...

8. [truefoundry/trueforge: The open-source agent harness](https://github.com/truefoundry/trueforge) - TrueForge runs the agent execution loop for you - model calls, MCP tools, skills, sandboxing, approv...

9. [trueforge/README.md at main - GitHub](https://github.com/truefoundry/trueforge/blob/main/README.md) - The open-source agent harness - the runtime layer that turns an LLM into a working agent. - truefoun...

10. [Capabilities that run in the...](https://www.truefoundry.com/docs/agent-platform/agent-harness/overview)

11. [Introducing TrueForge: the open-source agent harness ...](https://www.truefoundry.com/blog/engineering/trueforge-open-source-agent-harness/) - Open-source, vendor-neutral agent harness for production AI agents. Run any model on your own infra,...

12. [Introducing Cedar, an open-source language for access ...](https://aws.amazon.com/about-aws/whats-new/2023/05/cedar-open-source-language-access-control/) - Discover more about what's new at AWS with Introducing Cedar, an open-source language for access con...

13. [Using Open Source Cedar to Write and Enforce Custom ...](https://aws.amazon.com/blogs/opensource/using-open-source-cedar-to-write-and-enforce-custom-authorization-policies/) - Cedar is an open source language and software development kit (SDK) for writing and enforcing author...

14. [zen/bindings/nodejs/README.md at master · gorules/zen](https://github.com/gorules/zen/blob/master/bindings/nodejs/README.md) - Open-source Business Rules Engine for your Rust, NodeJS, Python or Go applications. - gorules/zen

15. [Estimating Instrument Performance: with Confidence Intervals ...](https://nvlpubs.nist.gov/nistpubs/TechnicalNotes/NIST.TN.2119.pdf)

16. [7.2.4.1. Confidence intervals - NIST](https://www.itl.nist.gov/div898/handbook/prc/section2/prc241.htm)

