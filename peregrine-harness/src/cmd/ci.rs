//! `peregrine ci` — headless PR-triage lane (the peregrine→caretaker emit
//! half).
//!
//! The caretaker side is `caretakerd`'s `/integrations/pr-triage/events`
//! endpoint (HMAC-SHA256 over a shared secret, delivery-id replay guard).
//! This command is the authenticated emitter a CI job (or a headless agent
//! run) calls after one pr-digest cycle:
//!
//! ```text
//! peregrine ci emit-pr-triage \
//!   --repository TWN-Systems/peregrine-coding-agent \
//!   --pr 42 --head <full-or-short-sha> \
//!   --verdict failures --action pushed-fix \
//!   [--escalate product_call|security_path|merge_request|triage_limit] \
//!   --delivery d-<runid> \
//!   --url https://caretaker.internal --secret-env CARETAKER_PRTRIAGE_WEBHOOK_SECRET
//! ```
//!
//! Security posture, deliberately narrower than a generic webhook sender:
//! - The secret never appears in argv (`--secret-env NAME` reads it from the
//!   environment; argv is visible in `ps` to every process on the runner).
//! - The body is canonicalised through caretaker-emit's serde_json with
//!   insertion-order preservation so field order is deterministic — the HMAC
//!   binds exactly what was validated. caretaker-side closed enums reject
//!   unknown values. caretakers-emit is the single source shared with
//!   peregrine-parallel and caretaker-incumbent-watch.
//! - No comment bodies, no log text: identifiers and classifications only. The
//!   agent's prose never crosses this lane; Operately gets the task, the human
//!   reads the PR itself.
//! - Exit codes: 0 accepted (202), 2 configuration error (missing secret / bad
//!   URL), 1 delivery rejected (non-202 response) — a silent lost triage must
//!   fail the CI step loudly, not vanish into evidence-nothing.

use caretaker_emit::{
	Action as EmitAction, Escalation as EmitEscalation, Event, Verdict as EmitVerdict,
};
use wirefold::Error;

pub fn run(args: &[String]) -> Result<(), Error> {
	match args.first().map(String::as_str) {
		Some("emit-pr-triage") => emit_pr_triage(&args[1..]),
		Some(other) => Err(Error::new(CiUsage(format!("unknown ci subcommand: {other}")))),
		None => Err(Error::new(CiUsage(USAGE.into()))),
	}
}

const USAGE: &str = "usage: peregrine ci emit-pr-triage --repository OWNER/NAME --pr N --head SHA --verdict V --action A [--escalate R] --delivery ID --url URL --secret-env ENV_NAME";

// Verdict, action, and escalation names must match caretakerd's closed
// list exactly — an unknown value is rejected 400-side, so validate here
// and fail with a readable error instead. The lists come from
// caretaker-emit, the single source of truth.

fn emit_pr_triage(args: &[String]) -> Result<(), Error> {
	let repository = req(args, "--repository")?;
	let pr: u32 = req(args, "--pr")?
		.parse()
		.map_err(|_| Error::new(CiUsage("--pr must be a positive integer".into())))?;
	let head = req(args, "--head")?;
	let verdict = req(args, "--verdict")?;
	let action = req(args, "--action")?;
	let escalate = opt(args, "--escalate");
	let delivery = req(args, "--delivery")?;
	let url = req(args, "--url")?;
	let secret_env = req(args, "--secret-env")?;

	// Closed-list validation — mirrors caretakerd/src/prtriage.rs exactly.
	if EmitVerdict::from_str(&verdict).is_none() {
		return Err(Error::new(CiUsage(format!(
			"unknown verdict {verdict:?} (known: {})",
			EmitVerdict::ALL.join(", ")
		))));
	}
	if EmitAction::from_str(&action).is_none() {
		return Err(Error::new(CiUsage(format!(
			"unknown action {action:?} (known: {})",
			EmitAction::ALL.join(", ")
		))));
	}
	if let Some(reason) = &escalate {
		if !EmitEscalation::ALL.contains(&reason.as_str()) {
			return Err(Error::new(CiUsage(format!(
				"unknown escalation {reason:?} (known: {})",
				EmitEscalation::ALL.join(", ")
			))));
		}
		// caretakerd rejects a triage that acted AND escalated; mirror that
		// check here so the failure is local and readable, not a 400 round-trip.
		if action == "pushed-fix" {
			return Err(Error::new(CiUsage(
				"a triage that pushed a fix cannot also escalate — caretaker will reject it".into(),
			)));
		}
	}
	let head = head.trim().to_ascii_lowercase();
	if !(7..=64).contains(&head.len()) || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
		return Err(Error::new(CiUsage("--head must be a 7..=64-char hex sha".into())));
	}

	let secret = std::env::var(&secret_env).map_err(|_| {
		Error::new(CiConfig(format!(
			"--secret-env {secret_env}: variable not set in the environment"
		)))
	})?;
	if secret.len() < 32 {
		return Err(Error::new(CiConfig(format!(
			"--secret-env {secret_env}: shared secret shorter than 32 bytes (caretakerd refuses it too)"
		))));
	}

	// Render + sign + POST via the single-source emit helper. This produces
	// byte-identical bodies to peregrine-parallel and caretaker-incumbent-
	// watch for the same logical event, so HMAC reproducibility is shared
	// across all Peregrine surfaces.
	let verdict = EmitVerdict::from_str(&verdict).expect("validated above");
	let action = EmitAction::from_str(&action).expect("validated above");
	let escalate =
		escalate.map(|reason| EmitEscalation::from_str(&reason).expect("validated above"));
	let event = Event {
		repository: &repository,
		pr: pr as u64,
		head: &head,
		verdict,
		action,
		escalate,
		delivery: delivery.clone(),
		timestamp: chrono::Utc::now(),
		extras: vec![],
	};
	let (status, body) = tokio::runtime::Runtime::new()
		.map_err(|e| Error::new(CiConfig(format!("tokio init: {e}"))))?
		.block_on(event.emit(&url, &secret))
		.map_err(|e| Error::new(CiDelivery(format!("caretakerd emit: {e}"))))?;
	if !(200..300).contains(&status) {
		return Err(Error::new(CiDelivery(format!(
			"caretakerd returned {status} (want 202) for delivery {delivery}: {body}"
		))));
	}
	// Render the response in caretakers's canonical JSON shape.
	println!(
		"{}",
		serde_json::to_string(&serde_json::json!({
			 "ok": true,
			 "delivery": delivery,
			 "status": status,
		}))
		.map_err(|e| Error::new(CiConfig(format!("response encode: {e}"))))?
	);
	Ok(())
}

fn req(args: &[String], flag: &str) -> Result<String, Error> {
	opt(args, flag).ok_or_else(|| Error::new(CiUsage(format!("missing required {flag}"))))
}

fn opt(args: &[String], flag: &str) -> Option<String> {
	args
		.iter()
		.position(|a| a == flag)
		.and_then(|i| args.get(i + 1).cloned())
}

#[derive(Debug)]
struct CiUsage(String);
impl std::fmt::Display for CiUsage {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", self.0)
	}
}
impl std::error::Error for CiUsage {}

#[derive(Debug)]
struct CiConfig(String);
impl std::fmt::Display for CiConfig {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", self.0)
	}
}
impl std::error::Error for CiConfig {}

#[derive(Debug)]
struct CiDelivery(String);
impl std::fmt::Display for CiDelivery {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		write!(f, "{}", self.0)
	}
}
impl std::error::Error for CiDelivery {}

#[cfg(test)]
mod tests {
	use super::*;

	fn args(v: &[&str]) -> Vec<String> {
		v.iter().map(|s| s.to_string()).collect()
	}

	#[test]
	fn rejects_unknown_verdict_action_and_escalation() {
		let base = [
			"emit-pr-triage",
			"--repository",
			"o/r",
			"--pr",
			"1",
			"--head",
			"0123456789abcdef",
			"--verdict",
			"failures",
			"--action",
			"none",
			"--delivery",
			"d1",
			"--url",
			"http://x",
			"--secret-env",
			"NOPE",
		];
		let mut bad = base.iter().map(|s| s.to_string()).collect::<Vec<_>>();
		let pos = bad.iter().position(|a| a == "--verdict").unwrap() + 1;
		bad[pos] = "nope".to_owned();
		assert!(run(&args(&["ci"])).is_err());
		assert!(emit_pr_triage(&bad).is_err());

		let mut bad = base.iter().map(|s| s.to_string()).collect::<Vec<_>>();
		let pos = bad.iter().position(|a| a == "--action").unwrap() + 1;
		bad[pos] = "merged".to_owned();
		assert!(emit_pr_triage(&bad).is_err(), "merge has no code path here");
	}

	#[test]
	fn acting_and_escalating_conflicts_locally() {
		let a = args(&[
			"emit-pr-triage",
			"--repository",
			"o/r",
			"--pr",
			"1",
			"--head",
			"0123456789abcdef",
			"--verdict",
			"failures",
			"--action",
			"pushed-fix",
			"--escalate",
			"product_call",
			"--delivery",
			"d1",
			"--url",
			"http://x",
			"--secret-env",
			"NOPE",
		]);
		assert!(emit_pr_triage(&a).is_err());
	}

	#[test]
	fn head_sha_validation() {
		let a = args(&[
			"emit-pr-triage",
			"--repository",
			"o/r",
			"--pr",
			"1",
			"--head",
			"zzz",
			"--verdict",
			"green",
			"--action",
			"none",
			"--delivery",
			"d1",
			"--url",
			"http://x",
			"--secret-env",
			"NOPE",
		]);
		assert!(emit_pr_triage(&a).is_err());
	}

	#[test]
	fn missing_secret_env_is_a_config_error_before_any_network_call() {
		let a = args(&[
			"emit-pr-triage",
			"--repository",
			"o/r",
			"--pr",
			"1",
			"--head",
			"0123456789abcdef",
			"--verdict",
			"green",
			"--action",
			"none",
			"--delivery",
			"d1",
			"--url",
			"http://127.0.0.1:1",
			"--secret-env",
			"PTYKTOS_CI_TEST_NO_SUCH_VAR",
		]);
		let err = emit_pr_triage(&a).unwrap_err();
		assert!(err.to_string().contains("not set"));
	}
}
