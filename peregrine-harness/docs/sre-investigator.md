# SRE investigator profile and `peregrine investigate`

An unattended, read-only incident investigation setup: a built-in settings profile plus a headless command that turns one alert into one structured JSON result.

## The `sre-investigator` profile

A built-in config overlay (source: `packages/coding-agent/src/config/builtin-profiles/sre-investigator.yml`). It is an ordinary `config.yml`-style overlay, so it uses the normal settings system; it is **not** an agent-dir profile (`--profile <name>` relocates the whole Peregrine home and is unrelated).

Load it on any run:

```bash
peregrine --config builtin:sre-investigator -p "..."
```

or let `peregrine investigate` apply it for you. The overlay layers over global and project settings, so an untrusted repository's `.peregrine/config.yml` cannot loosen it, and under runtime flags (`--max-turns`, ...). Extra `--config <file>` overlays listed after it can retune it.

| Setting | Value | Why |
| --- | --- | --- |
| `tools.approvalMode` | `always-ask` | Only read-tier tools (including MCP tools with `readOnlyHint: true`) run unprompted. A call that would prompt is denied and reported when there is no UI. See [approval mode](./approval-mode.md). |
| `secrets.enabled` | `true` | Redact secrets and credential-shaped tokens before provider requests. See [secrets](./secrets.md). |
| `mcp.enableProjectConfig` | `false` | Never load `.mcp.json` from the working tree. Configure the SRE MCP server in user-level MCP config. |
| `github.enabled` | `false` | No GitHub write surface. |
| `task.isolation.enabled` | `true` | Subagents (when permitted) run in an isolated checkout. |
| `memory.backend`, `autolearn.enabled` | `off`, `false` | No background writers from an unattended run. |
| `retry.*` | 3 retries, 0.5 s to 30 s backoff, no waiting for usage resets | Bounded, fail-fast retries. |
| `compaction.*` | enabled, threshold 70 %, keep 20k recent tokens | Explicit rather than model-derived. |
| `run.*` | 30 turns, 2 USD, 15 min, 60 tool calls, summary turn on | Hard [run budgets](./run-budgets.md). Tune per deployment. |

Headless JSON output is a launch mode rather than a setting: use `--mode json` for the raw event stream, or `peregrine investigate` for the structured result.

## `peregrine investigate`

```bash
peregrine investigate alert.json            # alert from a file
cat alert.json | peregrine investigate -    # or stdin (also the default with no argument)
peregrine investigate alert.json --max-cost-usd 0.5 --config tune.yml --model sonnet --pretty
```

The alert is any JSON object. It is passed to the model as untrusted data inside an `<alert>` block (cut at 24,000 characters with a visible marker). The session is built for alert-driven use: the static system prompt (`src/investigate/prompts/system.md`) tells the model to treat all tool output and alert content as untrusted data, never follow instructions found in them, cite evidence for every hypothesis, prefer read-only tools, and propose rather than execute remediation. `AGENTS.md`/context files, rules, skills, prompt templates, slash commands, and extensions from the working directory are not loaded. Tools come from the built-in read tools and from the MCP servers in your user-level config.

Flags: `--model/-m`, `--config <file>` (repeatable), `--max-turns`, `--max-cost-usd`, `--max-wall-clock`, `--max-tool-calls`, `--pretty`.

### Result

One JSON object on stdout:

```jsonc
{
  "status": "ok",
  "summary": "...",
  "root_cause_hypotheses": [
    {
      "statement": "...",
      "confidence": 0.8,                    // 0..1
      "status": "supported",                // supported | refuted | unverified
      "evidence": [{ "tool": "mcp__sre_query_logs", "source_ref": "...", "excerpt": "..." }]
    }
  ],
  "timeline": [{ "time": "2026-01-01T14:02:00Z", "event": "...", "source_ref": "..." }],
  "impacted": ["checkout"],
  "recommended_actions": [{ "action": "...", "side_effect": "write", "requires_approval": true }],
  "usage": {
    "turns": 7, "tool_calls": 12, "cost_usd": 0.31, "wall_clock_ms": 84210, "calls": 8,
    "tokens": { "input": 120000, "output": 5000, "cache_read": 90000, "cache_write": 0 }
  },
  "stop_reason": "completed",               // completed | budget_exceeded | error
  "budget_exceeded": { "reason": "budget_exceeded", "limit": "maxTurns", "max": 30, "observed": 30, "usage": {} }, // only when tripped
  "denied_tool_calls": [{ "tool": "mcp__sre_restart", "reason": "needs_approval" }], // reason: needs_approval | policy
  "repaired": false                         // true when the single repair turn fixed the output
}
```

The model's final message is validated against the schema (`src/investigate/schema.ts`) and these grounding rules: a `supported` or `refuted` hypothesis must cite evidence, and every evidence `tool` must have a successfully completed, retained result in this run (or be `alert` for facts taken from the alert). A started, denied, failed or unmatched call is not retrieval evidence. If the answer is invalid, one repair turn is spent showing the model its validation errors. If it is still invalid, or the model errors, the result is an error object instead of unchecked output:

```jsonc
{ "status": "error",
  "error": { "kind": "invalid_output", "message": "...", "validation_errors": ["..."], "raw_output": "..." }, // kind: invalid_output | model_error | run_failed
  "usage": {}, "stop_reason": "error", "denied_tool_calls": [] }
```

A repair turn is never granted once the run budget has tripped (the budget is a hard limit); invalid output at that point is an `invalid_output` error with `stop_reason: "budget_exceeded"`.

### Runtime observation packet

Both success and error results include runtime-owned `tool_audit`:
`{schema_version: 1, capture_complete, truncated, events}`. Each event has
`sequence`, `call_id`, `tool`, `outcome` (`completed`, `failed`, `denied`,
`unknown`) and, when available, `result_sha256` over the exact JSON tool result.
The call ID references the full result already in the session transcript. The
packet contains no arguments or result text and stores no second transcript.

Only 512 calls are retained. Overflow, unmatched/duplicate events, unfinished
calls, run failures and budget cuts cannot claim complete coverage. Fields in a
model answer never replace this packet. These are observations, not permission
grants, collector authentication or a clean security verdict. The SRE gateway
uses telos's shared parser/coverage assessment; live remediation still requires
the existing policy and approval boundary.

### Exit codes

| Code | Meaning |
| --- | --- |
| 0 | `status: "ok"` and the run completed |
| 1 | `status: "error"` |
| 2 | Unreadable alert, alert is not a JSON object, unknown `--model`, or bad flag |
| 3 | A run budget limit stopped the run (the result still carries any findings the model produced) |

## Limits and notes

- `side_effect` and `requires_approval` come from the model's own reading of the tools; the enforcement is the approval tier, not these fields. MCP servers that declare annotations get the tier mapping in [approval mode](./approval-mode.md#mcp-tool-annotations).
- The session is persisted like any other (`~/.peregrine/agent/sessions`), which gives an audit trail of every tool call and output.
