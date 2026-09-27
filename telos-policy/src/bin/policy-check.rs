//! `telos-policy-check` — standalone CLI wiring `PolicyEngine::authorize_tool_call`
//! into a live enforcement point (a PreToolUse hook), instead of the
//! Cedar rules in `default-permit.cedar` sitting evaluated-only-in-tests.
//!
//! Usage: `telos-policy-check shell_command -- <the raw command string>`
//!
//! Exit 0 = allowed. Exit 2 = denied (matches Claude Code's PreToolUse hook
//! contract: 0 allow, 2 block with stderr shown to the model). Exit 1 = the
//! engine itself errored (fail closed: a hook that can't evaluate must not
//! silently pass).
//!
//! Embeds `DEFAULT_PERMIT_CEDAR` (compiled into this binary via
//! `include_str!` in the library) rather than reading a policy file from
//! whatever the caller's cwd happens to be — this must behave identically
//! run from any repo on the machine, since a PreToolUse hook's cwd is
//! whatever the agent session's cwd is, not this crate's own checkout.

use std::io::Read;

use telos_policy::{AgentContext, Dec, PolicyEngine, ToolCallProposal, UNLIMITED_JDM};

fn main() {
    let mut args = std::env::args().skip(1);
    let resource = match args.next() {
        Some(r) => r,
        None => {
            eprintln!(
                "usage: telos-policy-check <shell_command|file_read|file_write|file_edit|file_delete> [-- <arg>]"
            );
            std::process::exit(1);
        }
    };

    // Accept the payload either as a trailing arg (after `--`) or on stdin,
    // so a caller can avoid quoting-hell for arbitrary shell strings.
    let payload = match args.find(|a| a != "--") {
        Some(a) => a,
        None => {
            let mut buf = String::new();
            if std::io::stdin().read_to_string(&mut buf).is_err() {
                eprintln!("no payload arg and stdin was not readable");
                std::process::exit(1);
            }
            buf.trim_end().to_owned()
        }
    };

    let proposal = match resource.as_str() {
        "shell_command" => ToolCallProposal::shell_command(payload),
        "file_read" => ToolCallProposal::file_read(payload),
        "file_write" => ToolCallProposal::file_write(payload),
        "file_edit" => ToolCallProposal::file_edit(payload),
        "file_delete" => ToolCallProposal::file_delete(payload),
        other => {
            eprintln!("unknown resource kind: {other}");
            std::process::exit(1);
        }
    };

    let engine = match PolicyEngine::from_sources(telos_policy::DEFAULT_PERMIT_CEDAR, UNLIMITED_JDM) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("telos-policy-check: engine construction failed, failing closed: {e}");
            std::process::exit(1);
        }
    };

    // tenant_id is only used to build the Cedar principal's entity id
    // (`agent-<tenant_id>`) -- no rule ported into default-permit.cedar
    // references principal attributes, so any stable value is correct here.
    let agent = AgentContext {
        tenant_id: "local-hook".to_owned(),
        earned_budget_available: Dec::ZERO,
        bootstrap_budget_remaining: Dec::ZERO,
    };

    let decision = engine.authorize_tool_call(&agent, &proposal);
    if decision.allowed {
        std::process::exit(0);
    }
    eprintln!("[telos-policy] denied: {}", decision.reason);
    std::process::exit(2);
}
