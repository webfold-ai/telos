//! Native `bind_task`: verify the task, then let the single dispatch seam
//! append the durable `task_bound` receipt before any later write is admitted.

use agent_loop::action::ActionResult;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindTaskRequest {
    pub task_id: String,
}

impl BindTaskRequest {
    pub fn parse(args: &serde_json::Value) -> Result<Self, String> {
        let task_id = args
            .get("task_id")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|task| !task.is_empty())
            .ok_or_else(|| "invalid arguments: missing string field \"task_id\"".to_string())?;
        if !telos_harness::task_binding::valid_task_id(task_id) {
            return Err(format!("not an Operately task id: {task_id}"));
        }
        Ok(Self {
            task_id: task_id.to_string(),
        })
    }
}

pub fn run(request: &BindTaskRequest) -> ActionResult {
    match telos_harness::operately::verify_task(&request.task_id) {
        Ok(_) => ActionResult {
            ok: true,
            data: format!(
                "bound to Operately task {}; every commit and completion claim must reference it.",
                request.task_id
            ),
            error: None,
        },
        Err(reason) => ActionResult {
            ok: false,
            data: String::new(),
            error: Some(format!("NOT bound: {reason}")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::time::Duration;

    static ENVIRONMENT: Mutex<()> = Mutex::new(());

    struct RestoreEnvironment {
        url: Option<OsString>,
        key: Option<OsString>,
    }

    impl Drop for RestoreEnvironment {
        fn drop(&mut self) {
            match &self.url {
                Some(value) => std::env::set_var("OPERATELY_URL", value),
                None => std::env::remove_var("OPERATELY_URL"),
            }
            match &self.key {
                Some(value) => std::env::set_var("OPERATELY_API_KEY", value),
                None => std::env::remove_var("OPERATELY_API_KEY"),
            }
        }
    }

    fn environment() -> RestoreEnvironment {
        RestoreEnvironment {
            url: std::env::var_os("OPERATELY_URL"),
            key: std::env::var_os("OPERATELY_API_KEY"),
        }
    }

    /// Two bounded loopback MCP answers. No credential leaves the fixture and
    /// no request or authorization header is printed.
    fn serve(responses: Vec<(&str, &str)>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let responses: Vec<(String, String)> = responses
            .into_iter()
            .map(|(header, body)| (header.to_string(), body.to_string()))
            .collect();
        let handle = std::thread::spawn(move || {
            for (header, body) in responses {
                let mut accepted = None;
                for _ in 0..100 {
                    match listener.accept() {
                        Ok(connection) => {
                            accepted = Some(connection);
                            break;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(error) => panic!("loopback accept: {error}"),
                    }
                }
                let (mut stream, _) = accepted.expect("MCP request within one second");
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = [0_u8; 8192];
                let _ = stream.read(&mut request).unwrap();
                let header = if header.is_empty() {
                    String::new()
                } else {
                    format!("{header}\r\n")
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{}\r\n{}",
                    body.len(),
                    header,
                    body
                );
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        (format!("http://{address}/mcp"), handle)
    }

    #[test]
    fn the_request_requires_a_complete_task_id() {
        let task = "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR";
        assert_eq!(
            BindTaskRequest::parse(&serde_json::json!({"task_id": task})).unwrap(),
            BindTaskRequest {
                task_id: task.into()
            }
        );
        assert!(BindTaskRequest::parse(&serde_json::json!({"task_id": "prose only"})).is_err());
        assert!(BindTaskRequest::parse(&serde_json::json!({})).is_err());
    }

    #[test]
    fn operately_verification_precedes_a_successful_bind() {
        let _lock = ENVIRONMENT.lock().unwrap();
        let _restore = environment();
        let (url, server) = serve(vec![
            (
                "mcp-session-id: synthetic",
                "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}",
            ),
            (
                "",
                "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"structuredContent\":{\"task\":{\"description\":\"synthetic DoD\"}}}}",
            ),
        ]);
        std::env::set_var("OPERATELY_URL", url);
        std::env::set_var("OPERATELY_API_KEY", "synthetic-key");
        let request = BindTaskRequest {
            task_id: "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR".into(),
        };
        let result = run(&request);
        server.join().unwrap();
        assert!(result.ok, "verified bind failed: {:?}", result.error);
        assert!(result.data.contains(&request.task_id));
    }

    #[test]
    fn an_operately_error_is_not_a_bind() {
        let _lock = ENVIRONMENT.lock().unwrap();
        let _restore = environment();
        let (url, server) = serve(vec![
            ("", "{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}"),
            (
                "",
                "{\"jsonrpc\":\"2.0\",\"id\":2,\"error\":{\"code\":-32602}}",
            ),
        ]);
        std::env::set_var("OPERATELY_URL", url);
        std::env::set_var("OPERATELY_API_KEY", "synthetic-key");
        let result = run(&BindTaskRequest {
            task_id: "orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR".into(),
        });
        server.join().unwrap();
        assert!(!result.ok, "an Operately error produced a bind");
        assert!(result
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("NOT bound"));
    }
}
