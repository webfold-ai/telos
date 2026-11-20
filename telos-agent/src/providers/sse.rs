//! The incremental SSE parser and the delta assembler (T1).
//!
//! Both are byte-oriented on purpose: network reads and recorded fixtures are
//! split at arbitrary offsets, and the parse result MUST NOT depend on where
//! the splits fell (the T2 chunk-split property). The same parser serves the
//! real HTTP client and the mock provider.

use serde_json::Value;

use super::retry::ProviderError;
use super::TurnResponse;
use crate::types::ToolCall;

/// One extracted SSE event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SseMessage {
    /// A `data:` payload (JSON text, unvalidated at this layer).
    Data(String),
    /// `data: [DONE]`.
    Done,
}

/// Incremental byte-level SSE parser. Feed it arbitrary chunks; it emits
/// complete events as they close (blank-line separated).
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed bytes; returns every event completed by this feed.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<SseMessage> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some((end, sep_len)) = self.next_event_end() {
            let block: Vec<u8> = self.buf.drain(..end + sep_len).collect();
            if let Some(msg) = parse_block(&block[..end]) {
                out.push(msg);
            }
        }
        out
    }

    /// Flush at EOF: a trailing event without its closing blank line is still
    /// delivered (real streams close right after the last payload).
    pub fn finish(&mut self) -> Vec<SseMessage> {
        let block = std::mem::take(&mut self.buf);
        if block.is_empty() {
            return Vec::new();
        }
        match parse_block(&block) {
            Some(msg) => vec![msg],
            None => Vec::new(),
        }
    }

    /// (offset of event end, separator length) for the earliest of `\n\n`
    /// and `\r\n\r\n`.
    fn next_event_end(&self) -> Option<(usize, usize)> {
        let lf = find(&self.buf, b"\n\n").map(|i| (i, 2));
        let crlf = find(&self.buf, b"\r\n\r\n").map(|i| (i, 4));
        match (lf, crlf) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Parse one complete event block into a message. Comment-only or field-only
/// blocks (no data) are ignored (`None`).
fn parse_block(block: &[u8]) -> Option<SseMessage> {
    let text = std::str::from_utf8(block).ok()?;
    let mut data: Vec<&str> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("data:") {
            // exactly one optional leading space per the SSE grammar
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            data.push(rest);
        }
        // other fields (event:, id:, retry:) are not part of our contract
    }
    if data.is_empty() {
        return None;
    }
    let joined = data.join("\n");
    if joined == "[DONE]" {
        Some(SseMessage::Done)
    } else {
        Some(SseMessage::Data(joined))
    }
}

/// Folds parsed SSE data payloads into one assembled response. Fragmented
/// `tool_calls` deltas are merged by their `index`; argument shards are
/// concatenated in arrival order.
#[derive(Default)]
pub struct StreamAssembler {
    content: String,
    tool_calls: Vec<ToolCallAcc>,
    finish: Option<String>,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    reasoning_tokens: Option<u64>,
    cache_read_tokens: Option<u64>,
    cache_write_tokens: Option<u64>,
    cost_usd: Option<String>,
    /// W27 T4: accumulated reasoning deltas (`reasoning_content`, DeepSeek
    /// spelling; `reasoning` fallback). Empty means the provider emitted none.
    reasoning: String,
    saw_done: bool,
}

#[derive(Default)]
struct ToolCallAcc {
    id: Option<String>,
    name: Option<String>,
    args: String,
    /// Provider-specific blob echoed back with the tool result (Vertex/Gemini 3
    /// `extra_content`); captured verbatim, never interpreted.
    extra: Option<serde_json::Value>,
}

impl StreamAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply one SSE message. A data payload that is not a JSON object is a
    /// [`ProviderError::Malformed`] — chunks are never silently dropped.
    pub fn apply(&mut self, msg: &SseMessage) -> Result<(), ProviderError> {
        match msg {
            SseMessage::Done => {
                self.saw_done = true;
                Ok(())
            }
            SseMessage::Data(text) => self.apply_data(text),
        }
    }

    fn apply_data(&mut self, text: &str) -> Result<(), ProviderError> {
        let v: Value = serde_json::from_str(text).map_err(|e| ProviderError::Malformed {
            message: format!("chunk is not valid JSON ({e}): {}", excerpt(text)),
        })?;
        let obj = v.as_object().ok_or_else(|| ProviderError::Malformed {
            message: format!("chunk is not a JSON object: {}", excerpt(text)),
        })?;
        if let Some(usage) = obj.get("usage").and_then(Value::as_object) {
            let cached = usage
                .get("prompt_tokens_details")
                .and_then(|d| d.get("cached_tokens"))
                .and_then(Value::as_u64)
                .or_else(|| usage.get("cache_read_input_tokens").and_then(Value::as_u64))
                .or_else(|| usage.get("cache_read_tokens").and_then(Value::as_u64))
                .or_else(|| usage.get("prompt_cache_hit_tokens").and_then(Value::as_u64));
            // The buckets are disjoint: when the vendor reports a cached
            // subtotal inside `prompt_tokens`, the uncached input is the rest.
            self.input_tokens = usage
                .get("prompt_tokens")
                .and_then(Value::as_u64)
                .map(|prompt| prompt.saturating_sub(cached.unwrap_or(0)))
                .or(self.input_tokens);
            self.output_tokens = usage
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .or(self.output_tokens);
            self.cache_read_tokens = cached.or(self.cache_read_tokens);
            self.cache_write_tokens = usage
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
                .or_else(|| usage.get("cache_write_tokens").and_then(Value::as_u64))
                .or(self.cache_write_tokens);
            self.reasoning_tokens = usage
                .get("completion_tokens_details")
                .and_then(|d| d.get("reasoning_tokens"))
                .and_then(Value::as_u64)
                .or_else(|| usage.get("reasoning_tokens").and_then(Value::as_u64))
                .or(self.reasoning_tokens);
            let reported_cost = usage.get("cost").and_then(|c| match c {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            });
            if reported_cost.is_some() {
                self.cost_usd = reported_cost;
            }
        }
        let Some(choices) = obj.get("choices").and_then(Value::as_array) else {
            // Keep-alive chunks with no choices are legal.
            return Ok(());
        };
        let Some(first) = choices.first() else {
            return Ok(());
        };
        if let Some(finish) = first.get("finish_reason").and_then(Value::as_str) {
            self.finish = Some(finish.to_string());
        }
        if let Some(delta) = first.get("delta") {
            self.apply_delta(delta)?;
        }
        Ok(())
    }

    fn apply_delta(&mut self, delta: &Value) -> Result<(), ProviderError> {
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            self.content.push_str(text);
        }
        // W27 T4: collapsed reasoning metadata. `reasoning_content` is the
        // DeepSeek-family spelling; `reasoning` is the compatible fallback.
        if let Some(text) = delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .and_then(Value::as_str)
        {
            self.reasoning.push_str(text);
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for call in calls {
                let index = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                while self.tool_calls.len() <= index {
                    self.tool_calls.push(ToolCallAcc::default());
                }
                let acc = &mut self.tool_calls[index];
                if let Some(id) = call.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        acc.id = Some(id.to_string());
                    }
                }
                if let Some(function) = call.get("function") {
                    if let Some(name) = function.get("name").and_then(Value::as_str) {
                        if !name.is_empty() {
                            acc.name = Some(name.to_string());
                        }
                    }
                    if let Some(args) = function.get("arguments").and_then(Value::as_str) {
                        acc.args.push_str(args);
                    }
                }
                if let Some(extra) = call.get("extra_content") {
                    acc.extra = Some(extra.clone());
                }
            }
        }
        Ok(())
    }

    /// Finish assembling. A stream that produced neither content nor tool
    /// calls and never saw `[DONE]` closed early. A tool call whose
    /// accumulated `arguments` is not JSON (or that never carried a name) is a
    /// [`ProviderError::Malformed`] carrying the raw fragment — the model's
    /// arguments are never silently replaced with `{}` or an empty name.
    pub fn finish(self) -> Result<TurnResponse, ProviderError> {
        let mut calls = Vec::new();
        let mut provider_call_extra = std::collections::BTreeMap::new();
        for (i, acc) in self.tool_calls.into_iter().enumerate() {
            let id = acc.id.clone().unwrap_or_else(|| format!("call_{i}"));
            let name =
                acc.name
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| ProviderError::Malformed {
                        message: format!("tool call {i} has no function name"),
                    })?;
            let args = if acc.args.trim().is_empty() {
                serde_json::json!({})
            } else {
                serde_json::from_str(&acc.args).map_err(|e| ProviderError::Malformed {
                    message: format!(
                        "tool call {i} arguments are not valid JSON ({e}): {}",
                        excerpt(&acc.args)
                    ),
                })?
            };
            if let Some(extra) = acc.extra {
                provider_call_extra.insert(id.clone(), extra);
            }
            calls.push(ToolCall {
                call_id: id,
                name,
                args,
            });
        }
        let empty = self.content.is_empty() && calls.is_empty();
        if empty && !self.saw_done && self.finish.is_none() {
            return Err(ProviderError::closed_early());
        }
        let reasoning = if self.reasoning.trim().is_empty() {
            None
        } else {
            let body: Vec<String> = self
                .reasoning
                .lines()
                .map(str::to_string)
                .filter(|l| !l.trim().is_empty())
                .collect();
            Some(crate::types::Reasoning {
                lines: body.len() as u64,
                tokens: None,
                body,
            })
        };
        Ok(TurnResponse {
            content: self.content,
            tool_calls: calls,
            finish: self.finish.unwrap_or_else(|| "stop".into()),
            usage: super::Usage {
                input_tokens: self.input_tokens,
                output_tokens: self.output_tokens,
                reasoning_tokens: self.reasoning_tokens,
                cache_read_tokens: self.cache_read_tokens,
                cache_write_tokens: self.cache_write_tokens,
                cost_usd: self.cost_usd,
            },
            // The assembler does not measure time; the transport adapter does.
            ttft_ms: None,
            stream_ms: None,
            reasoning,
            provider_call_extra,
        })
    }
}

fn excerpt(s: &str) -> String {
    const MAX: usize = 120;
    if s.len() <= MAX {
        return s.to_string();
    }
    let mut end = MAX;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// Parse a complete recorded SSE stream body in one shot.
pub fn parse_stream(body: &str) -> Result<TurnResponse, ProviderError> {
    let mut parser = SseParser::new();
    let mut assembler = StreamAssembler::new();
    for msg in parser.feed(body.as_bytes()) {
        assembler.apply(&msg)?;
    }
    for msg in parser.finish() {
        assembler.apply(&msg)?;
    }
    assembler.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic splitmix64: reproducible "random" splits.
    pub struct Rng(pub u64);
    impl Rng {
        pub fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            z ^ (z >> 31)
        }
        pub fn below(&mut self, bound: usize) -> usize {
            if bound == 0 {
                0
            } else {
                (self.next() % bound as u64) as usize
            }
        }
    }

    /// Split `bytes` at random offsets and feed the parser chunk by chunk.
    fn parse_with_splits(bytes: &[u8], seed: u64) -> Result<TurnResponse, ProviderError> {
        let mut parser = SseParser::new();
        let mut assembler = StreamAssembler::new();
        let mut rng = Rng(seed);
        let mut rest = bytes;
        while !rest.is_empty() {
            let cut = 1 + rng.below(7);
            let (chunk, tail) = rest.split_at(cut.min(rest.len()));
            for msg in parser.feed(chunk) {
                assembler.apply(&msg)?;
            }
            rest = tail;
        }
        for msg in parser.finish() {
            assembler.apply(&msg)?;
        }
        assembler.finish()
    }

    const RECORDED: &str = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"I will \"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"use the tool.\"},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_a\",\"type\":\"function\",\"function\":{\"name\":\"write\",\"arguments\":\"{\\\"path\\\":\"}}]},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"greet.txt\\\",\\\"content\\\":\\\"hi\\\"}\"}}]},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":1,\"id\":\"call_b\",\"function\":{\"name\":\"bash\",\"arguments\":\"{}\"}}]},\"finish_reason\":null}]}\n\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}],\"usage\":{\"prompt_tokens\":31,\"completion_tokens\":9}}\n\n",
        "data: [DONE]\n\n",
    );

    #[test]
    fn assembles_content_parallel_tool_calls_and_usage() {
        let r = parse_stream(RECORDED).expect("parse");
        assert_eq!(r.content, "I will use the tool.");
        assert_eq!(r.finish, "tool_calls");
        assert_eq!(r.tool_calls.len(), 2);
        assert_eq!(r.tool_calls[0].name, "write");
        assert_eq!(
            r.tool_calls[0].args,
            serde_json::json!({"path": "greet.txt", "content": "hi"})
        );
        assert_eq!(r.tool_calls[0].call_id, "call_a");
        assert_eq!(r.tool_calls[1].name, "bash");
        assert_eq!(r.usage.input_tokens, Some(31));
        assert_eq!(r.usage.output_tokens, Some(9));
        assert_eq!(r.usage.cache_read_tokens, None, "unknown is not zero");
    }

    /// Vertex/Gemini 3 carries an opaque thinking signature on the tool call and
    /// rejects the next request when it is not echoed back. The harness captures
    /// it verbatim, keyed by call id.
    #[test]
    fn captures_provider_extra_content_for_echo() {
        let r = parse_stream(concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,",
            "\"id\":\"call_z\",\"type\":\"function\",",
            "\"extra_content\":{\"google\":{\"thought_signature\":\"sig-abc\"}},",
            "\"function\":{\"name\":\"shell\",\"arguments\":\"{}\"}}]}",
            ",\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n",
        ))
        .expect("parse");
        assert_eq!(r.tool_calls.len(), 1);
        assert_eq!(
            r.provider_call_extra
                .get("call_z")
                .map(|v| &v["google"]["thought_signature"]),
            Some(&serde_json::json!("sig-abc")),
        );
    }

    /// A stream that carries no provider blob leaves the map empty — absent is
    /// not an empty object the wire should start sending.
    #[test]
    fn no_provider_extra_is_an_empty_map() {
        let r = parse_stream(RECORDED).expect("parse");
        assert!(r.provider_call_extra.is_empty());
    }

    #[test]
    fn assembles_cache_reasoning_and_cost_usage_additively() {
        let body = concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"ok\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],",
            "\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":50,",
            "\"prompt_tokens_details\":{\"cached_tokens\":400},",
            "\"cache_creation_input_tokens\":100,\"reasoning_tokens\":7,\"cost\":\"0.000123\"}}\n\n",
            "data: [DONE]\n\n",
        );
        let r = parse_stream(body).expect("parse");
        assert_eq!(r.usage.input_tokens, Some(600), "1000 prompt - 400 cached");
        assert_eq!(r.usage.output_tokens, Some(50));
        assert_eq!(r.usage.cache_read_tokens, Some(400));
        assert_eq!(r.usage.cache_write_tokens, Some(100));
        assert_eq!(r.usage.reasoning_tokens, Some(7));
        assert_eq!(r.usage.cost_usd.as_deref(), Some("0.000123"));
    }

    #[test]
    fn random_byte_splits_produce_identical_responses() {
        let whole = parse_stream(RECORDED).expect("parse whole");
        for seed in 0..64u64 {
            let split = parse_with_splits(RECORDED.as_bytes(), seed).expect("parse split");
            assert_eq!(split, whole, "seed {seed} drifted");
        }
    }

    #[test]
    fn multibyte_characters_split_across_chunks_survive() {
        let body =
            "data: {\"choices\":[{\"delta\":{\"content\":\"héllo→世界\"}}]}\n\ndata: [DONE]\n\n";
        // random splits
        for seed in 0..32u64 {
            let r = parse_with_splits(body.as_bytes(), seed).expect("parse");
            assert_eq!(r.content, "héllo→世界", "seed {seed}");
        }
        // and every single-byte prefix boundary (hits UTF-8 seams deterministically)
        for cut in 1..body.len() {
            let mut parser = SseParser::new();
            let mut assembler = StreamAssembler::new();
            for msg in parser.feed(&body.as_bytes()[..cut]) {
                assembler.apply(&msg).expect("apply");
            }
            for msg in parser.feed(&body.as_bytes()[cut..]) {
                assembler.apply(&msg).expect("apply");
            }
            for msg in parser.finish() {
                assembler.apply(&msg).expect("apply");
            }
            let r = assembler.finish().expect("finish");
            assert_eq!(r.content, "héllo→世界", "cut at {cut}");
        }
    }

    #[test]
    fn crlf_separators_and_comments_are_handled() {
        let body = ": keep-alive\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\r\n\r\ndata: [DONE]\r\n\r\n";
        let r = parse_stream(body).expect("parse");
        assert_eq!(r.content, "ok");
    }

    #[test]
    fn multi_line_data_payloads_join_with_newline() {
        let mut parser = SseParser::new();
        let msgs = parser.feed(b"data: line1\ndata: line2\n\n");
        assert_eq!(msgs, vec![SseMessage::Data("line1\nline2".into())]);
    }

    #[test]
    fn malformed_chunk_is_a_typed_error_not_a_skip() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: {\"choices\":[{\"delta\":\n\n";
        let err = parse_stream(body).expect_err("must fail");
        match err {
            ProviderError::Malformed { message } => {
                assert!(message.contains("not valid JSON"), "{message}")
            }
            other => panic!("expected Malformed, got {other:?}"),
        }
    }

    #[test]
    fn non_object_chunk_is_malformed() {
        let err = parse_stream("data: [1,2,3]\n\n").expect_err("must fail");
        assert!(matches!(err, ProviderError::Malformed { .. }));
    }

    #[test]
    fn unparseable_accumulated_arguments_are_malformed() {
        // The envelope is valid; the concatenated `arguments` is not JSON.
        let body = concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,",
            "\"id\":\"c\",\"type\":\"function\",\"function\":{\"name\":\"write\",",
            "\"arguments\":\"{\\\"path\\\": \"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,",
            "\"function\":{\"arguments\":\"oops}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let err = parse_stream(body).expect_err("must fail");
        match err {
            ProviderError::Malformed { message } => {
                assert!(message.contains("arguments"), "{message}");
                assert!(message.contains("oops"), "raw fragment missing: {message}");
            }
            other => panic!("expected Malformed, got {other:?}"),
        }
    }

    #[test]
    fn tool_call_without_a_name_is_malformed_not_empty() {
        let body = concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,",
            "\"id\":\"c\",\"type\":\"function\",\"function\":{\"arguments\":\"{}\"}}]},",
            "\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let err = parse_stream(body).expect_err("nameless call must fail");
        assert!(
            matches!(err, ProviderError::Malformed { ref message } if message.contains("name")),
            "{err:?}"
        );
    }

    #[test]
    fn empty_arguments_is_a_legal_no_arg_call() {
        let body = concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"tool_calls\":[{\"index\":0,",
            "\"id\":\"c\",\"type\":\"function\",\"function\":{\"name\":\"think\",",
            "\"arguments\":\"\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let r = parse_stream(body).expect("no-arg call parses");
        assert_eq!(r.tool_calls[0].name, "think");
        assert_eq!(r.tool_calls[0].args, serde_json::json!({}));
    }

    #[test]
    fn stream_that_never_produced_anything_closes_early() {
        let err = parse_stream(": only comments\n\n").expect_err("empty stream");
        assert_eq!(err, ProviderError::closed_early());
    }

    #[test]
    fn missing_trailing_blank_line_is_flushed() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"tail\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}";
        let r = parse_stream(body).expect("flushed tail");
        assert_eq!(r.content, "tail");
        assert_eq!(r.finish, "stop");
    }
}
