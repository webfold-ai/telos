//! The OpenAI-compatible HTTP client (T1). One core, per-provider adapters.
//! No internal retries: transport/status/stream errors surface immediately
//! and the model loop asks the single retry classifier.

use std::io::Read;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::credentials::{self, Resolved, ResolverOptIn};
use super::retry::ProviderError;
use super::sse::{SseParser, StreamAssembler};
use super::{
    BoundCapable, ChatProvider, EndpointCtx, ModelRef, NullProgress, ProgressBody, ProgressScope,
    ProgressSink, ProviderProgress, ProviderSpec, TurnRequest, TurnResponse, WireToolCall,
};
use crate::providers::{cache_wire, provider_spec};
use crate::types::{AgentError, ToolSpec};

pub struct OpenAiCompat {
    spec: ProviderSpec,
    model: ModelRef,
    credential: Resolved,
    /// Generic transport budget (180 s) used when no wall-clock deadline is
    /// installed. Distinct from the deadline-derived bound below.
    timeout: Duration,
    /// D12/D2 CAPABILITY SCAFFOLD: the run's absolute wall-clock deadline, when
    /// a caller installs one. `None` = the generic budget alone. Not yet wired
    /// by the model loop (that is the separate suite/main wiring task).
    wall_clock_deadline: Option<Instant>,
}

impl OpenAiCompat {
    /// Build the adapter for one model reference. Resolves credentials
    /// (env → intent.toml → auth.json with explicit opt-in) and returns the
    /// provenance line the session MUST log: `provider=X source=Y`.
    pub fn connect(
        model: &ModelRef,
        endpoint_ctx: &EndpointCtx,
        opt_in: &ResolverOptIn,
    ) -> Result<(Self, String), AgentError> {
        let spec = provider_spec(&model.provider, endpoint_ctx)?;
        let credential =
            match credentials::resolve(&spec.provider, spec.env_keys, spec.auth_name, opt_in) {
                Ok(resolved) => resolved,
                // A free route that answers without a credential must not be
                // blocked on one. Provenance stays explicit: `source=none`.
                Err(_) if spec.auth_optional => Resolved {
                    key: String::new(),
                    source: "none".into(),
                },
                Err(e) => return Err(e),
            };
        let provenance = credential.provenance(&spec.provider);
        Ok((
            Self {
                spec,
                model: model.clone(),
                credential,
                timeout: Duration::from_secs(180),
                wall_clock_deadline: None,
            },
            provenance,
        ))
    }

    pub fn provenance(&self) -> &str {
        &self.credential.source
    }

    /// D12/D2 CAPABILITY SCAFFOLD — install the run's ABSOLUTE wall-clock
    /// deadline on this adapter. `stream_turn` then bounds the blocking
    /// transport by the earlier of this deadline and [`Self::transport_timeout`],
    /// and reports the cut as [`DEADLINE_EXCEEDED`].
    ///
    /// This is a scaffold only. The model loop does NOT call it, so no
    /// integrated deadline exists yet: carrying `LoopLimits::wall_clock_deadline`
    /// into this setter (suite/main) is the SEPARATE wiring task.
    pub fn set_wall_clock_deadline(&mut self, deadline: Option<Instant>) {
        self.wall_clock_deadline = deadline;
    }

    /// The generic transport budget, exposed so the deadline-derived bound stays
    /// DISTINCT from it in tests and diagnostics.
    pub fn transport_timeout(&self) -> Duration {
        self.timeout
    }

    fn build_body(&self, req: &TurnRequest) -> Value {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .map(|m| {
                let mut v = json!({"role": m.role, "content": m.content});
                if !m.tool_calls.is_empty() {
                    v["tool_calls"] =
                        Value::Array(m.tool_calls.iter().map(tool_call_to_wire).collect());
                }
                if let Some(id) = &m.tool_call_id {
                    v["tool_call_id"] = Value::String(id.clone());
                }
                v
            })
            .collect();
        let tools: Vec<Value> = req.tools.iter().map(spec_to_wire).collect();
        let mut body = json!({
            "model": format!("{}{}", self.spec.model_prefix, self.model.model),
            "messages": messages,
            "stream": true,
            "stream_options": {"include_usage": true},
            // W38 T2: the declared ceiling goes on the wire on EVERY request,
            // not only when a caller remembers. Two fields, because the
            // OpenAI-compatible `chat/completions` surface bounds visible
            // output and total completion separately and vendors spell them
            // `max_tokens` / `max_completion_tokens`. The mapping lives here;
            // the loop never learns a field name.
            "max_tokens": req.bound.output_tokens,
            "max_completion_tokens": req.bound.completion_ceiling(),
        });
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools);
        }
        // COST-CACHE-EMIT: the stable-prefix cache hint's BODY side. It is empty
        // for every class this surface can express (see `cache_wire::hint_for`),
        // so a request is unchanged until a vendor's class has a body field.
        cache_wire::with_cache_body(body, &cache_wire::hint_for(req))
    }
}

/// W38 T2: the wire fields [`OpenAiCompat::build_body`] sets, as the report
/// names them. A constant rather than a literal at the call site so the claim
/// ("the adapter sent these two fields") and the body cannot drift apart.
pub const OPENAI_COMPAT_BOUND_FIELDS: &str = "max_tokens+max_completion_tokens";

/// One assistant tool call → the wire form carried back in the conversation.
/// Vertex / Gemini 3 require the opaque `extra_content` blob from the model's own
/// turn to be returned verbatim with the tool result; other providers never set
/// one, and the key is then omitted entirely.
pub fn tool_call_to_wire(call: &WireToolCall) -> Value {
    let mut tc = json!({
        "id": call.call_id,
        "type": "function",
        "function": {"name": call.name, "arguments": call.args},
    });
    if let Some(extra) = &call.provider_extra {
        tc["extra_content"] = extra.clone();
    }
    tc
}

/// Canonical tool-spec → wire form (registration order; W05 canonicalizes).
pub fn spec_to_wire(spec: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": spec.params,
        },
    })
}

impl ChatProvider for OpenAiCompat {
    /// W38 T2: this adapter reports `Enforceable` and names the two fields its
    /// body sets. The claim is that the fields were SENT, not that a vendor
    /// honoured them: whether a provider applies these ceilings, and whether
    /// every surface in the registry accepts both spellings, is named trust
    /// and not an established fact (`docs/waves/w38-provider-enforcement.md`
    /// §Proof).
    fn bound_capability(&self, _req: &TurnRequest) -> BoundCapable {
        BoundCapable::Enforceable {
            fields: OPENAI_COMPAT_BOUND_FIELDS,
        }
    }

    /// [`Self::stream_turn_with_progress`] with no route attached: this call
    /// publishes nothing and returns the same response. The provider-side
    /// streaming path is exercised here, so discarding is a decision rather than
    /// an untested branch.
    fn stream_turn(&mut self, req: &TurnRequest) -> Result<TurnResponse, ProviderError> {
        let scope = ProgressScope::new(0, 1, "unobserved");
        self.stream_turn_with_progress(req, &scope, &mut NullProgress)
    }

    /// IL5/A3: the read loop already sees every SSE event incrementally, so the
    /// same loop reports each one through `sink` before handing it to the
    /// assembler — a delta is published as it arrives, not after the body ends.
    /// The assembler stays the authority: this path reports the wire's own delta
    /// and the returned [`TurnResponse`] is identical to the no-sink path. `scope`
    /// is `&` so the loop and this adapter draw `sequence` from one counter.
    fn stream_turn_with_progress(
        &mut self,
        req: &TurnRequest,
        scope: &ProgressScope,
        sink: &mut dyn ProgressSink,
    ) -> Result<TurnResponse, ProviderError> {
        // D12/D2: bound the blocking transport by the EARLIER of the generic
        // transport budget and the run's remaining wall-clock deadline. ureq's
        // `.timeout(..)` is an ABSOLUTE deadline over connect + body reads (an
        // `Instant` fixed at request build), so a provider that dribbles one
        // byte per interval is still cut at the bound. A per-read idle timeout
        // would reset on every byte and never fire.
        let sent = Instant::now();
        let deadline = self.wall_clock_deadline;
        if deadline.is_some_and(|d| sent >= d) {
            return Err(deadline_exceeded(sent.elapsed().as_millis()));
        }
        let remaining = deadline.map(|d| d.saturating_duration_since(sent));
        let budget = remaining
            .map(|rem| rem.min(self.timeout))
            .unwrap_or(self.timeout);
        let body = self.build_body(req);
        let mut request = ureq::post(&self.spec.url)
            .timeout(budget)
            .set("Content-Type", "application/json")
            .set("Accept", "text/event-stream");
        // Every authenticated endpoint this adapter speaks uses a bearer token:
        // Vertex takes an OAuth access token, and the Gemini OpenAI-compat
        // surface (`/v1beta/openai/`) accepts the API key as a bearer token.
        // The native `x-goog-api-key` header is NOT understood by that path, so
        // there is one auth shape, not two. An optional-auth free route with no
        // configured credential sends NO Authorization header (never `Bearer `
        // with an empty key).
        if !self.credential.key.is_empty() {
            request = request.set("Authorization", &format!("Bearer {}", self.credential.key));
        }
        // COST-CACHE-EMIT: the stable-prefix cache hint's HEADER side. This is
        // the one position a `chat/completions` request can carry a vendor's
        // cache class in, and it is reached from the capability table rather
        // than from a literal here: a gateway-affinity class sends the vendor's
        // own session header, and every other class sends nothing.
        request = cache_wire::with_cache_headers(request, &cache_wire::hint_for(req));
        let response = request
            .send_json(body)
            .map_err(|e| map_transport(e, deadline, sent))?;
        let mut reader = response.into_reader();
        let mut parser = SseParser::new();
        let mut assembler = StreamAssembler::new();
        let mut buf = [0u8; 8192];
        let mut first_token: Option<Instant> = None;
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    for msg in parser.feed(&buf[..n]) {
                        // TTFT is measured at the first `data:` payload (the
                        // first streamed token), before it is assembled.
                        if first_token.is_none() && matches!(msg, super::sse::SseMessage::Data(_)) {
                            first_token = Some(std::time::Instant::now());
                        }
                        // Published BEFORE assembly: a consumer sees the delta
                        // while this read is the only work in flight.
                        publish(&msg, scope, sink);
                        assembler.apply(&msg)?;
                    }
                }
                Err(e) => {
                    if deadline_expired(deadline) {
                        // The configured absolute deadline has actually been
                        // exhausted, so this read failure IS the wall-clock cut:
                        // report the typed deadline transport error so the loop's
                        // deadline check settles it as `WallClockDeadline`.
                        return Err(deadline_exceeded(sent.elapsed().as_millis()));
                    }
                    return Err(ProviderError::stream_reset(e.to_string()));
                }
            }
        }
        for msg in parser.finish() {
            // Published BEFORE assembly: a consumer sees the delta
            // while this read is the only work in flight.
            publish(&msg, scope, sink);
            assembler.apply(&msg)?;
        }
        let mut resp = assembler.finish()?;
        resp.ttft_ms = first_token.map(|t| t.duration_since(sent).as_millis() as u64);
        resp.stream_ms = Some(sent.elapsed().as_millis() as u64);
        Ok(resp)
    }
}

/// IL5/A3: report ONE SSE event's wire delta through the sink, in the same
/// spellings [`StreamAssembler`] reads (`content`, `reasoning_content` with the
/// `reasoning` fallback, `tool_calls[].{id, function.{name, arguments}}`).
///
/// A payload that is not a JSON object, or whose `delta` carries nothing this
/// surface reports, publishes NOTHING: the assembler owns the typed refusal for a
/// malformed chunk. O(size of the event): one `serde_json` parse of a payload the
/// parser already delimited.
fn publish(msg: &super::sse::SseMessage, scope: &ProgressScope, sink: &mut dyn ProgressSink) {
    let super::sse::SseMessage::Data(text) = msg else {
        return;
    };
    let delta = serde_json::from_str::<Value>(text).ok().and_then(|value| {
        value
            .get("choices")?
            .as_array()?
            .first()?
            .get("delta")?
            .as_object()
            .cloned()
    });
    let Some(delta) = delta else {
        return;
    };
    let delta = Value::Object(delta);
    if let Some(text) = delta.get("content").and_then(Value::as_str) {
        emit(sink, scope, ProgressBody::TextDelta { text: text.into() });
    }
    if let Some(text) = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(Value::as_str)
    {
        emit(
            sink,
            scope,
            ProgressBody::ReasoningDelta { text: text.into() },
        );
    }
    let calls = delta.get("tool_calls").and_then(Value::as_array);
    for call in calls.into_iter().flatten() {
        // The id the assembler keys by: the provider's own when it sent one, and
        // the merged index when it did not.
        let index = call.get("index").and_then(Value::as_u64).unwrap_or(0);
        let given = call.get("id").and_then(Value::as_str).unwrap_or_default();
        let call_id = if given.is_empty() {
            format!("#{index}")
        } else {
            given.to_string()
        };
        let function = call.get("function");
        let name = function
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !given.is_empty() || !name.is_empty() {
            let body = ProgressBody::ToolCallStarted {
                call_id: call_id.clone(),
                name: name.into(),
            };
            emit(sink, scope, body);
        }
        if let Some(fragment) = function
            .and_then(|f| f.get("arguments"))
            .and_then(Value::as_str)
        {
            let body = ProgressBody::ToolCallFragment {
                call_id,
                fragment: fragment.into(),
            };
            emit(sink, scope, body);
        }
    }
}

/// One event, keyed from the attempt's shared scope: [`ProviderProgress::new`].
fn emit(sink: &mut dyn ProgressSink, scope: &ProgressScope, body: ProgressBody) {
    sink.on_progress(ProviderProgress::new(scope, body));
}

/// D12/D2: stable marker on the typed transport error a wall-clock deadline cut
/// produces. It reuses the EXISTING [`ProviderError::Transport`] representation —
/// no new variant and no classifier change. The loop's D1 deadline check settles
/// the retried transport class as `CensorReason::WallClockDeadline` on the next
/// `Requesting` step, before any further provider call.
pub const DEADLINE_EXCEEDED: &str = "deadline_exceeded";

/// The typed transport error for a wall-clock cut, carrying the stable marker
/// as a machine-recognizable prefix.
///
/// `pub(crate)`: the D12/D2 acceptance tests that assert the CUT'S REPRESENTATION
/// live in `super::openai_compat_deadline`, beside their own socket fixtures.
pub(crate) fn deadline_exceeded(elapsed_ms: u128) -> ProviderError {
    ProviderError::Transport {
        message: format!("{DEADLINE_EXCEEDED}: wall-clock deadline exceeded after {elapsed_ms}ms"),
    }
}

/// D12/D2: the censor is typed ONLY when the configured ABSOLUTE deadline has
/// actually been exhausted at the moment of failure. `None` (no deadline) and a
/// deadline still in the future both mean the failure is generic and keeps its
/// own typed representation — a connection reset never becomes the censor.
fn deadline_expired(deadline: Option<Instant>) -> bool {
    deadline.is_some_and(|d| Instant::now() >= d)
}

fn map_transport(e: ureq::Error, deadline: Option<Instant>, sent: Instant) -> ProviderError {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            ProviderError::HttpStatus {
                code,
                body: body.chars().take(400).collect(),
            }
        }
        ureq::Error::Transport(t) => {
            if deadline_expired(deadline) {
                // The configured deadline is genuinely exhausted: the transport
                // failure is attributed to the wall-clock cause.
                deadline_exceeded(sent.elapsed().as_millis())
            } else {
                // No deadline, or one still in the future (including the generic
                // 180 s budget firing): this is the generic retryable transport
                // class, NEVER the censor.
                ProviderError::Transport {
                    message: t.to_string(),
                }
            }
        }
    }
}

/// Live smoke tests live in `super::openai_compat_live`; the deadline and
/// transport-class fixtures live in `super::openai_compat_deadline`.
#[cfg(test)]
mod tests {
    use super::super::retry;
    use super::super::WireMessage;
    use super::super::{BoundRefusal, RequestBound};
    use super::*;
    use crate::types::Toolset;
    use std::sync::Mutex;

    /// W38 T1: every construction site in this module NAMES its ceiling. There
    /// is no `Default` for [`RequestBound`] and no spread escape, so a site
    /// that forgot the field would not compile rather than send an unbounded
    /// request.
    const BOUND: RequestBound = RequestBound {
        output_tokens: 8_192,
        reasoning_tokens: 4_096,
    };

    /// XIAOMI_API_KEY is process-global; the two HTTP tests serialize on it.
    static ENV_LOCK: Mutex<()> = Mutex::new(());
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn spec() -> ToolSpec {
        ToolSpec {
            name: "write".into(),
            description: "write a file".into(),
            params: serde_json::json!({"type":"object","properties":{"path":{"type":"string"}}}),
            toolset: Toolset::Coding,
        }
    }

    struct EnvCleanup(&'static str);
    impl Drop for EnvCleanup {
        fn drop(&mut self) {
            std::env::remove_var(self.0);
        }
    }

    fn consume_request(stream: &std::net::TcpStream) {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream);
        let mut length = 0usize;
        let mut line = String::new();
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
            }
        }
        assert!(length <= 65_536);
        // Closing with an unread request body can reset the client's response.
        std::io::Read::read_exact(&mut reader, &mut vec![0; length]).unwrap();
    }

    /// Serve one canned SSE response on a localhost port, writing the body in
    /// several small TCP segments (exercises the streaming read path).
    fn serve_once(body: &'static str) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            consume_request(&stream);
            let mut stream = stream;
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                          Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            stream.write_all(header.as_bytes()).unwrap();
            let mid = body.len() / 3;
            for part in [&body[..mid], &body[mid..2 * mid], &body[2 * mid..]] {
                let chunk = format!("{:x}\r\n{}\r\n", part.len(), part);
                stream.write_all(chunk.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
            stream.write_all(b"0\r\n\r\n").unwrap();
        });
        addr
    }

    /// Accept one request and then hold the socket open WITHOUT ever sending a
    /// response, so the only thing that can end the call is a transport timeout.
    fn serve_silent() -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                loop {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(30));
            drop(stream);
        });
        addr
    }

    #[test]
    fn streams_over_http_with_split_tcp_segments() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hello \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"world\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let addr = serve_once(body);
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, provenance) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        assert_eq!(provenance, "provider=xiaomi source=env:XIAOMI_API_KEY");
        let req = TurnRequest {
            model: model.clone(),
            messages: vec![WireMessage {
                role: "user".into(),
                content: "hi".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            }],
            tools: vec![spec()],
            bound: BOUND,
        };
        let resp = client.stream_turn(&req).expect("stream");
        assert_eq!(resp.content, "hello world");
        assert_eq!(resp.finish, "stop");
        // TTFT is measured on the real read path and is consistent.
        let ttft = resp.ttft_ms.expect("ttft measured on the HTTP path");
        let stream = resp.stream_ms.expect("stream time measured");
        assert!(ttft <= stream, "ttft {ttft}ms > stream {stream}ms");
    }

    #[test]
    fn http_error_status_maps_to_classified_error() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            consume_request(&stream);
            let mut stream = stream;
            stream
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
        });
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, _) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        let req = TurnRequest {
            model,
            messages: Vec::new(),
            tools: Vec::new(),
            bound: BOUND,
        };
        let err = client.stream_turn(&req).expect_err("401");
        assert!(
            matches!(err, ProviderError::HttpStatus { code: 401, .. }),
            "{err:?}"
        );
        assert_eq!(retry::classify(&err), retry::RetryDecision::Fail);
    }

    /// The provider blob is echoed when present and omitted when not: an absent
    /// key is the difference between "no signature" and "empty object".
    #[test]
    fn tool_call_wire_echoes_provider_extra_only_when_present() {
        let plain = tool_call_to_wire(&WireToolCall {
            call_id: "c1".into(),
            name: "shell".into(),
            args: "{}".into(),
            provider_extra: None,
        });
        assert!(plain.get("extra_content").is_none(), "{plain}");
        let signature = json!({"google": {"thought_signature": "sig-abc"}});
        let echoed = tool_call_to_wire(&WireToolCall {
            call_id: "c1".into(),
            name: "shell".into(),
            args: "{}".into(),
            provider_extra: Some(signature.clone()),
        });
        assert_eq!(echoed["extra_content"], signature);
    }

    /// W38 T2: serve one canned SSE response and hand back the request body
    /// AS IT ARRIVED, so the cap assertion reads the bytes on the wire rather
    /// than a value the adapter computed about itself.
    fn serve_once_capturing_body(
        body: &'static str,
    ) -> (std::net::SocketAddr, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut length = 0usize;
            let mut line = String::new();
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse().unwrap();
                    }
                }
            }
            let mut sent = vec![0u8; length];
            std::io::Read::read_exact(&mut reader, &mut sent).unwrap();
            let _ = tx.send(String::from_utf8_lossy(&sent).into_owned());
            let mut stream = stream;
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                          Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            stream.write_all(header.as_bytes()).unwrap();
            let mid = body.len() / 3;
            for part in [&body[..mid], &body[mid..2 * mid], &body[2 * mid..]] {
                let chunk = format!("{:x}\r\n{}\r\n", part.len(), part);
                stream.write_all(chunk.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
            stream.write_all(b"0\r\n\r\n").unwrap();
        });
        (addr, rx)
    }

    /// W38 T2, positive: the declared ceiling reaches the WIRE on every
    /// request, under both spellings the OpenAI-compatible
    /// `chat/completions` surface uses, and the adapter reports `Enforceable`
    /// naming the fields it set.
    ///
    /// Falsifier: `seed-w38-wire-cap-dropped` deletes the two fields from
    /// `build_body`; the received bytes then carry neither, this test reds, and
    /// the capability report names fields the body does not contain.
    #[test]
    fn declared_bound_reaches_the_wire_and_is_reported() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let (addr, sent) = serve_once_capturing_body(body);
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, _) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        let req = TurnRequest {
            model: model.clone(),
            messages: Vec::new(),
            tools: Vec::new(),
            bound: BOUND,
        };
        assert_eq!(
            client.bound_capability(&req),
            BoundCapable::Enforceable {
                fields: OPENAI_COMPAT_BOUND_FIELDS
            }
        );
        client.stream_turn(&req).expect("stream");
        let wire: serde_json::Value = serde_json::from_str(
            &sent
                .recv_timeout(Duration::from_secs(5))
                .expect("request body captured"),
        )
        .expect("wire body is JSON");
        assert_eq!(wire["max_tokens"], json!(BOUND.output_tokens), "{wire}");
        assert_eq!(
            wire["max_completion_tokens"],
            json!(BOUND.completion_ceiling()),
            "{wire}"
        );
        // The declaration is a request, not a comment: it is a legal bound, so
        // the admission core admits it rather than sending an unbounded turn.
        assert_eq!(BOUND.enforceable(&client.bound_capability(&req)), Ok(()));
    }

    /// W38 T2/T3, negative: an adapter with no provider-side ceiling is
    /// `Declined`, the row's label is ADVISORY, and a declared bound against it
    /// is refused as unbounded rather than sent uncapped.
    #[test]
    fn a_declined_capability_is_advisory_and_refuses_the_declaration() {
        let declined = BoundCapable::Declined {
            reason: "this surface has no completion ceiling".into(),
        };
        assert_eq!(declined.label(), "ADVISORY");
        assert_eq!(
            BOUND.enforceable(&declined),
            Err(BoundRefusal::NoProviderCeiling {
                requested: BOUND.output_tokens
            })
        );
    }

    /// CONTROL (IL5/A3), `first_delta_visible_before_provider_release`: the
    /// fixture emits ONE chunk, then holds the response open on a barrier, so
    /// the sink must observe that chunk while the provider call has not
    /// returned. No sleep: the release is sent only after the observation, so
    /// "before the release" is structural; the ceiling is a failure bound.
    ///
    /// Falsifier: disable the sink (`publish` becomes a no-op) and the bounded
    /// wait exhausts, the release is never sent, and this reds with the
    /// provider still blocked in its second read.
    #[test]
    fn first_delta_visible_before_provider_release() {
        const FIRST: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"hello \"}}]}\n\n";
        const TAIL: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"world\"}}]}\n\n\
                            data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
                            data: [DONE]\n\n";
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (addr, release) = serve_hold_then_release(FIRST, TAIL);
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, _) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        let req = TurnRequest {
            model,
            messages: Vec::new(),
            tools: Vec::new(),
            bound: BOUND,
        };
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let observer = seen.clone();
        let worker = std::thread::spawn(move || {
            let scope = ProgressScope::new(0, 1, "t0c1a1");
            let mut sink = SharedLog(observer);
            client.stream_turn_with_progress(&req, &scope, &mut sink)
        });
        let ceiling = Instant::now() + Duration::from_secs(10);
        let first = loop {
            let events = seen.lock().expect("sink lock").clone();
            if let Some(event) = events.iter().find(|event| event.is_text()) {
                break event.clone();
            }
            assert!(
                Instant::now() < ceiling,
                "the sink never observed the first chunk while the provider held the barrier"
            );
            std::thread::yield_now();
        };
        assert_eq!(first.text(), Some("hello "), "{first:?}");
        release.send(()).expect("release the fixture");
        let response = worker.join().expect("provider thread").expect("stream");
        assert_eq!(response.content, "hello world", "the record is unchanged");
    }

    /// A test sink that shares its events with the observing thread, so the
    /// assertion reads what the sink saw while the provider thread was blocked.
    struct SharedLog(std::sync::Arc<std::sync::Mutex<Vec<ProviderProgress>>>);

    impl ProgressSink for SharedLog {
        fn on_progress(&mut self, event: ProviderProgress) {
            self.0.lock().expect("sink lock").push(event);
        }
    }

    /// Serve `first` as one chunked write, then HOLD the response open until
    /// `release` fires. A dropped sender releases too, so a red assertion cannot
    /// leave a thread blocked.
    fn serve_hold_then_release(
        first: &'static str,
        tail: &'static str,
    ) -> (std::net::SocketAddr, std::sync::mpsc::Sender<()>) {
        let (release, hold) = std::sync::mpsc::channel::<()>();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            consume_request(&stream);
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                          Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            stream.write_all(header.as_bytes()).unwrap();
            let chunk = format!("{:x}\r\n{first}\r\n", first.len());
            stream.write_all(chunk.as_bytes()).unwrap();
            stream.flush().unwrap();
            // HOLD: the client's next read blocks here, with one delta delivered.
            let _ = hold.recv();
            let chunk = format!("{:x}\r\n{tail}\r\n", tail.len());
            stream.write_all(chunk.as_bytes()).unwrap();
            stream.write_all(b"0\r\n\r\n").unwrap();
        });
        (addr, release)
    }

    // The live-network smoke tests live in `super::openai_compat_live`, so this
    // file stays under the 1200-line cap while the wire assembly keeps its room.
    // Run them with:
    // `cargo test -p telos-agent --lib -- --ignored providers::openai_compat_live`.

    /// Serve one SSE response and hand back the whole request HEAD and BODY as
    /// they arrived, so a header assertion reads bytes off the socket.
    fn serve_once_capturing_request(
        body: &'static str,
    ) -> (std::net::SocketAddr, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("accept");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let (head, length) = read_head(&mut reader);
            let mut sent = vec![0u8; length];
            std::io::Read::read_exact(&mut reader, &mut sent).unwrap();
            let _ = tx.send(format!("{head}{}", String::from_utf8_lossy(&sent)));
            let mut stream = stream;
            let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                          Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            stream.write_all(header.as_bytes()).unwrap();
            let mid = body.len() / 3;
            for part in [&body[..mid], &body[mid..2 * mid], &body[2 * mid..]] {
                let chunk = format!("{:x}\r\n{}\r\n", part.len(), part);
                stream.write_all(chunk.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
            stream.write_all(b"0\r\n\r\n").unwrap();
        });
        (addr, rx)
    }

    /// Read the request head lines and the declared body length.
    fn read_head(reader: &mut impl BufRead) -> (String, usize) {
        let mut head = String::new();
        let mut line = String::new();
        let mut length = 0usize;
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
            }
            head.push_str(&line);
        }
        (head, length)
    }

    /// One request line as received, lowercased name → value.
    fn wire_header(head: &str, name: &str) -> Option<String> {
        head.lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim().to_string())
    }

    /// Build the loop's stable prefix (system prompt + discovered instructions
    /// + the frozen tool set) followed by one turn's worth of tail.
    fn cache_turn(instructions: &str) -> TurnRequest {
        TurnRequest {
            model: ModelRef::parse("opencode/space-bunny-free").expect("ref"),
            messages: vec![
                WireMessage {
                    role: "system".into(),
                    content: "SYSTEM".into(),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                },
                WireMessage {
                    role: "system".into(),
                    content: instructions.into(),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                },
                WireMessage {
                    role: "user".into(),
                    content: "q".into(),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                },
            ],
            tools: vec![spec()],
            bound: BOUND,
        }
    }

    const CACHE_SSE: &str = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n",
    );

    /// Requirement (3): the generic transport budget is DISTINCT from the censor.
    /// A transport timeout that fires while the installed deadline is still in
    /// the future maps to the generic transport class (the budget is shrunk from
    /// the 180 s default here only to keep the test quick — the mapping is the
    /// same).
    #[test]
    fn generic_transport_timeout_is_distinct_from_the_censor() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let addr = serve_silent();
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, _) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        client.timeout = Duration::from_millis(300);
        client.set_wall_clock_deadline(Some(Instant::now() + Duration::from_secs(60)));
        let req = TurnRequest {
            model,
            messages: Vec::new(),
            tools: Vec::new(),
            bound: BOUND,
        };
        let start = Instant::now();
        let err = client
            .stream_turn(&req)
            .expect_err("silent provider must time out");
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "budget not absolute"
        );
        assert!(
            !matches!(&err, ProviderError::Transport { message } if message.starts_with(DEADLINE_EXCEEDED)),
            "generic transport timeout collapsed into the censor: {err:?}"
        );
        assert!(
            matches!(&err, ProviderError::Transport { .. }),
            "generic transport timeout lost its own typed class: {err:?}"
        );
    }

    /// D12/D2 gate (c): a normal streamed response under a GENEROUS (unexhausted)
    /// deadline still succeeds; installing a deadline must not perturb the happy
    /// path.
    #[test]
    fn normal_response_under_generous_deadline_succeeds() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hello \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"world\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let addr = serve_once(body);
        let model = ModelRef::parse("xiaomi/mimo-7b").expect("ref");
        let ctx = EndpointCtx {
            xiaomi_base_url: Some(format!("http://{}", addr)),
            ..Default::default()
        };
        let _x = EnvCleanup("XIAOMI_API_KEY");
        std::env::set_var("XIAOMI_API_KEY", "test-key");
        let (mut client, _) =
            OpenAiCompat::connect(&model, &ctx, &ResolverOptIn::default()).expect("connect");
        client.set_wall_clock_deadline(Some(Instant::now() + Duration::from_secs(60)));
        let req = TurnRequest {
            model,
            messages: vec![WireMessage {
                role: "user".into(),
                content: "hi".into(),
                tool_calls: Vec::new(),
                tool_call_id: None,
            }],
            tools: Vec::new(),
            bound: BOUND,
        };
        let resp = client
            .stream_turn(&req)
            .expect("generous deadline must not cut");
        assert_eq!(resp.content, "hello world");
        assert_eq!(resp.finish, "stop");
    }

    /// COST-CACHE-EMIT control, POSITIVE: a request for a gateway-affinity model
    /// carries that vendor's own cache header ON THE WIRE, valued with the wire
    /// lineage of the stable prefix, while the gateway route's hard-coded URL is
    /// pointed at a local listener for the assertion.
    ///
    /// The request goes through the real `stream_turn`, so nothing but the
    /// adapter sets that header. Falsifier: delete the
    /// `cache_wire::with_cache_headers` line in `stream_turn_with_progress` (or
    /// make `with_cache_headers` ignore its hint) and the received head carries
    /// no `x-opencode-session`: this test reds.
    #[test]
    fn the_cache_hint_reaches_the_wire_for_a_cache_classed_model() {
        let (addr, sent) = serve_once_capturing_request(CACHE_SSE);
        let model = ModelRef::parse("opencode/space-bunny-free").expect("ref");
        // The Zen route is a fixed https URL; the test redirects the SPEC only,
        // which is what production configures per provider elsewhere.
        let spec = provider_spec("opencode", &EndpointCtx::default()).expect("spec");
        let mut client = OpenAiCompat {
            spec: ProviderSpec {
                url: format!("http://{addr}/chat/completions"),
                ..spec
            },
            model: model.clone(),
            credential: Resolved {
                key: String::new(),
                source: "none".into(),
            },
            timeout: Duration::from_secs(5),
            wall_clock_deadline: None,
        };
        let req = cache_turn("INSTRUCTIONS");
        let expected = cache_wire::lineage_for(&req);
        client.stream_turn(&req).expect("stream");
        let wire = sent
            .recv_timeout(Duration::from_secs(5))
            .expect("request captured");
        assert_eq!(
            wire_header(&wire, "x-opencode-session"),
            Some(expected.clone()),
            "the vendor's cache header carries this request's wire lineage:\n{wire}"
        );
        assert!(
            wire_header(&wire, "prompt_cache_key").is_none(),
            "Intent MUST NOT send the vendor prompt_cache_key:\n{wire}"
        );
        // The tail changed between turns must not move the lineage, or the
        // gateway would route each turn elsewhere and the prefix would never
        // be reused.
        let mut next = req.clone();
        next.messages.push(WireMessage {
            role: "user".into(),
            content: "a later question".into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
        });
        assert_eq!(expected, cache_wire::lineage_for(&next));
    }

    /// COST-CACHE-EMIT control, NEGATIVE: a model whose cache class has no
    /// field on the `chat/completions` surface carries NONE. `xiaomi` is the
    /// stateful class with no response id on this route, `deepseek` caches its
    /// prefix automatically, and the body gains no `cache_control`.
    #[test]
    fn a_model_without_a_wire_cache_field_carries_none() {
        for (model_ref, base) in [("xiaomi/mimo-7b", true), ("deepseek/deepseek-chat", false)] {
            let (addr, sent) = serve_once_capturing_request(CACHE_SSE);
            let model = ModelRef::parse(model_ref).expect("ref");
            let ctx = EndpointCtx {
                xiaomi_base_url: Some(format!("http://{addr}")),
                ..Default::default()
            };
            let spec = provider_spec(&model.provider, &ctx).expect("spec");
            let url = if base {
                spec.url.clone()
            } else {
                format!("http://{addr}/chat/completions")
            };
            let mut client = OpenAiCompat {
                spec: ProviderSpec { url, ..spec },
                model: model.clone(),
                credential: Resolved {
                    key: String::new(),
                    source: "none".into(),
                },
                timeout: Duration::from_secs(5),
                wall_clock_deadline: None,
            };
            let mut req = cache_turn("INSTRUCTIONS");
            req.model = model;
            client.stream_turn(&req).expect("stream");
            let wire = sent
                .recv_timeout(Duration::from_secs(5))
                .expect("request captured");
            for name in ["x-opencode-session", "x-session-cache", "prompt_cache_key"] {
                assert!(
                    wire_header(&wire, name).is_none(),
                    "{model_ref} must not send {name}:\n{wire}"
                );
            }
            let body = wire
                .split_once("\r\n\r\n")
                .map(|(_, b)| b)
                .unwrap_or_default();
            let parsed: serde_json::Value =
                serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
            assert!(
                parsed.get("previous_response_id").is_none()
                    && parsed.get("cache_control").is_none(),
                "{model_ref} must gain no cache field in the body: {parsed}"
            );
        }
    }
}
