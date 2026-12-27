//! Standalone adapter for the same native API. This is NOT a managed-service
//! authentication boundary: its caller owns the state directory and root.
use serde::Deserialize;
use std::io::Read;
use std::path::PathBuf;
use telos_harness::workspace::*;
#[derive(Deserialize)]
struct Request {
    state_dir: PathBuf,
    scope: Scope,
    actor: Actor,
    root: Option<PathBuf>,
    #[serde(flatten)]
    command: Command,
}
#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
enum Command {
    #[cfg(feature = "plan-graph")]
    TaskGraph {
        op: plan_graph::PlanCommand,
    },
    #[cfg(feature = "plan-graph")]
    ExportTemplate,
    #[cfg(feature = "plan-graph")]
    Promotion {
        op: plan_graph::promotion::PromotionCommand,
    },
    Index {
        path: String,
    },
    Plan {
        writes: Vec<String>,
        reads: Vec<String>,
    },
    Claim {
        writes: Vec<String>,
        reads: Vec<String>,
        ttl: i64,
        #[serde(default)]
        request_id: Option<String>,
    },
    Heartbeat {
        ticket: u64,
        ttl: i64,
    },
    Release {
        ticket: u64,
    },
    Status,
    RecoverEdit,
    Watch {
        after: u64,
    },
    Gc,
    Read {
        ticket: u64,
        symbol: String,
    },
    Edit {
        ticket: u64,
        path: String,
        old: String,
        new: String,
    },
}
fn run() -> std::result::Result<serde_json::Value, Box<dyn std::error::Error>> {
    let mut input = String::new();
    std::io::stdin()
        .take(4 * 1024 * 1024 + 1)
        .read_to_string(&mut input)?;
    if input.len() > 4 * 1024 * 1024 {
        return Err("request exceeds 4MiB".into());
    }
    let r: Request = serde_json::from_str(&input)?;
    let root = || {
        r.root
            .as_deref()
            .ok_or("workspace root required for filesystem operations")
    };
    let c = Coordinator::new(r.state_dir, r.scope)?;
    let now = telos_harness::store::now_unix();
    let value = match r.command {
        #[cfg(feature = "plan-graph")]
        Command::TaskGraph { op } => {
            // The local store owner can report checks. Managed services must grant this separately.
            let authority = if matches!(op, plan_graph::PlanCommand::SubmitReview { .. }) {
                plan_graph::PlanAuthority::Editor
            } else {
                plan_graph::PlanAuthority::Agent
            };
            serde_json::to_value(c.plan_tasks_with_authority(&r.actor, op, authority)?)?
        }
        #[cfg(feature = "plan-graph")]
        Command::ExportTemplate => serde_json::to_value(c.export_plan_template(&r.actor)?)?,
        #[cfg(feature = "plan-graph")]
        Command::Promotion { op } => {
            // This local adapter is invoked by the owner of the state directory.
            c.promote_workflow(&r.actor, op, plan_graph::PlanAuthority::Editor)?
        }
        Command::Index { path } => serde_json::to_value(c.index_rust(root()?, &path, now)?)?,
        Command::Plan { writes, reads } => serde_json::to_value(c.plan(&writes, &reads, now)?)?,
        Command::Claim {
            writes,
            reads,
            ttl,
            request_id,
        } => serde_json::to_value(c.claim_with_request(
            r.actor,
            &writes,
            &reads,
            ttl,
            request_id.as_deref(),
            now,
        )?)?,
        Command::Heartbeat { ticket, ttl } => {
            serde_json::to_value(c.heartbeat(&r.actor, ticket, ttl, now)?)?
        }
        Command::Release { ticket } => {
            c.release(&r.actor, ticket, now)?;
            serde_json::json!({"released":ticket})
        }
        Command::Status | Command::Gc => serde_json::to_value(c.gc(now)?)?,
        Command::RecoverEdit => {
            c.recover_edit(root()?, now)?;
            serde_json::json!({"recovered":true})
        }
        Command::Watch { after } => serde_json::to_value(c.watch(after, now)?)?,
        Command::Read { ticket, symbol } => {
            serde_json::to_value(c.read(&r.actor, ticket, root()?, &symbol, now)?)?
        }
        Command::Edit {
            ticket,
            path,
            old,
            new,
        } => {
            serde_json::json!({"digest":c.edit(&r.actor, ticket, root()?, &path, &old, &new, now)?})
        }
    };
    Ok(value)
}
fn main() {
    match run() {
        Ok(result) => println!("{}", serde_json::json!({"ok":true,"result":result})),
        Err(e) => {
            println!("{}", serde_json::json!({"ok":false,"error":e.to_string()}));
            std::process::exit(2);
        }
    }
}
