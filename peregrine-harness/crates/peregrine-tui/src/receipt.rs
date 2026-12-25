//! One line of telos' decision stream, projected for display.
//!
//! **Where the stream comes from.** `telos-gate` answers `POST /v1/gate` by
//! deciding, building a receipt, and appending that receipt to a durable log
//! **before** it answers (`telos-gate-core/src/service.rs`, the `store.append`
//! call in `GateService::gate`). The log is
//! `telos-gate-core/src/receipt_log.rs` — `FileReceiptLog`, one JSON document
//! per line, `write_all` + `sync_data`, mode 0600 — and the document is the
//! `telos_receipt::DecisionReceipt` built in `telos-gate/src/main.rs`
//! (`TelosDecider::receipt`).
//!
//! This module reads that document and nothing else. It does not decide, it
//! does not re-derive a decision, and it does not interpret policy: `decision`,
//! `layer` and `reason` are copied out of the receipt exactly as the gate
//! recorded them. `outputs` is the gate's `{"reason","layer"}` object — the
//! "why" an operator is watching for.

use serde_json::Value;
use telos_receipt::DecisionReceipt;

/// What the policy engine answered, as the receipt recorded it.
///
/// The gate writes `ALLOW`/`DENY` into `cedar_decision.decision`
/// (`telos-gate/src/main.rs`). Anything else is carried verbatim instead of
/// being coerced, so a future verdict word shows up as itself rather than as a
/// silent "deny".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
	Allow,
	Deny,
	Other(String),
}

impl Decision {
	fn from_view(view: &str) -> Self {
		match view {
			"ALLOW" => Decision::Allow,
			"DENY" => Decision::Deny,
			other => Decision::Other(other.to_owned()),
		}
	}

	/// The word shown in the list column.
	pub fn label(&self) -> &str {
		match self {
			Decision::Allow => "allow",
			Decision::Deny => "deny",
			Decision::Other(other) => other,
		}
	}

	pub fn is_allow(&self) -> bool {
		matches!(self, Decision::Allow)
	}

	pub fn is_deny(&self) -> bool {
		matches!(self, Decision::Deny)
	}
}

/// The parts of a decision receipt an operator needs on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
	pub receipt_id:           String,
	pub emitted_at:           String,
	pub decision:             Decision,
	pub tool:                 String,
	pub side_effect:          String,
	pub integration:          String,
	pub caller:               String,
	/// The layer that decided (`cedar`, `zen`, …), empty when the receipt names
	/// none.
	pub layer:                String,
	/// The engine's reason: policy text, never user data.
	pub reason:               String,
	pub args_summary:         String,
	pub next_action:          String,
	pub request_digest:       String,
	pub canonical_hash:       String,
	pub determining_policies: Vec<String>,
	/// Policy bundle hashes the decision was made under, sorted by name.
	pub policy_versions:      Vec<(String, String)>,
	/// Lowercased concatenation of the searchable fields, built once so a
	/// keystroke in the filter does not re-lower every row.
	pub haystack:             String,
}

impl Row {
	fn from_receipt(r: &DecisionReceipt) -> Self {
		let tool = text(&r.state_observed, "tool").unwrap_or_else(|| {
			r.tools_invoked
				.first()
				.map(|t| t.capability.trim_start_matches("mcp.tool.").to_owned())
				.unwrap_or_default()
		});
		let mut policy_versions: Vec<(String, String)> = r
			.rule_versions
			.iter()
			.map(|(k, v)| (k.clone(), v.clone()))
			.collect();
		policy_versions.sort();
		let mut row = Row {
			receipt_id: r.receipt_id.to_string(),
			emitted_at: r.emitted_at.clone(),
			decision: Decision::from_view(&r.cedar_decision.decision),
			tool,
			side_effect: text(&r.state_observed, "side_effect").unwrap_or_default(),
			integration: text(&r.state_observed, "integration").unwrap_or_default(),
			caller: text(&r.state_observed, "caller").unwrap_or_default(),
			layer: text(&r.outputs, "layer").unwrap_or_default(),
			reason: text(&r.outputs, "reason").unwrap_or_default(),
			args_summary: text(&r.state_observed, "args_summary").unwrap_or_default(),
			next_action: r.next_action.clone(),
			request_digest: r.cedar_decision.request_digest.clone(),
			canonical_hash: r.canonical_hash.clone(),
			determining_policies: r.cedar_decision.determining_policies.clone(),
			policy_versions,
			haystack: String::new(),
		};
		row.haystack = [
			row.tool.as_str(),
			row.caller.as_str(),
			row.integration.as_str(),
			row.side_effect.as_str(),
			row.layer.as_str(),
			row.reason.as_str(),
			row.args_summary.as_str(),
			row.decision.label(),
		]
		.join(" ")
		.to_lowercase();
		row
	}
}

fn text(value: &Value, key: &str) -> Option<String> {
	value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// One line of the stream: either a receipt we could read, or the bytes we
/// could not.
///
/// An unreadable line is kept and shown, never dropped. The receipt log stores
/// its body verbatim and carries no receipt type of its own
/// (`telos-gate-core/src/receipt_log.rs` module doc), so a decider other than
/// `telos-gate` can write a document this crate does not know. A stream viewer
/// that silently skipped such a line would report a clean run over a policy
/// blind spot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
	pub line_no: u64,
	pub body:    Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
	Receipt(Box<Row>),
	Unreadable { raw: String, why: String },
}

impl Entry {
	pub fn row(&self) -> Option<&Row> {
		match &self.body {
			Body::Receipt(row) => Some(row),
			Body::Unreadable { .. } => None,
		}
	}

	pub fn reason_unreadable(&self) -> Option<&str> {
		match &self.body {
			Body::Receipt(_) => None,
			Body::Unreadable { why, .. } => Some(why),
		}
	}
}

/// Read one line of the log. `line` is the line's bytes as text, without the
/// trailing newline; `line_no` is its 1-based position in the file.
pub fn read_line(line_no: u64, line: &str) -> Entry {
	let trimmed = line.trim();
	if trimmed.is_empty() {
		return Entry {
			line_no,
			body: Body::Unreadable { raw: String::new(), why: "empty line".to_owned() },
		};
	}
	match serde_json::from_str::<DecisionReceipt>(trimmed) {
		Ok(receipt) => Entry { line_no, body: Body::Receipt(Box::new(Row::from_receipt(&receipt))) },
		Err(e) => Entry {
			line_no,
			body: Body::Unreadable { why: short(&e.to_string(), 160), raw: short(trimmed, 400) },
		},
	}
}

/// Cap `s` at `max` characters, marking the cut so a truncated value is never
/// mistaken for a complete one.
fn short(s: &str, max: usize) -> String {
	let mut out: String = s.chars().take(max).collect();
	if s.chars().count() > max {
		out.push('…');
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	fn line(decision: &str, tool: &str, reason: &str, layer: &str) -> String {
		serde_json::json!({
			"receipt_id": "6f1b0c9e-3a4d-4f7a-9b71-2c8f0d5e1a10",
			"action_id": "9a7e1d44-5b02-4c8f-8d3e-1f6a2b9c7d55",
			"tenant_id": "3c9f7a12-8e45-4b6d-a0c3-5d1e8f2b4a77",
			"cycle_id": "telos_a1b2c3d4",
			"emitted_at": "2026-11-27T15:09:22.418Z",
			"state_observed": {
				"tool": tool,
				"side_effect": "destructive",
				"integration": "argocd",
				"caller": "sre-mcp",
				"investigation_id": "inv_5f0c",
				"args_summary": "{\"name\":\"api\"}"
			},
			"alternatives_considered": [],
			"forecast": {"mean": "0", "lower_bound": "0", "upper_bound": "0"},
			"rule_versions": {"cedar_policy_version": "7f3a91c", "jdm_ruleset_version": "r1"},
			"cedar_decision": {
				"decision": decision,
				"request_digest": "5f2c8e1d",
				"determining_policies": ["permit-read-only"]
			},
			"wallet_contract_checks": [],
			"tools_invoked": [{
				"capability": format!("mcp.tool.{tool}"),
				"cost_usdc": "0",
				"status": "authorized",
				"idempotency_key": null
			}],
			"outputs": {"reason": reason, "layer": layer},
			"external_verification": [],
			"accounting_entries": [],
			"next_action": "halt",
			"canonical_hash": "0xabc"
		})
		.to_string()
	}

	/// The contract: the four things an operator reads off a decision — what was
	/// asked, what was answered, which layer answered it, and why — come out of
	/// the receipt fields the gate writes, not out of local policy knowledge.
	#[test]
	fn a_denial_carries_its_tool_layer_and_reason() {
		let entry = read_line(7, &line("DENY", "argocd_sync", "change freeze", "cedar"));
		assert_eq!(entry.line_no, 7);
		let row = entry.row().expect("a gate receipt parses");
		assert!(row.decision.is_deny());
		assert_eq!(row.decision.label(), "deny");
		assert_eq!(row.tool, "argocd_sync");
		assert_eq!(row.side_effect, "destructive");
		assert_eq!(row.caller, "sre-mcp");
		assert_eq!(row.layer, "cedar");
		assert_eq!(row.reason, "change freeze");
		assert_eq!(row.emitted_at, "2026-11-27T15:09:22.418Z");
		assert_eq!(row.policy_versions, vec![
			("cedar_policy_version".to_owned(), "7f3a91c".to_owned()),
			("jdm_ruleset_version".to_owned(), "r1".to_owned()),
		]);
		assert_eq!(row.determining_policies, vec!["permit-read-only".to_owned()]);
	}

	#[test]
	fn an_allow_needs_no_reason_to_be_readable() {
		let entry = read_line(1, &line("ALLOW", "kubectl_get", "all layers permit", "cedar"));
		let row = entry.row().expect("parses");
		assert!(row.decision.is_allow());
		assert!(!row.decision.is_deny());
	}

	/// A verdict word this crate has never seen is carried as itself. Coercing
	/// it to deny would be a decision, and this crate does not decide.
	#[test]
	fn an_unknown_verdict_word_is_shown_verbatim() {
		let entry = read_line(1, &line("NEEDS_APPROVAL", "kubectl_get", "ticket required", "zen"));
		let row = entry.row().expect("parses");
		assert_eq!(row.decision, Decision::Other("NEEDS_APPROVAL".to_owned()));
		assert_eq!(row.decision.label(), "NEEDS_APPROVAL");
		assert!(!row.decision.is_allow());
		assert!(!row.decision.is_deny());
	}

	/// A document that is not a `DecisionReceipt` is kept and labelled, with the
	/// parse error as the label. It must not vanish: the log is decider-defined.
	#[test]
	fn a_foreign_document_is_kept_and_labelled_not_dropped() {
		let entry = read_line(3, r#"{"kind":"margin-cycle","cycle":7,"pnl":"1.20"}"#);
		assert!(entry.row().is_none());
		assert_eq!(entry.line_no, 3);
		let why = entry
			.reason_unreadable()
			.expect("an unreadable line says why");
		assert!(why.contains("missing field"), "got {why:?}");
	}

	#[test]
	fn a_torn_or_empty_line_is_unreadable_not_a_panic() {
		for raw in ["", "   ", "{\"v\":1,\"seq\":0,\"type\":\"assistant_mess"] {
			let entry = read_line(1, raw);
			assert!(entry.row().is_none(), "{raw:?} must not parse as a receipt");
			assert!(!entry.reason_unreadable().unwrap().is_empty());
		}
	}

	/// The search index covers the fields an operator types into the filter —
	/// including the reason, which is the field they are usually hunting.
	#[test]
	fn the_search_index_covers_tool_caller_and_reason() {
		let entry = read_line(1, &line("DENY", "argocd_sync", "change freeze", "cedar"));
		let row = entry.row().unwrap();
		assert!(row.haystack.contains("argocd_sync"));
		assert!(row.haystack.contains("sre-mcp"));
		assert!(row.haystack.contains("change freeze"));
		assert!(row.haystack.contains("cedar"));
	}
}
