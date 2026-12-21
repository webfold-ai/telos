//! Streaming ATIF v2.0 event-log writer (`.atif-e.jsonl`).

use std::collections::BTreeMap;
use std::io::Write;

use serde_json::{json, Map, Value};

use super::{
    build_canonical_action, format_rfc3339_utc_ms, inner_extensions, map_compaction,
    map_finish_reason, meta_record, normalize_arguments_object, normalize_step_metrics,
    redact_json_value, redact_str, turn_input_content, write_ndjson_line, AtifExportOptions,
    TraceAccumulator, TELOS_EXTENSION_NAMESPACE,
};
use crate::types::{
    AgentError, AssistantMessage, CompactionEvent, ErrorRaised, Event, EventKind, RequestEvent,
    ResponseEvent, ToolCallRequested, ToolResultAppended, EVENT_SCHEMA_VERSION,
};

/// Streaming ATIF v2.0 event-log writer (`.atif-e.jsonl`).
pub struct AtifEventWriter<W: Write> {
    writer: W,
    opts: AtifExportOptions,
    acc: TraceAccumulator,
    next_atif_seq: u64,
    session_emitted: bool,
    pending_request: Option<RequestEvent>,
    pending_response: Option<(ResponseEvent, i64)>,
    retries_seen: u64,
    active_response_id: Option<String>,
    active_response_has_msg: bool,
    active_response_observed: bool,
    action_telos: BTreeMap<String, Map<String, Value>>,
}

impl<W: Write> AtifEventWriter<W> {
    /// Create a streaming ATIF v2.0 writer and immediately emit the line-1 `meta` record.
    pub fn new(mut writer: W, options: AtifExportOptions) -> Result<Self, AgentError> {
        options.validate()?;
        write_ndjson_line(&mut writer, &meta_record("events", &options, None))?;
        Ok(Self {
            writer,
            opts: options,
            acc: TraceAccumulator::default(),
            next_atif_seq: 0,
            session_emitted: false,
            pending_request: None,
            pending_response: None,
            retries_seen: 0,
            active_response_id: None,
            active_response_has_msg: false,
            active_response_observed: false,
            action_telos: BTreeMap::new(),
        })
    }

    fn emit_event(
        &mut self,
        is_session: bool,
        timestamp_ms: i64,
        response_id: Option<&str>,
        payload_key: &str,
        payload: Value,
    ) -> Result<(), AgentError> {
        self.next_atif_seq += 1;
        let seq = self.next_atif_seq;
        let mut ev = Map::new();
        ev.insert("event_id".into(), Value::String(format!("ev-{seq}")));
        ev.insert("seq".into(), json!(seq));
        ev.insert(
            "timestamp".into(),
            Value::String(format_rfc3339_utc_ms(timestamp_ms)),
        );
        if let Some(rid) = response_id {
            ev.insert("response_id".into(), Value::String(rid.to_string()));
        }
        ev.insert(payload_key.into(), payload);

        let mut rec = Map::new();
        rec.insert("type".into(), Value::String("event".into()));
        rec.insert(
            "session_id".into(),
            Value::String(self.acc.effective_session_id()),
        );
        if !is_session {
            rec.insert(
                "trajectory_id".into(),
                Value::String(self.acc.effective_trajectory_id()),
            );
        }
        rec.insert("event".into(), Value::Object(ev));
        write_ndjson_line(&mut self.writer, &Value::Object(rec))
    }

    fn emit_extension(&mut self, data: Value) -> Result<(), AgentError> {
        let rec = json!({
            "type": "extension",
            "session_id": self.acc.effective_session_id(),
            "trajectory_id": self.acc.effective_trajectory_id(),
            "extension": {
                "namespace": TELOS_EXTENSION_NAMESPACE,
                "data": data,
            }
        });
        write_ndjson_line(&mut self.writer, &rec)
    }

    fn ensure_session_started(&mut self, wall_ms: i64) -> Result<(), AgentError> {
        if self.session_emitted {
            return Ok(());
        }
        self.session_emitted = true;
        let mut session = Map::new();
        if let Some(title) = &self.acc.title {
            session.insert("title".into(), Value::String(title.clone()));
        }
        let mut sess_telos = Map::new();
        sess_telos.insert("event_schema_version".into(), json!(EVENT_SCHEMA_VERSION));
        if let Some(ext) = inner_extensions(&self.opts, sess_telos) {
            session.insert("extensions".into(), ext);
        }
        self.emit_event(true, wall_ms, None, "session", Value::Object(session))?;

        let mut traj = Map::new();
        traj.insert("status".into(), Value::String("running".into()));
        traj.insert("agent".into(), self.acc.build_agent_metadata(&self.opts));
        if let Some(envs) = self.acc.build_environments() {
            traj.insert("environments".into(), envs);
        }
        if let Some(ext) = inner_extensions(&self.opts, self.acc.trajectory_telos_ext(&self.opts)) {
            traj.insert("extensions".into(), ext);
        }
        self.emit_event(false, wall_ms, None, "trajectory", Value::Object(traj))
    }

    fn take_response_metrics(&mut self, rid: &str) -> Option<(Value, &'static str)> {
        let (resp, _) = self.pending_response.take()?;
        let norm = normalize_step_metrics(
            self.pending_request.as_ref(),
            &resp,
            self.retries_seen,
            Some(rid),
        );
        self.pending_request = None;
        self.retries_seen = 0;
        Some((norm.value, map_finish_reason(&resp.finish_reason)))
    }

    fn flush_pending_response(&mut self) -> Result<(), AgentError> {
        let Some((resp, wall_ms)) = self.pending_response.take() else {
            return Ok(());
        };
        let rid = self
            .active_response_id
            .clone()
            .unwrap_or_else(|| self.acc.alloc_response_id());
        let norm = normalize_step_metrics(
            self.pending_request.as_ref(),
            &resp,
            self.retries_seen,
            Some(&rid),
        );
        self.pending_request = None;
        self.retries_seen = 0;
        let mut step = Map::new();
        step.insert("source".into(), Value::String("agent".into()));
        step.insert(
            "stop_reason".into(),
            Value::String(map_finish_reason(&resp.finish_reason).into()),
        );
        step.insert("metrics".into(), norm.value);
        let mut telos = Map::new();
        telos.insert("turn".into(), json!(resp.turn));
        if let Some(ext) = inner_extensions(&self.opts, telos) {
            step.insert("extensions".into(), ext);
        }
        self.emit_event(false, wall_ms, Some(&rid), "step", Value::Object(step))
    }

    fn reset_active_response(&mut self) {
        self.active_response_id = None;
        self.active_response_has_msg = false;
        self.active_response_observed = false;
    }

    fn ensure_action_declared(
        &mut self,
        call_id: &str,
        fallback_name: &str,
        meta: (u64, u64, i64, bool),
    ) -> Result<String, AgentError> {
        let (turn, seq, wall_ms, synthetic) = meta;
        if let Some(aid) = self.acc.lookup_action_id(call_id) {
            return Ok(aid);
        }
        let aid = self.acc.alloc_action_id(call_id);
        let rid = self
            .active_response_id
            .clone()
            .unwrap_or_else(|| self.acc.alloc_response_id());
        self.active_response_id = Some(rid.clone());
        let mut atelos = Map::new();
        atelos.insert("call_id".into(), Value::String(call_id.to_string()));
        atelos.insert("raw_name".into(), Value::String(fallback_name.to_string()));
        atelos.insert("turn".into(), json!(turn));
        atelos.insert("seq".into(), json!(seq));
        if synthetic {
            atelos.insert("synthetic".into(), Value::Bool(true));
        }
        let mut act = Map::new();
        act.insert("action_id".into(), Value::String(aid.clone()));
        act.insert("type".into(), Value::String("tool".into()));
        act.insert("name".into(), Value::String(fallback_name.to_string()));
        act.insert(
            "start_time".into(),
            Value::String(format_rfc3339_utc_ms(wall_ms)),
        );
        if let Some(ext) = inner_extensions(&self.opts, atelos.clone()) {
            act.insert("extensions".into(), ext);
        }
        self.action_telos.insert(aid.clone(), atelos);

        let mut step = Map::new();
        step.insert("source".into(), Value::String("agent".into()));
        step.insert(
            "content".into(),
            json!([{ "type": "action", "action_id": aid }]),
        );
        step.insert("actions".into(), Value::Array(vec![Value::Object(act)]));
        let mut step_telos = Map::new();
        step_telos.insert("seq".into(), json!(seq));
        step_telos.insert("turn".into(), json!(turn));
        if let Some(ext) = inner_extensions(&self.opts, step_telos) {
            step.insert("extensions".into(), ext);
        }
        self.emit_event(false, wall_ms, Some(&rid), "step", Value::Object(step))?;
        Ok(aid)
    }

    fn write_assistant_message(
        &mut self,
        msg: &AssistantMessage,
        seq: u64,
        wall_ms: i64,
    ) -> Result<(), AgentError> {
        self.ensure_session_started(wall_ms)?;
        if self.active_response_id.is_none()
            || self.active_response_has_msg
            || self.active_response_observed
        {
            self.reset_active_response();
            self.active_response_id = Some(self.acc.alloc_response_id());
        }
        let rid = self
            .active_response_id
            .clone()
            .unwrap_or_else(|| self.acc.alloc_response_id());
        self.active_response_has_msg = true;

        let mut content = Vec::new();
        let mut step_mods = Map::new();
        if let Some(reasoning) = &msg.reasoning {
            let raw = reasoning.body.join("\n");
            if !raw.is_empty() {
                let path = "step.content[0].reasoning.text";
                let (text, fm) = redact_str(&self.opts, path, &raw, &mut self.acc.modified_fields);
                let mut part = json!({ "type": "reasoning", "reasoning": { "text": text } });
                if let Some(fm) = fm {
                    if let Some(obj) = part.as_object_mut() {
                        obj.insert(
                            "modified_fields".into(),
                            json!({ "reasoning.text": fm.clone() }),
                        );
                    }
                    step_mods.insert(path.into(), fm);
                }
                content.push(part);
            }
        }
        if !msg.content.is_empty() {
            let idx = content.len();
            let path = format!("step.content[{idx}].text");
            let (text, fm) = redact_str(
                &self.opts,
                &path,
                &msg.content,
                &mut self.acc.modified_fields,
            );
            let mut part = json!({ "type": "text", "text": text });
            if let Some(fm) = fm {
                if let Some(obj) = part.as_object_mut() {
                    obj.insert("modified_fields".into(), json!({ "text": fm.clone() }));
                }
                step_mods.insert(path, fm);
            }
            content.push(part);
        }
        let mut step = Map::new();
        step.insert("source".into(), Value::String("agent".into()));
        if let Some(model) = &self.acc.model {
            step.insert("model".into(), super::parse_model_ref(model));
        }
        if !content.is_empty() {
            step.insert("content".into(), Value::Array(content));
        }
        if !step_mods.is_empty() {
            step.insert("modified_fields".into(), Value::Object(step_mods));
        }
        if let Some((metrics, stop)) = self.take_response_metrics(&rid) {
            step.insert("stop_reason".into(), Value::String(stop.into()));
            step.insert("metrics".into(), metrics);
        }
        let mut telos = Map::new();
        telos.insert("seq".into(), json!(seq));
        telos.insert("turn".into(), json!(msg.turn));
        if let Some(ext) = inner_extensions(&self.opts, telos) {
            step.insert("extensions".into(), ext);
        }
        self.emit_event(false, wall_ms, Some(&rid), "step", Value::Object(step))
    }

    fn write_tool_call(
        &mut self,
        call: &ToolCallRequested,
        seq: u64,
        wall_ms: i64,
    ) -> Result<(), AgentError> {
        self.ensure_session_started(wall_ms)?;
        if self.active_response_id.is_none() || self.active_response_observed {
            self.reset_active_response();
            self.active_response_id = Some(self.acc.alloc_response_id());
        }
        let rid = self
            .active_response_id
            .clone()
            .unwrap_or_else(|| self.acc.alloc_response_id());
        let aid = self.acc.alloc_action_id(&call.call_id);
        let mut act_mods = Map::new();
        let redacted_args = redact_json_value(
            &self.opts,
            "arguments",
            &call.args,
            &mut act_mods,
            &mut self.acc.modified_fields,
        );
        let canonical = build_canonical_action(&call.name, &redacted_args);
        let mut act = Map::new();
        act.insert("action_id".into(), Value::String(aid.clone()));
        act.insert("type".into(), Value::String("tool".into()));
        act.insert("name".into(), Value::String(call.name.clone()));
        if let Some(args_obj) = normalize_arguments_object(&redacted_args) {
            act.insert("arguments".into(), args_obj);
        }
        if let Some(canon) = canonical {
            act.insert("canonical".into(), canon);
        }
        act.insert(
            "start_time".into(),
            Value::String(format_rfc3339_utc_ms(wall_ms)),
        );
        if !act_mods.is_empty() {
            act.insert("modified_fields".into(), Value::Object(act_mods));
        }
        let mut atelos = Map::new();
        atelos.insert("call_id".into(), Value::String(call.call_id.clone()));
        atelos.insert("raw_name".into(), Value::String(call.name.clone()));
        atelos.insert("turn".into(), json!(call.turn));
        atelos.insert("seq".into(), json!(seq));
        if let Some(ext) = inner_extensions(&self.opts, atelos.clone()) {
            act.insert("extensions".into(), ext);
        }
        self.action_telos.insert(aid.clone(), atelos);

        let mut step = Map::new();
        step.insert("source".into(), Value::String("agent".into()));
        step.insert(
            "content".into(),
            json!([{ "type": "action", "action_id": aid }]),
        );
        step.insert("actions".into(), Value::Array(vec![Value::Object(act)]));
        if let Some((metrics, stop)) = self.take_response_metrics(&rid) {
            step.insert("stop_reason".into(), Value::String(stop.into()));
            step.insert("metrics".into(), metrics);
        }
        let mut step_telos = Map::new();
        step_telos.insert("seq".into(), json!(seq));
        step_telos.insert("turn".into(), json!(call.turn));
        if let Some(ext) = inner_extensions(&self.opts, step_telos) {
            step.insert("extensions".into(), ext);
        }
        self.emit_event(false, wall_ms, Some(&rid), "step", Value::Object(step))
    }

    fn write_tool_result(
        &mut self,
        res: &ToolResultAppended,
        seq: u64,
        wall_ms: i64,
    ) -> Result<(), AgentError> {
        self.ensure_session_started(wall_ms)?;
        let aid = self.ensure_action_declared(
            &res.call_id,
            "unknown_tool",
            (res.turn, seq, wall_ms, res.is_synthetic()),
        )?;
        let mut act_mods = Map::new();
        let mut act = Map::new();
        act.insert("action_id".into(), Value::String(aid.clone()));
        act.insert(
            "end_time".into(),
            Value::String(format_rfc3339_utc_ms(wall_ms)),
        );
        if !res.ok {
            act.insert("errored".into(), Value::Bool(true));
            let raw_err = res.error.as_deref().unwrap_or("unknown error");
            let (err_msg, fm) = redact_str(
                &self.opts,
                "error.message",
                raw_err,
                &mut self.acc.modified_fields,
            );
            if let Some(fm) = fm {
                act_mods.insert("error.message".into(), fm);
            }
            act.insert("error".into(), json!({ "message": err_msg }));
        }
        if !res.output.is_empty() {
            let (out_text, fm) = redact_str(
                &self.opts,
                "output[0].text",
                &res.output,
                &mut self.acc.modified_fields,
            );
            let mut part = json!({ "type": "text", "text": out_text });
            if let Some(fm) = fm {
                if let Some(obj) = part.as_object_mut() {
                    obj.insert("modified_fields".into(), json!({ "text": fm.clone() }));
                }
                act_mods.insert("output[0].text".into(), fm);
            }
            act.insert("output".into(), Value::Array(vec![part]));
        }
        if !act_mods.is_empty() {
            act.insert("modified_fields".into(), Value::Object(act_mods));
        }
        let mut atelos = self.action_telos.get(&aid).cloned().unwrap_or_default();
        atelos.insert("ok".into(), Value::Bool(res.ok));
        atelos.insert("result_seq".into(), json!(seq));
        if res.is_synthetic() {
            atelos.insert("synthetic".into(), Value::Bool(true));
        }
        if let Some(ext) = inner_extensions(&self.opts, atelos.clone()) {
            act.insert("extensions".into(), ext);
        }
        self.action_telos.insert(aid, atelos);
        self.active_response_observed = true;
        self.emit_event(false, wall_ms, None, "action", Value::Object(act))
    }

    fn write_compaction(
        &mut self,
        c: &CompactionEvent,
        seq: u64,
        wall_ms: i64,
    ) -> Result<(), AgentError> {
        self.flush_pending_response()?;
        self.reset_active_response();
        self.ensure_session_started(wall_ms)?;
        self.acc.compactions.push(json!({
            "seq": seq,
            "turn": c.turn,
            "boundary_id": c.boundary_id,
            "trigger": c.trigger.as_str(),
            "strategy": c.strategy.as_str(),
            "tokens_before": c.tokens_before,
            "tokens_after": c.tokens_after,
            "saved": c.saved,
        }));
        let mut step = Map::new();
        step.insert("source".into(), Value::String("system".into()));
        step.insert("compaction".into(), map_compaction(c));
        let mut telos = Map::new();
        telos.insert("seq".into(), json!(seq));
        telos.insert("turn".into(), json!(c.turn));
        if let Some(ext) = inner_extensions(&self.opts, telos) {
            step.insert("extensions".into(), ext);
        }
        self.emit_event(false, wall_ms, None, "step", Value::Object(step))
    }

    fn write_error(&mut self, e: &ErrorRaised, seq: u64, wall_ms: i64) -> Result<(), AgentError> {
        self.flush_pending_response()?;
        self.reset_active_response();
        self.ensure_session_started(wall_ms)?;
        let (msg, fm) = redact_str(
            &self.opts,
            "error.message",
            &e.message,
            &mut self.acc.modified_fields,
        );
        self.acc.last_error = Some((e.code.clone(), msg.clone()));
        let mut step = Map::new();
        step.insert("source".into(), Value::String("system".into()));
        step.insert("error".into(), json!({ "code": e.code, "message": msg }));
        if let Some(fm) = fm {
            step.insert("modified_fields".into(), json!({ "error.message": fm }));
        }
        let mut telos = Map::new();
        telos.insert("seq".into(), json!(seq));
        telos.insert("turn".into(), json!(e.turn));
        if let Some(ext) = inner_extensions(&self.opts, telos) {
            step.insert("extensions".into(), ext);
        }
        self.emit_event(false, wall_ms, None, "step", Value::Object(step))
    }

    /// Translate and emit one Telos [`Event`] as ATIF v2.0 event-stream record(s).
    pub fn write_event(&mut self, event: &Event) -> Result<(), AgentError> {
        let wall_ms = self.acc.observe(event);
        match &event.kind {
            EventKind::SessionStarted(s) => {
                self.acc.record_session_started(s, &self.opts);
                self.ensure_session_started(wall_ms)?;
            }
            EventKind::TurnStarted(t) => {
                self.flush_pending_response()?;
                self.reset_active_response();
                self.ensure_session_started(wall_ms)?;
                let (source, content, step_mods) =
                    turn_input_content(&t.input, &self.opts, &mut self.acc.modified_fields);
                let mut step = Map::new();
                step.insert("source".into(), Value::String(source.into()));
                step.insert("content".into(), Value::Array(content));
                if !step_mods.is_empty() {
                    step.insert("modified_fields".into(), Value::Object(step_mods));
                }
                let mut telos = Map::new();
                telos.insert("seq".into(), json!(event.seq));
                telos.insert("turn".into(), json!(t.turn));
                if let Some(ext) = inner_extensions(&self.opts, telos) {
                    step.insert("extensions".into(), ext);
                }
                self.emit_event(false, wall_ms, None, "step", Value::Object(step))?;
            }
            EventKind::Request(req) => {
                self.flush_pending_response()?;
                self.reset_active_response();
                self.active_response_id = Some(self.acc.alloc_response_id());
                self.pending_request = Some((**req).clone());
                self.retries_seen = 0;
                if let Some(model) = &req.model {
                    self.acc.model = Some(model.clone());
                }
            }
            EventKind::StreamRetry(_) => {
                self.retries_seen = self.retries_seen.saturating_add(1);
            }
            EventKind::Response(resp) => {
                self.flush_pending_response()?;
                if self.active_response_id.is_none() || self.active_response_observed {
                    self.reset_active_response();
                    self.active_response_id = Some(self.acc.alloc_response_id());
                }
                self.pending_response = Some(((**resp).clone(), wall_ms));
            }
            EventKind::AssistantMessage(msg) => {
                self.write_assistant_message(msg, event.seq, wall_ms)?;
            }
            EventKind::ToolCallRequested(call) => {
                self.write_tool_call(call, event.seq, wall_ms)?;
            }
            EventKind::ApprovalDenied(denied) => {
                self.ensure_session_started(wall_ms)?;
                let aid = self.ensure_action_declared(
                    &denied.call_id,
                    &denied.name,
                    (denied.turn, event.seq, wall_ms, false),
                )?;
                let (reason, fm) = redact_str(
                    &self.opts,
                    "approval.reason",
                    &denied.reason,
                    &mut self.acc.modified_fields,
                );
                let denial_entry = self.acc.record_denial(event.seq, denied, &reason);
                let mut atelos = self.action_telos.get(&aid).cloned().unwrap_or_default();
                atelos.insert("approval_denied".into(), denial_entry.clone());
                let mut act = Map::new();
                act.insert("action_id".into(), Value::String(aid.clone()));
                act.insert(
                    "approval".into(),
                    json!({
                        "decision": "rejected",
                        "authority": "policy",
                        "reason": reason,
                        "decision_time": format_rfc3339_utc_ms(wall_ms),
                        "extensions": { TELOS_EXTENSION_NAMESPACE: denial_entry }
                    }),
                );
                if let Some(fm) = fm {
                    act.insert("modified_fields".into(), json!({ "approval.reason": fm }));
                }
                if let Some(ext) = inner_extensions(&self.opts, atelos.clone()) {
                    act.insert("extensions".into(), ext);
                }
                self.action_telos.insert(aid, atelos);
                self.active_response_observed = true;
                self.emit_event(false, wall_ms, None, "action", Value::Object(act))?;
            }
            EventKind::ToolResultAppended(res) => {
                self.write_tool_result(res, event.seq, wall_ms)?;
            }
            EventKind::Compaction(c) => self.write_compaction(c, event.seq, wall_ms)?,
            EventKind::ModelSwitch(ms) => {
                self.ensure_session_started(wall_ms)?;
                let mut entry = Map::new();
                entry.insert("kind".into(), Value::String("model_switch".into()));
                entry.insert("seq".into(), json!(event.seq));
                entry.insert("old".into(), Value::String(ms.old.clone()));
                entry.insert("new".into(), Value::String(ms.new.clone()));
                entry.insert("role".into(), Value::String(ms.role.clone()));
                entry.insert("reason".into(), Value::String(ms.reason.clone()));
                if let Some(price) = &ms.price {
                    entry.insert("price".into(), json!(price));
                }
                let val = Value::Object(entry);
                self.acc.model_switches.push(val.clone());
                self.emit_extension(val)?;
                if ms.role == crate::model_switch::POLICY_ROLE {
                    self.acc.model = Some(ms.new.clone());
                    let mut traj = Map::new();
                    traj.insert("agent".into(), self.acc.build_agent_metadata(&self.opts));
                    if let Some(envs) = self.acc.build_environments() {
                        traj.insert("environments".into(), envs);
                    }
                    if let Some(ext) =
                        inner_extensions(&self.opts, self.acc.trajectory_telos_ext(&self.opts))
                    {
                        traj.insert("extensions".into(), ext);
                    }
                    self.emit_event(false, wall_ms, None, "trajectory", Value::Object(traj))?;
                }
            }
            EventKind::ProvenanceLogged(p) => {
                self.ensure_session_started(wall_ms)?;
                let (source, _) = redact_str(
                    &self.opts,
                    "provenance.source",
                    &p.source,
                    &mut self.acc.modified_fields,
                );
                let val = json!({
                    "kind": "provenance_logged",
                    "seq": event.seq,
                    "provider": p.provider,
                    "source": source,
                });
                self.acc.provenance.push(val.clone());
                self.emit_extension(val)?;
            }
            EventKind::ErrorRaised(e) => self.write_error(e, event.seq, wall_ms)?,
            EventKind::TurnFinished(f) => {
                self.flush_pending_response()?;
                self.reset_active_response();
                self.acc.last_turn_finish = Some(f.reason);
            }
            EventKind::Censored(c) => {
                self.flush_pending_response()?;
                self.reset_active_response();
                self.acc.last_censor = Some(c.reason);
            }
            EventKind::SessionFinished(f) => {
                self.flush_pending_response()?;
                self.reset_active_response();
                self.acc.session_outcome = Some(f.outcome);
            }
            _ => {}
        }
        Ok(())
    }

    /// Flush pending records, emit the terminal `trajectory` patch, and return the writer.
    pub fn finish(mut self) -> Result<W, AgentError> {
        self.flush_pending_response()?;
        if self.session_emitted {
            let wall_ms = self.acc.last_wall_ms.unwrap_or(0);
            let mut traj = Map::new();
            traj.insert(
                "status".into(),
                Value::String(self.acc.resolved_status().into()),
            );
            if let Some((code, msg)) = &self.acc.last_error {
                traj.insert("error".into(), json!({ "code": code, "message": msg }));
            }
            if let Some(mf) = self.acc.trajectory_modified_fields() {
                traj.insert("modified_fields".into(), mf);
            }
            if let Some(ext) =
                inner_extensions(&self.opts, self.acc.trajectory_telos_ext(&self.opts))
            {
                traj.insert("extensions".into(), ext);
            }
            self.emit_event(false, wall_ms, None, "trajectory", Value::Object(traj))?;
        }
        self.writer
            .flush()
            .map_err(|e| AgentError::Io(format!("flush ATIF writer: {e}")))?;
        Ok(self.writer)
    }
}

/// Convert a slice of Telos [`Event`]s into an ATIF v2.0 `.atif-e.jsonl` string.
pub fn events_to_atif_events(
    events: &[Event],
    options: &AtifExportOptions,
) -> Result<String, AgentError> {
    let mut writer = AtifEventWriter::new(Vec::new(), options.clone())?;
    for event in events {
        writer.write_event(event)?;
    }
    let bytes = writer.finish()?;
    String::from_utf8(bytes).map_err(|e| AgentError::Log(format!("ATIF UTF-8 error: {e}")))
}
