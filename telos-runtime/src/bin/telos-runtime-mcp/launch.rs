use std::path::Path;
use std::time::Duration;

use telos_agent::eventlog::EventLog;
use telos_agent::types::EventKind;
use telos_runtime::budget::{Account, MicroUsd, RateCard};
use telos_runtime::fleet::{
    budgeted_launch, BudgetedLaunch, FleetState, LaunchError, LaunchGate, LaunchRequest,
    ReservationGrant, TaskState, TickOutcome,
};
use telos_runtime::fleet_ledger::{fold_ledger, Ledger};
use telos_runtime::opencode::{Deploy, OpenCodeRoute};
use serde_json::{json, Value};

use crate::options::Options;

/// What `intent_launch` is told the flags to reserve per launch, and the
/// accounting reference it prices a run at.
///
/// The card is **this file's own accounting reference, not a provider price
/// list**: it is what the reservation is computed from and what a settlement is
/// checked against, so two runs of the same task under the same card are
/// comparable. A real price list is a different fact and would be a different
/// flag; nothing here claims the numbers are what OpenCode was charged.
const LAUNCH_RATE: RateCard = RateCard {
    per_request: MicroUsd::new(1_000),
    per_ktok_in: MicroUsd::new(2_000),
    per_ktok_out: MicroUsd::new(10_000),
};

/// The default completion wait, and the ceiling on `--wait-ms`. The default is
/// under the ceiling so a caller who asks for the default gets a bound rather
/// than an open-ended read of another process.
const DEFAULT_WAIT_MS: u64 = 540_000;
const MAX_WAIT_MS: u64 = 570_000;

// ---------------------------------------------------------------------------
// `intent_launch` — the deploy
// ---------------------------------------------------------------------------

/// One `intent_launch` request, parsed against the catalog's closed set.
struct LaunchCall {
    task: String,
    prompt: String,
    owned_paths: Vec<String>,
    directory: Option<String>,
    agent: Option<String>,
    model: Option<(String, String)>,
    /// `session.create`'s `parentID`: the caller's own session, so the deployed
    /// agent is its child rather than a sibling.
    parent_session: Option<String>,
    wait: bool,
    wait_timeout_ms: u64,
}

/// The arguments `intent_launch` accepts. An argument outside this set is
/// refused, never ignored: this tool spends a reservation and reaches a
/// provider, and a caller that sent `agent_id` believing it was honoured would
/// get a run on the server's default agent with no indication of it.
const LAUNCH_ARGUMENTS: [&str; 10] = [
    "task",
    "prompt",
    "owned_paths",
    "directory",
    "agent",
    "model_provider",
    "model_id",
    "parent_session",
    "wait",
    "wait_timeout_ms",
];

impl LaunchCall {
    /// Parse the closed set. Every refusal names the argument and the shape.
    fn from_arguments(arguments: &Value, default_directory: &Path) -> Result<Self, String> {
        let Some(object) = arguments.as_object() else {
            return Err("intent_launch arguments must be a JSON object".to_string());
        };
        for key in object.keys() {
            if !LAUNCH_ARGUMENTS.contains(&key.as_str()) {
                return Err(format!(
                    "intent_launch does not take `{key}`; this tool deploys agents and does not \
                     ignore arguments it was sent (accepted: {})",
                    LAUNCH_ARGUMENTS.join(", ")
                ));
            }
        }
        let task = required_launch_string(arguments, "task")?;
        let prompt = required_launch_string(arguments, "prompt")?;

        let owned_paths = match object.get("owned_paths") {
            None | Some(Value::Null) => Vec::new(),
            Some(value) => {
                let rows = value.as_array().ok_or_else(|| {
                    format!("intent_launch `owned_paths` must be an array of strings, got {value}")
                })?;
                rows.iter()
                    .enumerate()
                    .map(|(index, row)| {
                        let text = row.as_str().ok_or_else(|| {
                            format!(
                                "intent_launch `owned_paths[{index}]` must be a string, got {row}"
                            )
                        })?;
                        if text.trim().is_empty() {
                            return Err(format!(
                                "intent_launch `owned_paths[{index}]` must not be empty"
                            ));
                        }
                        Ok(text.trim().to_string())
                    })
                    .collect::<Result<Vec<String>, String>>()?
            }
        };

        let directory = match optional_launch_string(arguments, "directory")? {
            Some(directory) => {
                if !Path::new(&directory).is_absolute() {
                    return Err(format!(
                        "intent_launch `directory` `{directory}` is not an absolute path: an \
                         agent's working directory resolved against a running server's directory \
                         is a different tree per caller"
                    ));
                }
                Some(directory)
            }
            None => Some(default_directory.display().to_string()),
        };

        let agent = optional_launch_string(arguments, "agent")?;
        let model_provider = optional_launch_string(arguments, "model_provider")?;
        let model_id = optional_launch_string(arguments, "model_id")?;
        let model = match (model_provider, model_id) {
            (Some(provider), Some(id)) => Some((provider, id)),
            (None, None) => None,
            (Some(_), None) => {
                return Err(
                    "intent_launch `model_provider` was given without `model_id`: \
                     `Model.Ref` requires both and one half is not a model"
                        .to_string(),
                )
            }
            (None, Some(_)) => {
                return Err(
                    "intent_launch `model_id` was given without `model_provider`: \
                     `Model.Ref` requires both and one half is not a model"
                        .to_string(),
                )
            }
        };
        let parent_session = match optional_launch_string(arguments, "parent_session")? {
            Some(parent) if !parent.starts_with("ses") => {
                return Err(format!(
                    "intent_launch `parent_session` `{parent}` is not a session id: \
                     `session.create`'s `parentID` is `^ses…`"
                ));
            }
            other => other,
        };
        let wait = match object.get("wait") {
            None | Some(Value::Null) => true,
            Some(value) => value
                .as_bool()
                .ok_or_else(|| format!("intent_launch `wait` must be a boolean, got {value}"))?,
        };
        let wait_timeout_ms = match object.get("wait_timeout_ms") {
            None | Some(Value::Null) => DEFAULT_WAIT_MS,
            Some(value) => {
                let millis = value.as_u64().ok_or_else(|| {
                    format!(
                        "intent_launch `wait_timeout_ms` must be a non-negative integer \
                         milliseconds, got {value}"
                    )
                })?;
                if millis == 0 || millis > MAX_WAIT_MS {
                    return Err(format!(
                        "intent_launch `wait_timeout_ms` {millis} is outside (0, {MAX_WAIT_MS}]: a \
                         completion wait with no bound is a read this tool does not authorise"
                    ));
                }
                millis
            }
        };
        Ok(Self {
            task,
            prompt,
            owned_paths,
            directory,
            agent,
            model,
            parent_session,
            wait,
            wait_timeout_ms,
        })
    }
}

fn required_launch_string(arguments: &Value, name: &str) -> Result<String, String> {
    let Some(value) = arguments.get(name) else {
        return Err(format!("intent_launch needs `{name}`"));
    };
    let Some(text) = value.as_str() else {
        return Err(format!(
            "intent_launch `{name}` must be a string, got {value}"
        ));
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(format!(
            "intent_launch `{name}` must not be empty: {}",
            if name == "prompt" {
                "a deployment with no text is a session with nothing to do"
            } else {
                "no task was named, so nothing can be reserved for it"
            }
        ));
    }
    Ok(trimmed.to_string())
}

fn optional_launch_string(arguments: &Value, name: &str) -> Result<Option<String>, String> {
    match arguments.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let text = value
                .as_str()
                .ok_or_else(|| format!("intent_launch `{name}` must be a string, got {value}"))?;
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(format!("intent_launch `{name}` must not be empty"));
            }
            Ok(Some(trimmed.to_string()))
        }
    }
}

/// `intent_launch` — deploy one agent request over the OpenCode session API and
/// observe it to completion.
///
/// **The reserve-before-launch ordering is the tick's, untouched.** This tool
/// does not implement a reservation: it runs one
/// [`tick_with_ledger`](telos_runtime::fleet::tick_with_ledger) with the OpenCode
/// route as its launch closure, so the committed order holds — the lease is
/// durable, the `fleet_task` request row is appended, and only then is the
/// provider reached; a refused launch releases the lease and records the cause.
/// What this tool adds is the admission *before* that: every refusal below is
/// taken against the state file and the budget account, so a malformed request
/// never reaches a provider and never leaves a lease behind.
///
/// **The budget is bound inside.** The closure this hands the tick is
/// `budgeted_launch(&mut BudgetedLaunch::new(..))`, so the reservation is taken
/// before the route and released if the grant does not bind the task. The grant
/// is **left outstanding**: settlement belongs to integration, which is a
/// separate act with its own receipt, so the answer reports the reservation id
/// and says so rather than pretending the run was integrated.
///
/// **A run still going at `wait_timeout_ms` is a success, not a refusal.** The
/// dispatch is durable and recorded; only the observation ran out, and the
/// answer says `outcome: null`, `waited: true`, `completed: false`. Turning an
/// unfinished run into an error would make a caller retry and double-spend a
/// reservation against a task that already holds a lease — which the next call
/// refuses by name.
///
/// **One call is one tick**, so it may also fill other free slots from the
/// eligible set, exactly as `telos-runtime fleet tick` does; `launched` names every
/// task that went. This is the one place this tool is not the shape of a
/// single-shot child-session tool, and it is the tick's semantics rather than a
/// second reservation path invented here.
///
/// **The agent is checked before anything is reserved.** `session.create`'s
/// `agent` is matched case-sensitively against an `agent.list` `id`, so a
/// display name (`Build` for `build`) is rejected by the server four
/// milliseconds into a run it cannot start, with 0 tokens, `reply: null` and no
/// error body in the API. One `GET /api/agent` is read before the ledger opens,
/// so that call becomes a refusal naming the agent and the ids the server holds.
///
/// Cost: one tick over the task population (the tick's own `O(tasks · (deps +
/// paths))`), plus one `agent.list` read when an `agent` is named, plus two
/// OpenCode round trips, plus one blocking wait bounded by `wait_timeout_ms`,
/// plus one status read and — when `wait` — one message read.
pub(crate) fn intent_launch(
    options: &Options,
    arguments: &Value,
) -> Result<(Value, String), String> {
    let default_directory = options
        .state
        .parent()
        .unwrap_or_else(|| Path::new("/"))
        .to_path_buf();
    let call = LaunchCall::from_arguments(arguments, &default_directory)?;

    // ── the admission, before any reservation and before any provider ────────
    let mut state = FleetState::load(&options.state)
        .map_err(|error| format!("fleet state {}: {error}", options.state.display()))?;
    let task = state.task(&call.task).cloned().ok_or_else(|| {
        format!(
            "intent_launch: no task `{}` in {}: {} task(s) approved; no task was named, so nothing can \
             be reserved for it",
            call.task,
            options.state.display(),
            state.tasks.len()
        )
    })?;
    if !task.approved {
        return Err(format!(
            "intent_launch: task `{}` is not approved (approved = false); an unapproved task is \
             not dispatched through this surface",
            call.task
        ));
    }
    // The reserve-before-launch guard, taken before the reservation: a task that
    // already holds a lease has a writer behind it, and reserving again would
    // pin its paths twice over.
    if task.state != TaskState::Pending || task.lease != 0 {
        return Err(format!(
            "intent_launch: task `{}` already holds a lease (state `{}`, generation {}); this \
             tool reserves before it deploys, so a leased task is refused here rather than \
             launched twice",
            call.task,
            task.state.as_str(),
            task.lease
        ));
    }
    if task.owned_paths.is_empty() {
        return Err(format!(
            "intent_launch: task `{}` owns no path in {}; there is nothing to confine a \
             deployment to",
            call.task,
            options.state.display()
        ));
    }
    // The tick reserves the task's own set, so a caller may narrow it and never
    // widen it: every path named must be one the task already owns.
    for path in &call.owned_paths {
        if !task
            .owned_paths
            .iter()
            .any(|owned| owned.as_os_str() == std::path::Path::new(path).as_os_str())
        {
            return Err(format!(
                "intent_launch: `{path}` is not a path task `{}` owns; it owns [{}]; every path named must \
                 be one the task already owns",
                call.task,
                task.owned_paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<String>>()
                    .join(", ")
            ));
        }
    }
    let directory = call
        .directory
        .clone()
        .unwrap_or_else(|| default_directory.display().to_string());
    // Checked here because the server does not: a session whose
    // `location.directory` is absent answers the prompt with a 500 and an empty
    // body, which names nothing.
    if !Path::new(&directory).is_dir() {
        return Err(format!(
            "intent_launch: `directory` `{directory}` does not exist; the agent's working \
             directory is `session.create`'s `location.directory` and a prompt for a session \
             whose directory is absent is refused by the server with an empty 500"
        ));
    }
    let Some(account_path) = options.account.clone() else {
        return Err(
            "intent_launch: no budget account; start this server with --account <absolute path>. \
             A deployment that spends without a reservation is the one path this tool does not \
             publish"
                .to_string(),
        );
    };
    if !account_path.exists() {
        return Err(format!(
            "intent_launch: budget account {} does not exist; this tool creates no account",
            account_path.display()
        ));
    }
    let mut account = Account::load(&account_path)
        .map_err(|error| format!("budget account {}: {error}", account_path.display()))?;

    // ── the route, and the one tick that deploys through it ──────────────────
    let client = OpenCodeRoute::from_env().map_err(|why| format!("intent_launch: {why}"))?;

    // ── the agent pre-flight: before the ledger, before any session ───────────
    //
    // Measured on opencode 2.0.22: `session.create` takes an `agent.list` **id**
    // and matches it case-sensitively, so `agent: "Build"` — the display name
    // this tool's own schema used to teach — failed in 4 ms with
    // `AgentNotFoundError`, 0 tokens, `reply: null` and **no error body anywhere
    // in the API**. The caller saw `outcome: "failed"` and nothing to act on.
    //
    // One `GET /api/agent` closes that: a name the server does not hold is
    // refused here, naming itself and the ids that are held. It is a read taken
    // **before** the ledger is opened and before the tick, so it reserves
    // nothing, appends nothing and creates no session — the reserve-before-launch
    // ordering below is untouched. With no `agent` named there is nothing to
    // check and no call is made.
    if let Some(agent) = call.agent.as_deref() {
        client
            .check_agent(agent, &directory)
            .map_err(|why| format!("intent_launch: {why}"))?;
    }

    let gate = LaunchGate::host(&options.launch_root);
    let mut log = open_or_create_ledger(&options.events)?;

    let prompt = call.prompt.clone();
    let directory_for_route = directory.clone();
    let agent = call.agent.clone();
    let model = call.model.clone();
    let parent = call.parent_session.clone();
    let task_id = call.task.clone();
    let wait = call.wait;
    let wait_timeout = Duration::from_millis(call.wait_timeout_ms);
    let mut deployment: Option<telos_runtime::opencode::Deployment> = None;
    let tick: TickOutcome;
    let rows_before = log.events().len();
    let rows_after;
    let grant_rows: Vec<Value>;
    {
        let mut route = |request: &LaunchRequest,
                         _grant: &ReservationGrant|
         -> Result<Option<String>, LaunchError> {
            if request.task != task_id {
                // The tick may fill other free slots from the eligible set. Only
                // the named task is deployed through this call's closure; another
                // task is refused here, and the tick records the refusal as that
                // task's blocker rather than dispatching an unrequested run.
                return Err(LaunchError::Unavailable(format!(
                    "intent_launch was asked for `{task_id}`; this tick also made `{0}` \
                     launchable and this call deploys no other task",
                    request.task
                )));
            }
            let deploy = Deploy {
                text: &prompt,
                directory: &directory_for_route,
                agent: agent.as_deref(),
                model: model
                    .as_ref()
                    .map(|(provider, id)| (provider.as_str(), id.as_str())),
                parent: parent.as_deref(),
                title: &request.task,
                wait,
                wait_timeout,
                read_reply: wait,
            };
            let observed = client.deploy(&deploy).map_err(LaunchError::Dispatch)?;
            let session = observed.session.clone();
            deployment = Some(observed);
            Ok(Some(session))
        };
        let mut binding = BudgetedLaunch::new(
            &mut account,
            options.allowance,
            Some(LAUNCH_RATE),
            &mut route,
        );
        let attempted = {
            let mut launch = budgeted_launch(&mut binding);
            let mut ledger = Ledger::new(&mut log);
            telos_runtime::fleet::tick_with_ledger(
                &mut state,
                &mut launch,
                Some(&gate),
                Some(&mut ledger),
            )
        };
        rows_after = log.events().len();
        // The grant is taken before the route and is **left outstanding**:
        // settlement belongs to integration, which is a separate act with its own
        // receipt. The answer reports the id and says it is unsettled rather than
        // pretending the run was integrated.
        grant_rows = binding
            .grants()
            .iter()
            .map(|grant| {
                json!({
                    "id": grant.id(),
                    "task": grant.task(),
                    "allowance_micro_usd": grant.allowance().get(),
                    "settled": false,
                })
            })
            .collect();
        tick = attempted.map_err(|error| format!("intent_launch: fleet tick: {error}"))?;
    }
    let observed = deployment.clone().unwrap_or_default();

    // ── what the tick decided, and this call's part in it ────────────────────
    let launched: Vec<&telos_runtime::fleet::Launched> = tick
        .launched
        .iter()
        .filter(|entry| entry.task == call.task)
        .collect();
    let Some(launched) = launched.first() else {
        let cause = tick
            .blockers
            .iter()
            .find(|blocker| blocker.task == call.task);
        let reason = match cause {
            Some(blocker) => blocker.line(),
            None => format!(
                "the tick filled {} of {} free slot(s) with another task, and recorded no \
                 blocker for `{}`",
                tick.launched.len(),
                tick.capacity,
                call.task
            ),
        };
        return Err(format!(
            "intent_launch: task `{}` was not launched: {reason}",
            call.task
        ));
    };

    let record = fold_ledger(log.events())
        .record(&call.task)
        .map(|record| (record.generation, record.taken, record.session.clone()));
    // Two statistics, kept apart because they answer two different questions.
    //
    // `*_appended` counts **this call's** slice, the same arithmetic
    // `intent_return` already reports (`receipt_rows_appended` +
    // `clock_anchor_rows_appended` = `rows_appended`): the tick writes exactly
    // one `fleet_task` request row, one `fleet_lease` taken row, and
    // `EventLog::append` writes the run's `clock_anchor` lazily on the first
    // append after an open (`eventlog.rs:151-162`), so a fresh process that
    // launched once appended three rows while appending one `fleet_task`.
    //
    // `*_rows_total` counts the **whole log**, so a caller that wants to know
    // how much the ledger holds is answered by that and not by the append
    // delta. Reporting one number under both names would let a reader assert
    // `rows_appended == fleet_task_rows` and be right only on a log that had
    // never been opened before.
    let appended = &log.events()[rows_before.min(rows_after)..];
    let appended_rows =
        |kind: fn(&EventKind) -> bool| appended.iter().filter(|event| kind(&event.kind)).count();
    let ledger_row_counts = |kind: fn(&EventKind) -> bool| {
        log.events()
            .iter()
            .filter(|event| kind(&event.kind))
            .count()
    };

    let value = json!({
        "task": call.task,
        "generation": launched.generation,
        // The correlation, named the way the caller of a child-session tool
        // needs it: this is the id to watch, to send a follow-up prompt to, and
        // to correlate with the receipt.
        "session": launched.session,
        "message": observed.message,
        "delivery": observed.delivery,
        "created": observed.created,
        // The completion. `waited` says the wait ran; `completed` says the run
        // finished inside its bound. They are different facts and the answer
        // keeps them apart.
        "waited": observed.waited,
        "waited_ms": observed.waited_ms,
        "outcome": observed.outcome,
        "idle": observed.idle,
        "completed": observed.outcome.is_some(),
        "tokens": observed.tokens.map(|tokens| json!({
            "input": tokens.input,
            "output": tokens.output,
            "reasoning": tokens.reasoning,
        })),
        "cost": observed.cost,
        "reply": observed.reply,
        "wait_timeout_ms": call.wait_timeout_ms,
        "directory": directory,
        "agent": call.agent,
        "model": call.model.as_ref().map(|(provider, id)| json!({
            "providerID": provider, "id": id,
        })),
        "parent_session": call.parent_session,
        "owned_paths": launched.paths.iter()
            .map(|path| path.display().to_string()).collect::<Vec<String>>(),
        "capacity": tick.capacity,
        "active": tick.active,
        // Every task this one tick deployed, so a caller that asked for one
        // agent can see the others rather than discover them later.
        "launched": tick.launched.iter().map(|entry| json!({
            "task": entry.task,
            "generation": entry.generation,
            "session": entry.session,
        })).collect::<Vec<Value>>(),
        "blockers": tick.blockers.iter().map(|blocker| json!({
            "task": blocker.task,
            "cause": blocker.cause.as_str(),
            "detail": blocker.detail,
        })).collect::<Vec<Value>>(),
        // The reservation: taken before the route, still outstanding because
        // settlement belongs to integration.
        "reservation": grant_rows,
        "account": account_path.display().to_string(),
        "state_path": options.state.display().to_string(),
        "events_path": options.events.display().to_string(),
        "rows_before": rows_before,
        "rows_after": rows_after,
        "rows_appended": rows_after.saturating_sub(rows_before),
        "fleet_task_rows_appended": appended_rows(|kind| matches!(kind, EventKind::FleetTask(_))),
        "fleet_lease_rows_appended": appended_rows(|kind| matches!(kind, EventKind::FleetLease(_))),
        "clock_anchor_rows_appended": appended_rows(|kind| matches!(kind, EventKind::ClockAnchor(_))),
        "fleet_task_rows_total": ledger_row_counts(|kind| matches!(kind, EventKind::FleetTask(_))),
        "fleet_receipt_rows_total": ledger_row_counts(|kind| matches!(kind, EventKind::FleetReceipt(_))),
        "ledger_record": record.map(|(generation, taken, session)| json!({
            "generation": generation,
            "taken": taken,
            "session": session,
        })),
        "state_file_written": true,
        "provider_reached": true,
        "budget_spent": false,
    });
    let text = format!(
        "intent_launch: task `{}` deployed into session {} (generation {}, {}).\n\
         completion: waited={} waited_ms={} outcome={} idle={} completed={}\n\
         {}",
        call.task,
        launched.session.as_deref().unwrap_or("none"),
        launched.generation,
        if observed.created {
            "created"
        } else {
            "reused"
        },
        observed.waited,
        observed.waited_ms,
        observed.outcome.as_deref().unwrap_or("none"),
        if let Some(idle) = observed.idle {
            idle.to_string()
        } else {
            "none".to_string()
        },
        observed.outcome.is_some(),
        if let Some(reply) = observed.reply.as_deref() {
            format!("reply: {}", preview_text(reply))
        } else {
            "reply: none".to_string()
        },
    );
    Ok((value, text))
}

/// One line of the agent's reply, truncated for a one-paragraph answer. The
/// full text is in `structuredContent.reply`.
fn preview_text(text: &str) -> String {
    const MAX: usize = 400;
    let mut out = String::new();
    for character in text.chars() {
        if out.chars().count() >= MAX {
            out.push('…');
            break;
        }
        out.push(character);
    }
    out.replace(['\n', '\r'], " ⏎ ")
}

/// Open the launch ledger for append, creating it only when absent — the rule
/// `telos-runtime fleet tick` and `telos-runtime fleet supervise` already apply
/// (`fleet_cmd.rs:open_ledger`), and the opposite of this file's read tools.
///
/// The asymmetry is deliberate and is the ledger's own: a read that used
/// `EventLog::create` would erase the record it is reading, so `intent_state`
/// opens and never creates. A launch is not a read — its request row must be
/// durable *before* the provider is reached, and a refusal that leaves no row
/// leaves no evidence that the refusal happened. A launch against an absent
/// ledger therefore creates the record it appends to, which is exactly the case
/// `intent_return` refuses and names.
fn open_or_create_ledger(path: &Path) -> Result<EventLog, String> {
    if path.exists() {
        EventLog::open(path).map_err(|error| format!("fleet ledger {}: {error}", path.display()))
    } else {
        EventLog::create(path).map_err(|error| format!("fleet ledger {}: {error}", path.display()))
    }
}
