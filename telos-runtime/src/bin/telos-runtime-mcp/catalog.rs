use serde_json::{json, Value};

/// The catalog: `intent_state`, then `intent_return`, then `intent_decide`.
/// Order is fixed so a harness that renders the list gets the read before the
/// write and the dial last. `intent_state` takes no required argument because
/// `FleetState::load` needs only the `--state` the process was started with;
/// `intent_return` requires `task` and `receipt` because a receipt row with
/// neither is not reconstructible; `intent_decide` requires the schema it is
/// asked to decide, because the service hardcodes no label. A name
/// is namespaced `intent_` so it can never collide with a harness's native tool,
/// the rule `telos_agent::tools::mcp` already applies to `server_tool` names.
pub(crate) fn catalog() -> Vec<Value> {
    vec![
        json!({
            "name": "intent_state",
            "description":
                "Read the fleet: the approved task population with each task's state, lease \
                 generation, approval, owned paths and receipt; the `[fleet]` caps; the cross-task \
                 invariants; the durable ledger's per-task records, open requests, blockers and \
                 malformed rows; and the live OpenCode sessions. Read-only — it writes neither the \
                 state file nor the ledger. Optional `task_id` narrows the task list to one task.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task_id": {
                        "type": "string",
                        "description": "Report one task only. A task id the state file does not \
                                        carry is a refusal, not an empty result."
                    }
                },
                "required": []
            }
        }),
        json!({
            "name": "intent_return",
            "description":
                "Record that a task returned, naming its receipt. Appends exactly one `fleet_receipt` \
                 row to the durable ledger, under the generation that ledger already records a \
                 `taken` `fleet_lease` for. Refused when the task has no taken row — a receipt for \
                 a run the ledger does not record would state that the run happened — and when the \
                 task's record already names a receipt. This is the only tool here that writes; it \
                 writes the ledger and nothing else, and never the state file.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": {
                        "type": "string",
                        "description": "The task id. Must carry a taken `fleet_lease` row in the \
                                        ledger already; an empty or unknown id is a refusal."
                    },
                    "receipt": {
                        "type": "string",
                        "description": "The receipt path the task returned. Stored verbatim and \
                                        non-empty; an empty string is a refusal, because the fold \
                                        rejects a receipt with no path and cannot reject a blank \
                                        one."
                    }
                },
                "required": ["task", "receipt"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "intent_decide",
            "description":
                "Decide: which of caller-supplied labels holds for each input. The schema is \
                 yours — the service hardcodes no label, task or vocabulary — and every request \
                 carries its own. `threshold` defaults to 0.5 (the service's own default, sent \
                 explicitly rather than inherited) and `mode` to `classify`, which measured over \
                 this path 3.2x cheaper than `extract` at n=1 and 9.5x at n=16 on a 960-char \
                 input, because `extract` decodes a span per token; ask for `extract` when you \
                 need offsets. DESCRIBE EVERY LABEL OR NONE: the model receives a described label \
                 only when every label carries a description, so one bare label discards them \
                 all, and the answer reports `bare_labels` and `all_described` so you can see \
                 which request you made. Measured on one scene: all-described `give 0.8081` \
                 answers, while all-bare and mixed score an identical `give 0.4802` and fall \
                 under the default threshold, so the schema and not the input decides the \
                 answer. Nothing clearing the threshold is a NORMAL answer and not an error: it \
                 returns `refused: true`, `best: null`, `matches: []`, isError false, and the \
                 text names the threshold that refused it — the service sends no score for a \
                 refused row and none is invented here. A failure to ask at all is an error \
                 carrying one named cause: `bad_arguments`, `threshold_out_of_range`, \
                 `mode_unknown`, `service_unreachable`, `service_error`, `response_malformed` or \
                 `response_too_large`. The service being down is `service_unreachable`, never a \
                 panic and never an empty success; `service_error` carries the service's own \
                 error code and detail verbatim (for example `invalid_schema` for a duplicate \
                 label). Scores are the checkpoint's output on one input, not calibrated \
                 probabilities, and every answer carries `calibration: unassessed`. Writes no file \
                 and no fleet record.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entities": {
                        "type": "array",
                        "description":
                            "The candidate labels, 1..64 items, each an object with a `label` \
                             (1..200 chars, unique) and an optional `description` (0..2000 chars). \
                             An omitted or empty description is NOT cosmetic: the model sees that \
                             label as a bare name, and it sees it that way unless EVERY label is \
                             described — measured, all-described `give 0.8081` against an \
                             identical `give 0.4802` for both the all-bare and the mixed schema, \
                             which falls under the default threshold. A bound the service \
                             enforces — a duplicate or over-long label, an empty array — comes \
                             back as its own named `invalid_schema`.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "label": { "type": "string" },
                                "description": { "type": "string" }
                            },
                            "required": ["label"]
                        }
                    },
                    "inputs": {
                        "type": "array",
                        "description":
                            "The texts to decide on, 1..64 items, each at most 32768 chars. \
                             `results[i]` answers `inputs[i]`, and a result that answers a \
                             different index than it occupies is refused rather than rendered.",
                        "items": { "type": "string" }
                    },
                    "threshold": {
                        "type": "number",
                        "minimum": 0,
                        "maximum": 1,
                        "description":
                            "The score a candidate must reach, in [0, 1]. Defaults to 0.5 and is \
                             always sent, so the answer reports the number in force. Outside the \
                             range is `threshold_out_of_range`, refused before any dial."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["classify", "extract"],
                        "description":
                            "`classify` (the default) picks one label for the whole input and \
                             returns `span: null`; `extract` returns spans with offsets. Anything \
                             else is `mode_unknown`."
                    }
                },
                "required": ["entities", "inputs"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "intent_launch",
            "description":
                "Deploy one agent request, the shape a harness's own child-session tool has: \
                 create an OpenCode session for an approved fleet task, prompt it with your text, \
                 answer the session id, and observe the run to completion. The transport is MCP in \
                 both directions — this tool calls OpenCode's session API over its authenticated \
                 HTTP, and you learn the result here — never a shell. Four calls, in order: \
                 `POST /api/session` (`session.create`) makes the child session, \
                 `POST /api/session/{id}/prompt` (`session.prompt`) admits your text, \
                 `POST /api/experimental/session/{id}/wait` \
                 (`experimental.session.wait`, 204 on idle) is the completion observation, and \
                 `GET /api/session/{id}` reads `outcome`. `session.prompt` alone is NOT \
                 completion: measured on opencode 2.0.22 it answered 200 in 2.9 ms while the run \
                 was still in flight, so `wait` is what makes this a deployment rather than a \
                 dispatch — `wait` defaults to true and answers `outcome`, `idle`, `tokens` and \
                 the agent's text. The launch goes through the fleet's own reserve-before-launch \
                 path: `BudgetedLaunch::call` reserves the monthly allowance, the tick reserves the \
                 lease and appends the request row before the provider is reached, and a refusal \
                 releases the lease. So the task must exist in the state file, be approved, hold no \
                 lease, and own every path you name, the directory must exist, and a budget \
                 account must be configured with `--account`; each of those is refused by name \
                 and none of them is discovered by launching first. One call runs one reconcile \
                 tick, which fills up to the tick's capacity from the eligible set — read \
                 `launched` for every task that went, not only yours. Writes the state file and \
                 the ledger, spends against the account, and reaches a provider; the other tools \
                 here do none of those.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": {
                        "type": "string",
                        "description": "The approved fleet task id to deploy. Must exist in the \
                                        state file, be approved, and hold no lease: a task that \
                                        already holds one is refused, because this tool reserves \
                                        before it reaches the provider and a second reservation \
                                        for a running task is not one."
                    },
                    "prompt": {
                        "type": "string",
                        "description": "The text sent to the child session (`session.prompt`'s \
                                        required `text`). Required and non-blank: a deployment with \
                                        no text is a session with nothing to do."
                    },
                    "owned_paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "The paths this run is to confine itself to. Every entry \
                                        must be one the task already owns in the state file; a \
                                        path outside that set is refused by name rather than \
                                        reserved. Omit to use the task's own set."
                    },
                    "directory": {
                        "type": "string",
                        "description": "The agent's working directory: the session's \
                                        `location.directory`. Absolute and must exist — the server \
                                        answers a prompt for a session whose directory is absent \
                                        with a 500 and an empty body, so this is checked here \
                                        instead. Defaults to the directory holding `--state`."
                    },
                    "agent": {
                        "type": "string",
                        "description": "The OpenCode agent for the session (`session.create`'s \
                                        `agent`). An `agent.list` **id**, lower-case and \
                                        case-sensitive: `build`, `general`, `explore`, `plan`, \
                                        `sol`, `space-bunny` on this server, and any other \
                                        agent registered in the session's directory. The \
                                        display name is not the id: `Build` and `General` are \
                                        refused by name, and `Build` is exactly what the \
                                        server rejects with no error body of its own. Omit for \
                                        the server's default."
                    },
                    "model_provider": {
                        "type": "string",
                        "description": "`Model.Ref.providerID`, with `model_id`. Sent only as a \
                                        pair; naming one without the other is refused."
                    },
                    "model_id": {
                        "type": "string",
                        "description": "`Model.Ref.id`, with `model_provider`."
                    },
                    "parent_session": {
                        "type": "string",
                        "description": "Your own session id (`session.create`'s `parentID`), so \
                                        the deployed agent is a child of it in OpenCode's session \
                                        tree rather than a sibling. Omit for a root session."
                    },
                    "wait": {
                        "type": "boolean",
                        "description": "Observe the run to completion before answering. Defaults \
                                        to true. `false` is fire-and-forget: the answer carries \
                                        the session id and no `outcome`, which is the shape \
                                        `session.prompt` gives on its own."
                    },
                    "wait_timeout_ms": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 570000,
                        "description": "How long the completion wait may block. Defaults to \
                                        540000. A run still going at the bound is answered with \
                                        `outcome: null` and `waited: true` — the dispatch happened \
                                        and is durable, so the launch is not a failure."
                    }
                },
                "required": ["task", "prompt"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "session_open",
            "description":
                "Open a session and hold a conversation with intent. THE LAYOUT IS `telos-runtime \
                 session`'s, so a session opened here and one opened with `telos-runtime session open` \
                 are the same session and either surface can drive it: `<work>/sessions/<id>/` \
                 holding `events.jsonl` (the W04 record, through the one append seam), \
                 `session.json` (the launch choices), `answers.jsonl` (operator verdicts, one \
                 bound to one `call_id`), `state.json` (the lifecycle) and `closed.json` (the \
                 marker `telos-runtime session close` writes). The answer's `session_id` is the LEAF id, \
                 `s-<epoch-seconds>-<pid>`; every other session_* tool takes that id plus `work` \
                 and resolves `<work>/sessions/<id>`. Omit `work` and it is this server's own \
                 working directory. THERE IS NO REGISTRY: every verb reads the record and re-opens \
                 it for as long as it writes, so a session opened over the CLI is readable here \
                 and a session opened here is readable there. ONE WRITER PER RECORD: the appends \
                 are serialised by a lock on the session's own directory, and a second writer is \
                 refused by name (`session_locked`, carrying the holding pid) rather than allowed \
                 to interleave into the digest chain. `session_closed` is the other concurrency \
                 refusal: `telos-runtime session close` ended the conversation. `agent` names a role \
                 and is resolved against the merged config layers — the same `resolve_role` \
                 `telos-runtime model switch` admits against — and a role outside the registry is \
                 refused, never fallen back; `deepseek/deepseek-chat` is the default this records \
                 when no role is named. `mode` is sovereign|guarded|plan, guarded by default. \
                 Writes the record and nothing else; the deployment authority is the \
                 controller-derived pair every production route installs, and configured MCP \
                 servers are bound before the first model call.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "The session's name, recorded verbatim on \
                                        `session_started`. Omit to record none; an omitted title \
                                        and an empty one are not the same, and this refuses an \
                                        empty string."
                    },
                    "agent": {
                        "type": "string",
                        "description": "The model ROLE to resolve against the merged config layers \
                                        (`.intent/config.toml`, then the local layer) for this \
                                        session's work directory. A role outside the registry is \
                                        refused by name, carrying the roles that exist."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["sovereign", "guarded", "plan"],
                        "description": "The approval mode this session's turns run under. Defaults \
                                        to `guarded`, the mode every unguarded invocation resolves \
                                        to. Anything else is `mode_unknown` by name."
                    },
                    "work": {
                        "type": "string",
                        "description": "The session's working directory: `<work>/sessions/<id>/` \
                                        is created under it, and the agent's tool paths resolve \
                                        under it. Absolute, and created if absent — a directory \
                                        resolved against a running server's own directory is a \
                                        different tree per caller. Defaults to this server's \
                                        working directory."
                    }
                },
                "required": [],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "session_send",
            "description":
                "Send one turn to a session and answer what it settled. The turn is the existing \
                 loop, not a second one: a write-ahead claim, then `run_session_with_prior_turns` \
                 over the record RE-OPENED FOR APPEND — the same seam `telos-runtime agent -c` takes — with \
                 the record's earlier turns projected into the model's context. ANY session answers \
                 here, one opened over the CLI as much as one opened over MCP: there is no \
                 in-memory channel and no registry on this surface, so a session has more than one \
                 possible writer. It therefore takes the record's write lock for the turn and is \
                 refused by name (`session_locked`, carrying the holding pid) while another writer \
                 holds it, and it refuses a session `telos-runtime session close` has closed \
                 (`session_closed`). `until` is what you wait under: `settle` (the default) drives \
                 the turn and, if it stops at an unanswered cut-in, submits whatever verdict is \
                 already in answers.jsonl and drives again — but it does NOT poll for one, because \
                 this server is long-lived and a poll would refuse every other tool; `approval` \
                 returns as soon as the turn stops at a decision. So the approval-driven shape is: \
                 send, read `awaiting_approval` and its `pending_call` off the answer, \
                 `session_answer` that `call_id`, send again. The wait is bounded at 120000 ms and \
                 the loop runs under that deadline, so the bound is the loop's own and shows in the \
                 record as the `censored` row it writes. A TURN THAT HAS NOT SETTLED IS ANSWERED \
                 `running` WITH THE CURSOR AND `isError: false`, never an error: the claim is \
                 durable and `session_events` reads the rest, so the dispatch happened whether or \
                 not it finished. `state` is `idle`, `running` or `awaiting_approval` and is read \
                 from the record the turn wrote, not guessed. The provider is the session's \
                 recorded model through the same credential resolver `telos-runtime agent` uses — or the \
                 recorded mock fixture the descriptor names, so a session opened with `telos-runtime \
                 session open --mock` drives its recorded turns here; a model the credentials \
                 cannot reach is a refusal by name, never a run against nothing. This spends \
                 against whatever account the recorded model bills and reaches that provider.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "The LEAF id `session_open` answered (`s-<secs>-<pid>`), or \
                                        the id `telos-runtime session open` printed. Resolved as \
                                        `<work>/sessions/<session_id>`."
                    },
                    "work": {
                        "type": "string",
                        "description": "The session's working directory, holding the `sessions/` \
                                        directory. Absolute. Defaults to this server's working \
                                        directory, which is only the right answer when the server \
                                        was started in the session's own work tree."
                    },
                    "text": {
                        "type": "string",
                        "description": "The turn's text. Required and non-blank: a turn with no \
                                        text is a session with nothing to do."
                    },
                    "input_id": {
                        "type": "string",
                        "description": "Stable operation identity. For a managed session it must already be admitted to its native journal; a local session may supply a new id. Acknowledged input replays a receipt without another provider call. Keyed inputs stop at approval."
                    },
                    "until": {
                        "type": "string",
                        "enum": ["settle", "approval"],
                        "description": "What to wait under. `settle` (the default) drives the turn \
                                        to its end under the 120000 ms bound, submitting a \
                                        recorded answer at each decision it stops at; `approval` \
                                        answers as soon as the turn stops at one. Anything else is \
                                        refused by name — the bound is named, never guessed."
                    }
                },
                "required": ["session_id", "text"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "session_events",
            "description":
                "Read a session's events after a cursor, and the cursor to resume from. `after` is \
                 EXCLUSIVE and never repeats itself: `after: N` answers index `N+1` onward, so \
                 feeding the returned `event_cursor` back reads every event exactly once. This is \
                 the same cursor convention `telos-runtime session events --after` uses, so one cursor \
                 serves both surfaces. `after` past the record's end answers an empty list at the \
                 record's own last index; omit it for the whole record. The rows are the record's \
                 own JSON, byte-identical to the events.jsonl lines they mirror. BOUNDED OUTPUT: at \
                 most 65536 bytes of rows per call. The walk stops at the last WHOLE row that fits \
                 — a partial row is never rendered — and answers `truncated: true` with the cursor \
                 to resume from and the bound in force, so a long record cannot become an \
                 unbounded answer and no row is ever split across two calls. Read-only: it opens \
                 the record and appends nothing, and it answers for any session on disk, whichever \
                 surface is driving it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "The LEAF id `session_open` answered (`s-<secs>-<pid>`), or \
                                        the id `telos-runtime session open` printed. Resolved as \
                                        `<work>/sessions/<session_id>`."
                    },
                    "work": {
                        "type": "string",
                        "description": "The session's working directory, holding the `sessions/` \
                                        directory. Absolute. Defaults to this server's working \
                                        directory."
                    },
                    "after": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "Return only the events AFTER this event index. Exclusive: \
                                        `after: N` never returns event N again. Omit for the whole \
                                        record."
                    }
                },
                "required": ["session_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "session_answer",
            "description":
                "Resolve a guard question a session's record is holding, bound to the exact \
                 `call_id` it was given for. THE BINDING IS THE POINT: the verdict is appended to \
                 the session's own answers.jsonl against that one `call_id` — the row \
                 `telos-runtime session answer` writes, in the shape `telos-runtime session send --until settle` \
                 reads — and the next `session_send` submits it to the channel it re-opens, where \
                 the seam refuses it with the mismatch named if any other call reaches the ask \
                 first. An allow typed against one recorded call cannot be spent on another. \
                 `window` puts a standing grant in force instead of a one-call allow, and the \
                 window's target is the asked call's own cut-in, so a grant cannot be aimed \
                 elsewhere. `reason` is the model-visible denial text on `deny`. FOUR NAMED \
                 REFUSALS, each a typed tool error and never a silent no-op: `unknown_session` (no \
                 verified record naming that id under `<work>/sessions/`), `no_pending_request` \
                 (the record asked no call), `call_mismatch` (the named `call_id` is not the call \
                 this session asked, and the refusal names both), and `already_settled` (that call \
                 is settled in the record — a second answer to a settled question is not a second \
                 decision). `session_closed` and `session_locked` are the sixth and seventh: a \
                 closed session takes no answer, and neither does a record another writer holds. \
                 `resolved: true` means exactly this — the named call is the one asked, it is not \
                 settled, and the verdict is bound to that `call_id` on this session's \
                 answers.jsonl. NOTE THE SEQUENCE: a guarded call asks and takes its answer in one \
                 step, so a verdict written here is consumed by the NEXT `session_send`, when that \
                 same call is asked again; consuming it MID-turn is W47/T3's durable suspension, \
                 and `session_status` is what tells this surface a decision is owed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "The LEAF id `session_open` answered (`s-<secs>-<pid>`), or \
                                        the id `telos-runtime session open` printed. Resolved as \
                                        `<work>/sessions/<session_id>`."
                    },
                    "work": {
                        "type": "string",
                        "description": "The session's working directory, holding the `sessions/` \
                                        directory. Absolute. Defaults to this server's working \
                                        directory."
                    },
                    "call_id": {
                        "type": "string",
                        "description": "The `call_id` this answer resolves — the id the record's \
                                        `tool_call_requested` row carries, and the one \
                                        `session_status` reports as `pending_call.call_id`. Required \
                                        and non-blank: an answer naming no call resolves nothing. A \
                                        call that is not the one asked is refused `call_mismatch`."
                    },
                    "decision": {
                        "type": "string",
                        "enum": ["allow", "deny"],
                        "description": "`allow` runs the call (for this call, or for a `window`); \
                                        `deny` refuses it and `reason` is the text the model sees. \
                                        Anything else is refused by name: a decision this build \
                                        cannot read authorises nothing."
                    },
                    "window": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "With `decision: \"allow\"`, put a standing grant in force \
                                        for this many turns, covering the asked call's own cut-in \
                                        from this turn. Omit for an allow that covers this call \
                                        alone. A window of zero turns is not a grant and is \
                                        refused."
                    },
                    "reason": {
                        "type": "string",
                        "description": "The refusal text on `decision: \"deny\"` — what the model \
                                        is told and what the record carries. Omit for the \
                                        default naming the refused action."
                    }
                },
                "required": ["session_id", "call_id", "decision"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "session_status",
            "description":
                "Where a session stands: `closed`, `idle`, `running` or `awaiting_approval`, with \
                 the session's model, mode, turn count, event count, cursor and spend. The state is \
                 the strongest of the three the layout supports: `closed` when closed.json says \
                 `telos-runtime session close` ran; `awaiting_approval` when the record's own \
                 `tool_call_requested` is unsettled (T1's `pending_call`, so it means a decision is \
                 genuinely owed, not that no channel was consulted); then state.json's own row, \
                 which the last writer on EITHER surface wrote; then the record's fold — `running` \
                 exactly while a turn is open and no `session_finished` follows. `record_state` and \
                 `recorded_state` are the two it did not choose, so you can see which said what. \
                 Spend is summed over the record's `response` rows that carry a cost, in exact \
                 micro-USD (string arithmetic, not a float); a row with no cost is counted in \
                 `uncosted_responses` rather than priced at zero. Read-only: it appends nothing, \
                 and it answers for any session on disk, whichever surface is driving it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "session_id": {
                        "type": "string",
                        "description": "The LEAF id `session_open` answered (`s-<secs>-<pid>`), or \
                                        the id `telos-runtime session open` printed. Resolved as \
                                        `<work>/sessions/<session_id>`. A session id with no \
                                        verified record behind it is `unknown_session`, not an \
                                        idle session."
                    },
                    "work": {
                        "type": "string",
                        "description": "The session's working directory, holding the `sessions/` \
                                        directory. Absolute. Defaults to this server's working \
                                        directory."
                    }
                },
                "required": ["session_id"],
                "additionalProperties": false
            }
        }),
    ]
}

pub(crate) const INSTRUCTIONS: &str = "\
Intent exposes its fleet supervisor here, and a conversation surface over it. The fleet tools: \
intent_state, the read (the approved task population, the [fleet] caps, the cross-task \
invariants, the durable ledger and the live OpenCode sessions); intent_return, which appends \
exactly one fleet_receipt row naming a returned task's receipt; intent_decide, which asks the \
local decision service which of your own labels holds for each input; and intent_launch, which \
deploys one approved fleet task over OpenCode's own session API.\n\
\n\
The conversation tools: session_open, session_send, session_events, session_answer and \
session_status. They share `telos-runtime session`'s layout, so a session opened here and one opened with \
`telos-runtime session open` are the same session and either surface can drive it: <work>/sessions/<id>/ \
holding events.jsonl (the record), session.json (the launch choices), answers.jsonl (operator \
verdicts, one bound to one call_id), state.json (the lifecycle) and closed.json (the marker \
`telos-runtime session close` writes). session_open takes `work` and answers the LEAF id \
`s-<epoch-seconds>-<pid>`; every other session tool takes that id plus `work` and resolves \
<work>/sessions/<id>, and `work` defaults to this server's working directory. There is no registry \
and no in-memory channel: every verb reads the record and re-opens it while it writes. One writer \
per record — the appends are serialised by a lock on the session's own directory, and a second \
writer is refused by name (session_locked) rather than allowed to interleave into the digest chain; \
a closed session is refused session_closed. Read the record incrementally with session_events: \
`after` is EXCLUSIVE, so feeding the returned event_cursor back never repeats an event, and each \
call is bounded at 64 KiB of rows with truncated=true and a resume cursor when the record is \
longer.\n\
\n\
session_send drives the real agent loop under a 120 s bound; a turn still going is answered \
`running` with its cursor and isError false, never an error. It does not poll for an operator: the \
approval-driven shape is send, read awaiting_approval and its pending_call off the answer, \
session_answer that call_id, send again. session_answer binds an allow or a grant to the exact \
call_id it was given, appended to that session's answers.jsonl: a call that is not the one asked is \
refused call_mismatch, one already settled is refused already_settled, and a record that asked \
nothing is refused no_pending_request. Read session_status for the state (closed, idle, running or \
awaiting_approval) with the model and the spend.\n\
\n\
intent_run and intent_integrate are not exposed yet and will answer as unknown tools. They are \
being built to route through the fleet's own reserve-require-launch path (BudgetedLaunch::call) \
and the ledger, so that no caller of this surface can spend budget, reach a provider, or settle a \
receipt outside the supervisor's record.\n\
\n\
intent_return is not idempotent by itself: the ledger has no dedup on these rows, so a second \
return for the same task is refused by the rule that the task's record already names a receipt, \
not by a dedup key. Report a return once.\n\
\n\
intent_decide reaches no provider, spends no budget, and writes no fleet record. Its two defaults \
are threshold 0.5 and mode classify. Describe every label or none: one bare label makes the model \
score the whole schema bare, and the score can then fall under the default threshold — read \
bare_labels and all_described before comparing two answers. A result nothing cleared the threshold \
is refused=true, best=null, isError false — a normal answer, not a failure. A score is not a \
calibrated probability, and every answer says so.\n\
\n\
THE FLEET TOOLS CANNOT APPROVE. intent_state, intent_return, intent_decide and intent_launch \
carry no operator and accept no approval answer, so a task you read there is a task you may ask a \
human about, not one you may dispatch. The one surface here that answers an operator is \
session_answer, and it answers only for one recorded call_id, bound in that session's \
answers.jsonl. A verdict written here is consumed by the next session_send; consuming it mid-turn \
is not this build's claim to make.";
