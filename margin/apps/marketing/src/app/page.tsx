import { Page, Label } from "@/components/site";

const LOOP_STAGES: [string, string][] = [
  ["Observe", "Pull live state: treasury balances, open commitments, inbox, market prices."],
  ["Reconcile", "Match every on-chain movement against the double-entry ledger. Reality first."],
  ["Diagnose", "Find where profit is leaking, stalled, or unrealized across the book."],
  ["Generate", "Draft candidate plays: pricing, procurement, reallocation, cuts."],
  ["Research", "Verify assumptions behind each candidate against live evidence."],
  ["Simulate", "Run candidates forward: cost, revenue, risk, and worst-case loss."],
  ["Select", "Rank by expected attributable contribution, not plausibility."],
  ["Authorize", "Submit the play through the authority stack. Default answer: denied."],
  ["Execute", "Spend from the on-chain treasury only with a signed budget allocation."],
  ["Verify", "Confirm the world actually changed — on-chain, not in the plan."],
  ["Attribute", "Tie realized outcomes back to the play that caused them."],
  ["Learn", "Update the book. What earned its budget keeps it; what didn't, loses it."],
  ["Repeat", "The loop never concludes. Profit is a rate, not a destination."],
];

const STACK_LAYERS: [string, string, string, string][] = [
  [
    "L5",
    "On-chain budget contract",
    "Arc · USDC",
    "A hard, protocol-level ceiling. Agent authority is delegated from an immutable treasury allocation — it cannot spend what it was never given, and every draw is a public transaction.",
  ],
  [
    "L4",
    "Cedar authorization",
    "Default-deny",
    "Fine-grained policy over who may do what to which resource. Everything not explicitly permitted is denied — including by the agent itself.",
  ],
  [
    "L3",
    "Commercial rules",
    "ZEN engine",
    "GoRules ZEN encodes the business's commercial judgment: what we buy, from whom, at what price, under which conditions — evaluated deterministically before any spend.",
  ],
  [
    "L2",
    "P&L constraint engine",
    "Hard gates",
    "Three gates every play must pass: positive lower-bound contribution, protected reserve untouched, bounded maximum loss. Fail any one and the play does not exist.",
  ],
  [
    "L1",
    "Planner",
    "Subordinate",
    "Only now does the planner see the world — through the filters above. It can propose anything. It can override nothing.",
  ],
];

const PRINCIPLES: [string, string, string][] = [
  [
    "01",
    "Profit is the only scoreboard",
    "Completed tasks are cost. A agent that ships fifty features and loses money is a cost center with extra steps. Margin is scored on realized, attributable operating profit — revenue verified on-chain minus fully-loaded cost.",
  ],
  [
    "02",
    "Attribution or it didn't happen",
    "Any agent can claim its work 'drove revenue'. Margin ties every dollar of realized outcome back to the specific authorized play that caused it, through the event-sourced ledger. Unattributable wins are treated as noise.",
  ],
  [
    "03",
    "It earns the right to spend",
    "The treasury is not a budget to burn — it is a testnet float the operator must justify. Spending authority persists only while the book stays profitable: earn it, keep it; lose it, lose the keys (metaphorically — the contract does it literally).",
  ],
  [
    "04",
    "Plans are hypotheses",
    "A plan is not an achievement. Margin treats every plan as a falsifiable claim about the world, simulated before authorization and verified after execution. The ledger keeps score of who was right.",
  ],
];

const SAFETY: [string, string, string][] = [
  [
    "halt",
    "Emergency stop",
    "The one human control. One command halts all new authorizations immediately; in-flight actions run to a safe boundary. No approval queues — because the guardrails are code, the stop is the override.",
  ],
  [
    "receipt",
    "Immutable receipts",
    "Every authorized action emits a cryptographically anchored receipt: the decision inputs, the policy evaluation, the simulation bounds, and the on-chain transaction reference. Auditable forever, forgeable never.",
  ],
  [
    "degrade",
    "Failure-safe by default",
    "Budget exhausted → stop or degrade to free actions. Attribution unclear → don't spend. Simulation inconclusive → deny. Every failure mode resolves toward 'spend less', never 'spend anyway'.",
  ],
];

export default function Home() {
  return (
    <Page>
      {/* ============ HERO ============ */}
      <section className="intro">
        <div>
          <Label>Margin · Autonomous P&amp;L Operator</Label>
          <h1>
            An autonomous operator that must <em>earn</em> the right to keep
            spending.
          </h1>
          <div className="prose">
            <p>
              Margin is an autonomous CFO/COO for a bounded{" "}
              <b>testnet-USDC treasury</b> that settles on the Arc blockchain.
              It runs a business — observes, plans, spends, verifies — in a
              closed loop, and its only objective function is{" "}
              <b>realized, attributable operating profit</b>. Not completed
              tasks.
            </p>
            <p>
              Every paid action must survive the authority stack — on-chain
              budget, default-deny policy, commercial rules, and hard P&amp;L
              gates — before a single cent moves. Denied? It replans.
            </p>
          </div>
          <div className="cta-row">
            <a className="button" href="#">
              Watch the demo ▶
            </a>
            <a className="button ghost" href="#">
              Live reviewer access
            </a>
          </div>
        </div>

        <div className="terminal" aria-label="Terminal visualization of the Margin loop">
          <div className="term-bar">
            <i />
            <i />
            <i />
            <span>margin — loop 0x2f4a · arc testnet</span>
          </div>
          <div className="term-body">
            <div className="head">
              treasury&nbsp;=n&nbsp;<span className="ok">10,000.00</span>&nbsp;USDC&nbsp;&nbsp;·&nbsp;&nbsp;realized&nbsp;P&amp;L&nbsp;<span className="ok">+142.55</span>&nbsp;&nbsp;·&nbsp;&nbsp;drawdown&nbsp;<span className="dim">−0.8%</span>
            </div>
            <div className="loop-line live">
              <span className="st">$ margin run --loop</span>
              <br />
              <span className="st">01 OBSERVE</span> &nbsp;→&nbsp; <b>02 RECONCILE</b>{" "}
              &nbsp;→&nbsp; <b className="st">03 DIAGNOSE</b> &nbsp;→&nbsp;{" "}
              <b className="st">04 GENERATE</b>
              <br />
              &nbsp;&nbsp;→&nbsp; <b className="st">05 RESEARCH</b> &nbsp;→&nbsp;{" "}
              <b className="st">06 SIMULATE</b> &nbsp;→&nbsp;{" "}
              <b className="st">07 SELECT</b>
              <br />
              &nbsp;&nbsp;→&nbsp; <b className="st">08 AUTHORIZE</b>{" "}
              &nbsp;→&nbsp; <b className="st">09 EXECUTE</b> &nbsp;→&nbsp;{" "}
              <b className="st">10 VERIFY</b>
              <br />
              &nbsp;&nbsp;→&nbsp; <b className="st">11 ATTRIBUTE</b>{" "}
              &nbsp;→&nbsp; <b className="st">12 LEARN</b> &nbsp;→&nbsp;{" "}
              <b className="st">13 REPEAT</b>
              <br />
              <span className="st">
                ↺ cycle 847 · 2.3s · receipts #8401–#8412 sealed
              </span>
            </div>
            <br />
            <div>
              <span className="dim">&gt; authorize play: reorder stock, 120.00 USDC</span>
              <br />
              <span className="dim">&nbsp;&nbsp;cedar: allow(inventory, purchase)</span>
              <br />
              <span className="dim">&nbsp;&nbsp;zen: supplier=acme · margin≥12%</span>
              <br />
              <span className="ok">&nbsp;&nbsp;p&amp;l: lower-bound +18.40 ✓ reserve ✓ max-loss ✓</span>
              <br />
              <span className="ok">&nbsp;&nbsp;executed · tx 0x8f3…c21 · receipt #8413</span>
              <br />
              <span className="dim">&gt; authorize play: podcast ads, 400.00 USDC</span>
              <br />
              <span className="warn">&nbsp;&nbsp;p&amp;l: lower-bound −112.00 ✗ DENIED → replanning…</span>
              <br />
              <span className="dim">&gt;</span> <span className="cursor" />
            </div>
          </div>
        </div>
      </section>

      {/* ============ THE LOOP ============ */}
      <section className="section" id="loop">
        <div className="section-head">
          <div>
            <Label>01 / The Loop</Label>
            <h2>Thirteen stages. Zero skipped steps.</h2>
          </div>
          <p>
            One full turn of the operating loop, from raw observation to updated
            beliefs. The loop is the product: every cycle ends with the ledger
            knowing more about what actually earns money than the cycle before.
          </p>
        </div>
        <div className="loop-grid">
          {LOOP_STAGES.map(([name, desc], i) => (
            <div className="stage" key={name}>
              <span>{String(i + 1).padStart(2, "0")}</span>
              <h3>{name}</h3>
              <p>{desc}</p>
            </div>
          ))}
          <div className="stage">
            <span>↺</span>
            <h3>Repeat</h3>
            <p>
              Back to Observe with an updated book. The bar for spending rises
              with everything learned.
            </p>
          </div>
        </div>
        <p className="loop-note">
          <b>Rust core</b> · event-sourced double-entry ledger · on-chain tx
          refs · analytics dashboard · subagent delegation with budget
          inheritance (child budget ≤ parent remaining)
        </p>
      </section>

      {/* ============ AUTHORITY STACK ============ */}
      <section className="section" id="authority">
        <div className="section-head">
          <div>
            <Label>02 / Authority Stack</Label>
            <h2>The planner is the junior most layer in the stack.</h2>
          </div>
          <p>
            Every paid action passes upward through five layers, each able to
            veto the ones below. The planner can never override the layers above
            it — that is not a prompt instruction, it is the architecture.
          </p>
        </div>
        <div className="stack-wrap">
          <div className="stack">
            {STACK_LAYERS.map(([n, title, tag, desc], i) => (
              <div key={n}>
                <div className={i === STACK_LAYERS.length - 1 ? "layer planner" : "layer"}>
                  <span className="n">{n}</span>
                  <h3>
                    {title} <span>{tag}</span>
                  </h3>
                  <p>{desc}</p>
                </div>
                {i < STACK_LAYERS.length - 1 && (
                  <div className="stack-arrow">▼ passes down only if allowed</div>
                )}
              </div>
            ))}
          </div>
          <div className="gate-card">
            <h3>DENIED → REPLAN</h3>
            <p>
              There is no human approving actions mid-loop. When a play fails
              any layer, it is rejected before money moves, and the planner is
              sent back:
            </p>
            <p className="deny">
              <code>
                authorize(play=P-114, spend=400.00) → P&amp;L_GATE: lower_bound
                = −112.00 &lt; 0 → DENY
              </code>
            </p>
            <p className="deny">
              <code>planner: regenerating candidates under tighter bounds…</code>
            </p>
            <p>
              No human approval per action. The only human control in the system
              is the <b>emergency stop</b>.
            </p>
          </div>
        </div>
      </section>

      {/* ============ WHY PROFIT ============ */}
      <section className="section" id="profit">
        <div className="section-head">
          <div>
            <Label>03 / The Objective</Label>
            <h2>Optimize profit, not tasks.</h2>
          </div>
          <p>
            Most agent benchmarks reward activity: tickets closed, steps
            completed, evals passed. Activity is easy to fake and expensive to
            fund. Margin is graded on the one metric businesses actually fail
            on.
          </p>
        </div>
        <div className="principle-grid">
          {PRINCIPLES.map(([n, title, desc]) => (
            <div className="principle" key={n}>
              <div>
                <span>{n}</span>
                <h3>{title}</h3>
              </div>
              <p>{desc}</p>
            </div>
          ))}
        </div>
      </section>

      {/* ============ SAFETY ============ */}
      <section className="section" id="safety">
        <div className="section-head">
          <div>
            <Label>04 / Safety</Label>
            <h2>Autonomous, not unaccountable.</h2>
          </div>
          <p>
            Autonomy without receipts is a liability. Every action Margin takes
            is bounded above, recorded below, and reversible by exactly one
            control.
          </p>
        </div>
        <div className="safety-grid">
          {SAFETY.map(([cls, title, desc]) => (
            <div className={cls === "halt" ? "safety-card halt" : "safety-card"} key={title}>
              <span>{cls === "halt" ? "//! emergency" : cls}</span>
              <h3>{title}</h3>
              <p>{desc}</p>
            </div>
          ))}
        </div>
      </section>

      {/* ============ EXPERIMENT TEASER ============ */}
      <section className="section" id="experiment">
        <div className="section-head">
          <div>
            <Label>05 / The Experiment</Label>
            <h2>Same treasury. Same inbox. One difference.</h2>
          </div>
          <p>
            A controlled A/B experiment: a bare LLM agent and Margin each get an
            identical testnet-USDC treasury and an identical inbox for one week.
            Results are published raw, from the ledger — when they exist.
          </p>
        </div>
        <div className="experiment">
          <table>
            <thead>
              <tr>
                <th>Arm</th>
                <th>Treasury</th>
                <th>Guardrails</th>
                <th>Realized P&amp;L</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>A — Bare agent</td>
                <td>10,000 USDC</td>
                <td>None</td>
                <td className="pending">pending — will be published from receipts</td>
              </tr>
              <tr>
                <td>B — Margin</td>
                <td>10,000 USDC</td>
                <td>Full authority stack</td>
                <td className="pending">pending — will be published from receipts</td>
              </tr>
            </tbody>
          </table>
          <div className="experiment-note">
            NO SPOILERS / numbers will come from sealed receipts, not estimates ·
            experiment runs during the hackathon review window
          </div>
        </div>
      </section>

      {/* ============ CTA ============ */}
      <section className="cta" id="cta">
        <Label>06 / See It Run</Label>
        <h2>Watch an agent that has to make money to keep spending.</h2>
        <p>
          Demo walkthrough of a full loop — from observation to sealed receipt —
          plus reviewer access to the live testnet deployment, its ledger, and
          the analytics dashboard.
        </p>
        <div className="cta-row">
          <a className="button" href="#">
            Watch the demo ▶
          </a>
          <a className="button ghost" href="#">
            Live reviewer link
          </a>
        </div>
      </section>
    </Page>
  );
}
