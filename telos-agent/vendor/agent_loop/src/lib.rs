//! agent-loop — the reusable core of a Rust agent's decision-and-execution loop.
//!
//! Extracted 2026-09-21 from `github.com/Ptyktos/syndesi` (see
//! `github.com/Ptyktos/conduit`'s `TIM-SPEC.md`, Part 4.6 T9) — the real,
//! production Rust agent loop this ecosystem runs day to day, not the
//! bare-metal ELF experiment this repo used to be (see `legacy/`, kept for
//! history, superseded, zero live dependents).
//!
//! ## What "the loop" actually is, per the T9 investigation
//!
//! Three genuinely separable pieces were found inside syndesi's monolith:
//!
//! 1. **Action vocabulary + native execution** (`action` module) — the
//!    `CodeAction` enum (`Read`/`Write`/`Edit`/`Glob`/`Grep`/`Bash`/`Think`),
//!    its `ActionResult`, and `ToolRunner`, which actually touches the
//!    filesystem/shell. This had **zero** coupling to syndesi's TUI `State`,
//!    gate, or guardrail machinery already — it moved close to verbatim.
//! 2. **Turn/scheduling planning** (`turn` module) — `plan_turn`'s pure
//!    decision function (repairs > monitors > queue, gated by whether the
//!    caller's budget/quota policy currently admits new work), genuinely
//!    made pure here (the original read repairs/monitors/queue via I/O
//!    internally, despite its own doc comment claiming otherwise — see
//!    `turn::TurnInputs`).
//! 3. **Policy-gate + tool-batch dispatch orchestration** (`gate` and
//!    `tool_loop` modules) — the exact sequencing syndesi's
//!    `execute_action_ext`/`gate_and_guardrail_check`/`run_tool_batch`/
//!    `PendingToolLoop` ran, generalized over two seams: `gate::PolicyGate`
//!    (syndesi's `Gate`+`Guardrail`+Telos stack implements it; a `telos`-
//!    native host or a test double can implement it instead) and
//!    `tool_loop::ToolLoopHost` (syndesi's TUI `State` implements it via a
//!    small adapter; anything else driving a tool-call batch can too).
//!
//! ## What deliberately did NOT move here
//!
//! MCP wire-protocol/upstream-federation mechanics (stdio JSON-RPC framing,
//! catalog building) are **already** extracted — into `conduit`
//! (`client.rs`/`federation.rs`), not here, and syndesi already depends on
//! conduit for that. `dispatch::McpDispatch` in this crate is the *contract*
//! a federation backend satisfies (matching `conduit::federation::call_federated`'s
//! shape almost exactly) so a caller's action-dispatch loop can reach either
//! a native `CodeAction` or a federated MCP tool through one seam — but this
//! pass does **not** rewire syndesi's `mcp.rs::call_tool_inner` through it;
//! that function is syndesi's own native-tool-serving switchboard (session
//! context, memory routes, company/fleet/artifact tools — dozens of
//! syndesi-specific concepts), not "the loop." See `dispatch` module docs
//! and `conduit`'s `TIM-SPEC.md` T9 addendum for the honest account of
//! what's wired vs. what's a documented seam for a follow-up task.

pub mod action;
pub mod dispatch;
pub mod gate;
pub mod tool_loop;
pub mod turn;
