# Operations surface spec — superseded

**This spec has been superseded by `margin/docs/ASSURANCE-PRODUCT-THESIS.md` in `webfold-ai/telos`** (margin moved there on 2026-11-26; the old standalone margin repository is retired).

The earlier version of this document (2026-09-30) framed the work
as a *unification of 11 input surfaces onto a Peregrine substrate*.
The current framing — anchored by Clay's research inputs (AU
agent-payment rails; MCP notifications; Formance CE + Hyperswitch +
Meteroid + Rust wallet) — is **margin as the headline product, the
assurance thesis, and the event-first / MCP-at-edge notification
layer**. The unified surface remains, but it's the *delivery vehicle*
for margin's assurance loop, not the headline product itself.

The full spec lives at **`margin/docs/ASSURANCE-PRODUCT-THESIS.md` in `webfold-ai/telos`**
(346 lines, pushed at commit `8734ff1` on
`yokoszn/agent-observability-stack` in the former margin repo; the document is on margin's `main`, now `margin/` in telos). It covers:

1. **The assurance loop** — the operating loop (`DISCOVER → …
REINVEST`) extended with a *verified, reconciled, attributable* answer
to "is my company solvent right now?" on every `WorkOrder`
transition.
2. **Margin's position in the Peregrine stack** — margin is the headline
product; intent is the research mode; telos is the policy substrate;
biota + appfold + sangdb + wirefold + apeiron + bedrock are the
backend substrate (Rust work is "drivial" because they already
carry it); autonoma-gui + peregrine-coding-agent are the human
front-ends.
3. **The 5 product surfaces** — CLI + evidence dashboard + Mattermost
bot (shipping today) + MCP server + Cezar-themed unified web UI.
4. **The notifications pattern** — events at the centre
(`conduit::event`); MCP / Slack / email / webhook at the edge (per
the user's MCP research, MCP `subscriptions/listen` is the right
transport for AI-agent notifications; the host decides what to do).
5. **The treasury substrate** — Formance + Hyperswitch + Meteroid +
Rust-wallet as the *software control plane* of a fintech, with the
*architectural test* from the user's notes (reconcile customer
liabilities + partner liabilities + unsettled exposure vs. actual
cash + processor receivables, by legal entity + rail + currency,
**continuously**, halts the loop on delta).
6. **The AU agent-payment rails** — Phase 5+, not this quarter.
Airwallex Issuing (own-funded) + the 6-state machine (SHOPPING →
AWAITING_APPROVAL → QUIESCING → PAYMENT → VERIFYING → RESUMED) +
Kasm + OpenBao + Screenpipe kill-switch + telos gating.
7. **The 8 things to ship this quarter** — all wiring + policy +
state machine + integration, no new Rust primitives.
8. **The product narrative** — *Margin is the assurance thesis: a
CFO-grade AI operator for an AI-native company, on a sovereign Rust
stack, behind a policy gate, with every event durable and every
state transition subscribable.*

**This repository** (`peregrine-coding-agent`) still owns the
ecosystem-level docs:
- the ecosystem inventory (removed from this repository) — the 94-repo Webfold substrate inventory
- `PEREGRINE-AUDIT.md` (in webfold-ai/peregrine-agent, `docs/`) — the omp.sh fork audit
- `SYNTHESIS-SWOT.md` — syndesi vs oh-my-pi vs peregrine-coding-agent
- `META-IMPROVEMENT-CONDITIONS.md` — the 12 + 3 meta-improvements + the
  7 gates to 0→1
- `RESEARCH-AGENT-TECHNIQUES.md` — the 12 standard categories from the
  SakanaAI / AgentLaboratory / MLR-Copilot landscape + the 9 benchmarks

The product-thesis doc lives in **`margin/` in telos** because margin is the
headline product.
