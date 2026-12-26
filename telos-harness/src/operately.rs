//! Operately task verification shared by the Pi hook and native `bind_task`.
//!
//! This module is behind the `operately` feature so the pre-tool crate keeps
//! its std-only default. Credentials are read only to authorize the request;
//! neither their values nor the task description are printed by this module.

use serde_json::{json, Value};
use std::time::Duration;

fn endpoint() -> Result<String, String> {
    match std::env::var("OPERATELY_URL") {
        Ok(url) if !url.trim().is_empty() => Ok(url),
        _ => Err(
            "OPERATELY_URL is not set, so the task cannot be verified; start the worker from its login environment."
                .to_string(),
        ),
    }
}

fn api_key() -> Result<String, String> {
    match std::env::var("OPERATELY_API_KEY") {
        Ok(key) if !key.trim().is_empty() => Ok(key),
        _ => Err(
            "OPERATELY_API_KEY is not set, so the task cannot be verified; start the worker from its login environment."
                .to_string(),
        ),
    }
}

/// The answer body as JSON: an SSE stream is folded to its `data:` lines first.
pub fn json_body(raw: &str) -> Result<Value, String> {
    let text = if raw.starts_with("event:") || raw.starts_with("data:") {
        raw.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .collect::<Vec<_>>()
            .join("")
    } else {
        raw.to_string()
    };
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text)
        .map_err(|error| format!("Operately answered something that is not JSON: {error}"))
}

/// Read the task description from an Operately MCP answer.
pub fn description_of(body: &Value) -> Result<String, String> {
    if body.get("error").is_some_and(|error| !error.is_null())
        || body
            .pointer("/result/isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return Err("OPERATELY_TASK_NOT_FOUND".to_string());
    }
    Ok(body
        .pointer("/result/structuredContent/task/description")
        .and_then(Value::as_str)
        .or_else(|| {
            body.pointer("/result/task/description")
                .and_then(Value::as_str)
        })
        .unwrap_or("")
        .to_string())
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .build()
}

/// Fetch one task's description through the Operately MCP endpoint: initialize,
/// read the session id, then `tools/call get_task` with `task_id`.
pub fn fetch_task(url: &str, key: &str, task_id: &str) -> Result<String, String> {
    let unreachable =
        |error: &str| format!("Operately could not be reached to verify {task_id}: {error}");
    let http = agent();
    let init = http
        .post(url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", "application/json")
        .set("Accept", "application/json, text/event-stream")
        .set("MCP-Protocol-Version", "2025-11-25")
        .send_json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "telos-harness", "version": "1"}
            }
        }));
    let init = match init {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(error) => return Err(unreachable(&error.to_string())),
    };
    let session = init.header("mcp-session-id").map(str::to_string);
    let call = http
        .post(url)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", "application/json")
        .set("Accept", "application/json, text/event-stream")
        .set("MCP-Protocol-Version", "2025-11-25");
    let call = match &session {
        Some(session) => call.set("Mcp-Session-Id", session),
        None => call,
    };
    let response = call.send_json(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {"name": "get_task", "arguments": {"task_id": task_id}}
    }));
    let raw = match response {
        Ok(response) => response
            .into_string()
            .map_err(|error| unreachable(&error.to_string()))?,
        Err(ureq::Error::Status(_, response)) => response.into_string().unwrap_or_default(),
        Err(error) => return Err(unreachable(&error.to_string())),
    };
    let body = json_body(&raw)?;
    match description_of(&body) {
        Ok(description) => Ok(description),
        Err(_) => Err(format!(
            "Operately has no task {task_id} (or it is not accessible)."
        )),
    }
}

/// Verify one task against Operately and return its description. The caller
/// decides whether it needs the definition of done; native binding does not
/// print the description into the transcript.
pub fn verify_task(task_id: &str) -> Result<String, String> {
    let url = endpoint()?;
    let key = api_key()?;
    fetch_task(&url, &key, task_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_answers_are_read_without_leaking_the_transport_envelope() {
        let body = json_body(
            "event: message\ndata: {\"result\":{\"structuredContent\":{\"task\":{\"description\":\"DoD: 2 tests\"}}}}\n\n",
        )
        .unwrap();
        assert_eq!(description_of(&body).unwrap(), "DoD: 2 tests");
        assert!(description_of(&json!({"error": {"code": -32602}})).is_err());
        assert!(description_of(&json!({"result": {"isError": true}})).is_err());
        assert!(description_of(&json!({"result": {"structuredContent": {"task": {}}}})).is_ok());
    }
}
