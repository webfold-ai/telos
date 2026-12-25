# Run budgets

Hard limits for unattended runs. Off by default: with every limit at `0`/unset, a run behaves exactly as before.

| Setting | Flag | Meaning |
| --- | --- | --- |
| `run.maxTurns` | `--max-turns <n>` | Model turns (assistant responses that were not errors or aborts). Provider retries of a failed request do not count. |
| `run.maxCostUsd` | `--max-cost-usd <usd>` | Accumulated cost, summed from each assistant message's `usage.cost.total`, plus the cost reported by finished `task` subagent runs. |
| `run.maxWallClockMs` | `--max-wall-clock <duration>` | Elapsed time since the run's first turn (`600`, `10m`, `1h`; the setting is in ms). |
| `run.maxToolCalls` | `--max-tool-calls <n>` | Tool calls executed. Calls beyond the cap inside a parallel batch are not run: they get an error result so the transcript stays well formed. |
| `run.graceTurn` | `--no-budget-summary` (turns it off) | Give the model one final tool-less turn when a limit trips (default on). |
| `run.graceWallClockMs` | | Extra wall-clock time the summary turn may take past `run.maxWallClockMs` (default 60000). |

Flags are runtime overrides of the settings, so they apply to interactive, print (`-p`, `--mode json`), RPC and ACP sessions alike and win over config files. Zero, negative, and non-numeric values mean "unset", never "trip immediately".

## Behaviour

- The loop checks the budget before every model call. When a limit is reached it first adds a short wrap-up notice and makes one more call with `toolChoice: none` so the model can summarise what it has; any tool call it still emits is not executed. The summary turn is not counted against the limit. Then the run ends. With `run.graceTurn: false` it ends immediately.
- Limits are checked between turns. A turn that is still running when the wall-clock cap plus `run.graceWallClockMs` passes is aborted mid-turn; the run is then reported as a budget stop, not as an error.
- Cost is checked after each turn, so a run can overshoot `run.maxCostUsd` by at most one turn's cost (plus the summary turn).
- A run that finishes by itself is never reported as exceeded, even if its last turn landed exactly on a limit.
- The budget belongs to the session and is cumulative for its lifetime (the wall clock starts at the first model call). It is not reset between prompts, so once tripped, later prompts in the same session stop immediately. Subagents do not get a budget of their own; their cost is charged to the parent's.
- `--max-time` is separate: a plain deadline that stops the run without a stop reason. Prefer `--max-wall-clock` for unattended runs.

## Reporting

- The terminal `agent_end` event carries `budgetExceeded` (also in `--mode json` output and over RPC): `{ reason: "budget_exceeded", limit, max, observed, usage: { turns, toolCalls, costUsd, wallClockMs } }`. `limit` is one of `maxTurns`, `maxCostUsd`, `maxWallClockMs`, `maxToolCalls`; `observed` is the value that reached `max`.
- Print mode writes `Run budget exceeded: maxTurns=30 reached (30); turns=... ` to stderr and exits with code **3** (the summary turn's answer is still printed). `1` stays reserved for errors.
- `peregrine investigate` reports it as `stop_reason: "budget_exceeded"` plus a `budget_exceeded` object, and exits 3.
- SDK users pass `runBudget: new RunBudget({ ... })` to `createAgentSession` (or `Agent`) and read `session.runBudget.exceeded` / `.usage()`.

## See also

- `/cost` and the `get_session_cost` RPC command report calls, tokens and cost per model role.
- [SRE investigator profile](./sre-investigator.md), which sets 30 turns, 2 USD, 15 minutes and 60 tool calls.
