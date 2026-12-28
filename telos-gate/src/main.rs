//! `telos-gate`: the HTTP decision service behind `sre-core`'s `TelosHttpGate` and conduit's
//! tool gate. See `telos-gate-core` for the wire format, auth, limits and the durable log; this
//! file only adapts the policy engine and the receipt type to its `Decider` trait.
//!
//! STATUS: written but NOT built in the environment it was written in (telos-policy's git
//! dependencies were unreachable there). Everything it depends on that can be tested without
//! them is in `telos-gate-core` and is tested.

use std::collections::HashMap;
use std::net::TcpListener;
use std::process::ExitCode;
use std::sync::Arc;

use serde_json::{json, Value};
use telos_gate_core::cli::{parse_args, USAGE};
use telos_gate_core::http::{start, Limits};
use telos_gate_core::receipt_log::FileReceiptLog;
use telos_gate_core::service::{Decider, EngineDecision, GateService};
use telos_gate_core::wire::{side_effect_tags, GateRequest};
use telos_policy::{
    ActionProposal, AgentContext, Capability, Dec, PolicyEngine, DEFAULT_PERMIT_CEDAR,
    UNLIMITED_JDM,
};
use telos_receipt::{
    canonical_hash_of, content_address, CedarDecisionView, DecisionReceipt, Forecast, ToolInvoked,
};
use uuid::Uuid;

struct TelosDecider {
    engine: PolicyEngine,
    runtime: tokio::runtime::Runtime,
    tenant: String,
}

impl Decider for TelosDecider {
    fn decide(&self, req: &GateRequest) -> Result<EngineDecision, String> {
        // Same capability naming as conduit's tool gate (`mcp.tool.<name>`), so one Cedar bundle
        // governs both gates; the tags are the vocabulary telos' own capabilities use.
        let mut proposal = ActionProposal::zero_cost("sre.gate");
        proposal.capability = Capability {
            name: format!("mcp.tool.{}", req.tool),
            side_effects: side_effect_tags(&req.side_effect)
                .into_iter()
                .map(str::to_string)
                .collect(),
            max_unit_cost: Dec::ZERO,
        };
        let ctx = AgentContext::no_budget(self.tenant.clone());
        let d = self
            .runtime
            .block_on(self.engine.authorize(&ctx, &proposal));
        Ok(EngineDecision {
            allowed: d.allowed,
            reason: d.reason.clone(),
            layer: d.layer.map(|l| l.as_str().to_string()),
            policy_versions: d
                .policy_versions
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
    }

    fn receipt(
        &self,
        req: &GateRequest,
        d: &EngineDecision,
        receipt_id: &str,
        at: &str,
    ) -> Result<(Value, Option<String>), String> {
        let mut rule_versions: HashMap<String, String> =
            d.policy_versions.clone().into_iter().collect();
        rule_versions.insert(
            "constraint_engine_version".into(),
            env!("CARGO_PKG_VERSION").into(),
        );
        let tenant = Uuid::parse_str(&self.tenant).map_err(|e| e.to_string())?;
        let request_json = serde_json::to_string(req).map_err(|e| e.to_string())?;
        let capability = format!("mcp.tool.{}", req.tool);
        let mut receipt = DecisionReceipt {
            receipt_id: Uuid::new_v4(),
            action_id: Uuid::new_v4(),
            tenant_id: tenant,
            // The id the caller was handed in the HTTP answer.
            cycle_id: receipt_id.to_string(),
            emitted_at: at.to_string(),
            // Redacted by the caller: tool, level, integration, who, which investigation, summary.
            state_observed: json!({
                "tool": req.tool, "side_effect": req.side_effect, "integration": req.integration,
                "caller": req.caller, "investigation_id": req.investigation_id,
                "args_summary": req.args_summary,
            }),
            alternatives_considered: vec![],
            forecast: Forecast {
                mean: "0".into(),
                lower_bound: "0".into(),
                upper_bound: "0".into(),
            },
            rule_versions,
            cedar_decision: CedarDecisionView {
                decision: if d.allowed { "ALLOW" } else { "DENY" }.into(),
                request_digest: content_address(&request_json),
                determining_policies: vec![],
            },
            wallet_contract_checks: vec![],
            tools_invoked: vec![ToolInvoked {
                capability,
                cost_usdc: "0".into(),
                status: if d.allowed { "authorized" } else { "denied" }.into(),
                idempotency_key: None,
            }],
            outputs: json!({ "reason": d.reason, "layer": d.layer }),
            external_verification: vec![],
            accounting_entries: vec![],
            next_action: if d.allowed { "execute" } else { "halt" }.into(),
            canonical_hash: String::new(),
        };
        receipt.canonical_hash = canonical_hash_of(&receipt);
        let hash = receipt.canonical_hash.clone();
        let doc = serde_json::to_value(&receipt).map_err(|e| e.to_string())?;
        Ok((doc, Some(hash)))
    }
}

fn run() -> Result<(), String> {
    let Some(cfg) = parse_args(std::env::args().skip(1))? else {
        print!("{USAGE}");
        return Ok(());
    };
    let token = std::fs::read_to_string(&cfg.token_file).map_err(|e| {
        format!(
            "cannot read the token file {} ({})",
            cfg.token_file.display(),
            e.kind()
        )
    })?;
    let engine = match (&cfg.cedar, &cfg.zen) {
        (Some(c), Some(z)) => {
            let cedar = std::fs::read_to_string(c)
                .map_err(|e| format!("cannot read {} ({})", c.display(), e.kind()))?;
            let zen = std::fs::read_to_string(z)
                .map_err(|e| format!("cannot read {} ({})", z.display(), e.kind()))?;
            PolicyEngine::from_sources(&cedar, &zen)?
        }
        _ => {
            eprintln!("telos-gate: WARNING no --cedar/--zen: using the bundled permit-by-default policy; every tool call will be allowed (and receipted)");
            PolicyEngine::from_sources(DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM)?
        }
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .map_err(|e| format!("cannot start the runtime: {e}"))?;
    let decider = Arc::new(TelosDecider {
        engine,
        runtime,
        tenant: cfg.tenant.clone(),
    });
    let log = Arc::new(FileReceiptLog::open(&cfg.receipts).map_err(|e| {
        format!(
            "cannot open the receipt log {} ({})",
            cfg.receipts.display(),
            e.kind()
        )
    })?);
    let mut service = GateService::new(decider, log, token.trim()).map_err(str::to_string)?;
    if let Some(path) = &cfg.policy_token_file {
        let policy_token = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read policy binding token ({})", e.kind()))?;
        service = service
            .with_policy_binding(policy_token.trim(), &cfg.tenant)
            .map_err(str::to_string)?;
    }
    let service = Arc::new(service);
    let listener = TcpListener::bind(cfg.listen)
        .map_err(|e| format!("cannot listen on {} ({})", cfg.listen, e.kind()))?;
    let server = start(
        listener,
        service,
        Limits {
            max_connections: cfg.max_connections,
            ..Limits::default()
        },
    )
    .map_err(|e| format!("cannot start: {e}"))?;
    eprintln!("telos-gate listening on {}", server.addr());
    server.wait();
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("telos-gate: {msg}");
            ExitCode::from(2)
        }
    }
}
