//! Consolidated ATIF v2.0 trajectory exporter (`.atif.jsonl`).

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use super::{
    build_canonical_action, format_rfc3339_utc_ms, inner_extensions, map_compaction,
    map_finish_reason, meta_record, normalize_arguments_object, normalize_step_metrics,
    parse_model_ref, redact_json_value, redact_str, turn_input_content, write_ndjson_line,
    AtifExportOptions, NormalizedMetrics, TraceAccumulator, TELOS_EXTENSION_NAMESPACE,
};
use crate::types::{
    AgentError, ApprovalDenied, AssistantMessage, CompactionEvent, ErrorRaised, Event, EventKind,
    RequestEvent, ResponseEvent, ToolCallRequested, ToolResultAppended, EVENT_SCHEMA_VERSION,
};

struct ConsolidatedStep {
    source: &'static str,
    start_ms: i64,
    end_ms: i64,
    model: Option<String>,
    compaction: Option<Value>,
    content: Vec<Value>,
    actions: Vec<Map<String, Value>>,
    error: Option<Value>,
    stop_reason: Option<&'static str>,
    metrics: Option<NormalizedMetrics>,
    modified_fields: Map<String, Value>,
    telos: Map<String, Value>,
    response_id: Option<String>,
    has_assistant_msg: bool,
    observed: bool,
}

impl ConsolidatedStep {
    fn new(source: &'static str, start_ms: i64, seq: u64, turn: Option<u64>) -> Self {
        let mut telos = Map::new();
        telos.insert("seq".into(), json!(seq));
        if let Some(t) = turn {
            telos.insert("turn".into(), json!(t));
        }
        Self {
            source,
            start_ms,
            end_ms: start_ms,
            model: None,
            compaction: None,
            content: Vec::new(),
            actions: Vec::new(),
            error: None,
            stop_reason: None,
            metrics: None,
            modified_fields: Map::new(),
            telos,
            response_id: None,
            has_assistant_msg: false,
            observed: false,
        }
    }

    fn apply_response(&mut self, req: Option<&RequestEvent>, resp: &ResponseEvent, retries: u64) {
        let norm = normalize_step_metrics(req, resp, retries, self.response_id.as_deref());
        self.stop_reason = Some(map_finish_reason(&resp.finish_reason));
        self.metrics = Some(norm);
    }

    fn to_record(
        &self,
        session_id: &str,
        trajectory_id: &str,
        step_id: u64,
        opts: &AtifExportOptions,
    ) -> Value {
        let mut step = Map::new();
        step.insert("step_id".into(), json!(step_id));
        step.insert("source".into(), Value::String(self.source.into()));
        step.insert(
            "start_time".into(),
            Value::String(format_rfc3339_utc_ms(self.start_ms)),
        );
        step.insert(
            "end_time".into(),
            Value::String(format_rfc3339_utc_ms(self.end_ms.max(self.start_ms))),
        );
        if let Some(model) = &self.model {
            step.insert("model".into(), parse_model_ref(model));
        }
        if let Some(compaction) = &self.compaction {
            step.insert("compaction".into(), compaction.clone());
        }
        if !self.content.is_empty() {
            step.insert("content".into(), Value::Array(self.content.clone()));
        }
        if !self.actions.is_empty() {
            let actions = self.actions.iter().cloned().map(Value::Object).collect();
            step.insert("actions".into(), Value::Array(actions));
        }
        if let Some(err) = &self.error {
            step.insert("error".into(), err.clone());
        }
        if let Some(stop) = self.stop_reason {
            step.insert("stop_reason".into(), Value::String(stop.into()));
        }
        if let Some(m) = &self.metrics {
            step.insert("metrics".into(), m.value.clone());
        }
        if !self.modified_fields.is_empty() {
            step.insert(
                "modified_fields".into(),
                Value::Object(self.modified_fields.clone()),
            );
        }
        if let Some(ext) = inner_extensions(opts, self.telos.clone()) {
            step.insert("extensions".into(), ext);
        }
        json!({
            "type": "step",
            "session_id": session_id,
            "trajectory_id": trajectory_id,
            "step": Value::Object(step),
        })
    }
}

struct Consolidator<'a> {
    opts: &'a AtifExportOptions,
    acc: TraceAccumulator,
    steps: Vec<ConsolidatedStep>,
    action_loc: BTreeMap<String, (usize, usize)>,
    active_agent_step: Option<usize>,
    pending_request: Option<RequestEvent>,
    pending_response: Option<(ResponseEvent, i64)>,
    retries_seen: u64,
}

impl<'a> Consolidator<'a> {
    fn new(opts: &'a AtifExportOptions) -> Self {
        Self {
            opts,
            acc: TraceAccumulator::default(),
            steps: Vec::new(),
            action_loc: BTreeMap::new(),
            active_agent_step: None,
            pending_request: None,
            pending_response: None,
            retries_seen: 0,
        }
    }

    fn flush_pending_response(&mut self) {
        let Some((resp, wall_ms)) = self.pending_response.take() else {
            return;
        };
        if let Some(idx) = self.active_agent_step {
            if let Some(step) = self.steps.get_mut(idx) {
                if step.metrics.is_none() {
                    step.end_ms = step.end_ms.max(wall_ms);
                    step.apply_response(self.pending_request.as_ref(), &resp, self.retries_seen);
                    self.pending_request = None;
                    self.retries_seen = 0;
                    return;
                }
            }
        }
        let mut step = ConsolidatedStep::new(
            "agent",
            wall_ms,
            self.acc.seq_max.unwrap_or(0),
            Some(resp.turn),
        );
        step.model = self.acc.model.clone();
        step.response_id = Some(self.acc.alloc_response_id());
        step.apply_response(self.pending_request.as_ref(), &resp, self.retries_seen);
        self.pending_request = None;
        self.retries_seen = 0;
        self.steps.push(step);
    }

    fn find_or_create_action_loc(
        &mut self,
        call_id: &str,
        fallback_name: &str,
        turn: u64,
        seq: u64,
        wall_ms: i64,
        synthetic: bool,
    ) -> (usize, usize) {
        if let Some(aid) = self.acc.lookup_action_id(call_id) {
            if let Some(&loc) = self.action_loc.get(&aid) {
                return loc;
            }
        }
        let aid = self.acc.alloc_action_id(call_id);
        let mut step = ConsolidatedStep::new("agent", wall_ms, seq, Some(turn));
        step.model = self.acc.model.clone();
        step.content
            .push(json!({ "type": "action", "action_id": aid }));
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
        if let Some(ext) = inner_extensions(self.opts, atelos) {
            act.insert("extensions".into(), ext);
        }
        step.actions.push(act);
        let sidx = self.steps.len();
        self.steps.push(step);
        self.action_loc.insert(aid, (sidx, 0));
        (sidx, 0)
    }

    fn on_assistant_message(&mut self, msg: &AssistantMessage, seq: u64, wall_ms: i64) {
        let sidx = match self.active_agent_step {
            Some(idx) if !self.steps[idx].has_assistant_msg && !self.steps[idx].observed => idx,
            _ => {
                let mut step = ConsolidatedStep::new("agent", wall_ms, seq, Some(msg.turn));
                step.model = self.acc.model.clone();
                step.response_id = Some(self.acc.alloc_response_id());
                self.steps.push(step);
                self.steps.len() - 1
            }
        };
        self.active_agent_step = Some(sidx);
        let step = &mut self.steps[sidx];
        step.has_assistant_msg = true;
        step.end_ms = step.end_ms.max(wall_ms);
        if let Some(reasoning) = &msg.reasoning {
            let raw = reasoning.body.join("\n");
            if !raw.is_empty() {
                let idx = step.content.len();
                let path = format!("step.content[{idx}].reasoning.text");
                let (text, fm) = redact_str(self.opts, &path, &raw, &mut self.acc.modified_fields);
                let mut part = json!({ "type": "reasoning", "reasoning": { "text": text } });
                if let Some(fm) = fm {
                    if let Some(obj) = part.as_object_mut() {
                        obj.insert(
                            "modified_fields".into(),
                            json!({ "reasoning.text": fm.clone() }),
                        );
                    }
                    step.modified_fields.insert(path, fm);
                }
                step.content.push(part);
            }
        }
        if !msg.content.is_empty() {
            let idx = step.content.len();
            let path = format!("step.content[{idx}].text");
            let (text, fm) = redact_str(
                self.opts,
                &path,
                &msg.content,
                &mut self.acc.modified_fields,
            );
            let mut part = json!({ "type": "text", "text": text });
            if let Some(fm) = fm {
                if let Some(obj) = part.as_object_mut() {
                    obj.insert("modified_fields".into(), json!({ "text": fm.clone() }));
                }
                step.modified_fields.insert(path, fm);
            }
            step.content.push(part);
        }
        if let Some((resp, _)) = self.pending_response.take() {
            step.apply_response(self.pending_request.as_ref(), &resp, self.retries_seen);
            self.pending_request = None;
            self.retries_seen = 0;
        }
    }

    fn on_tool_call(&mut self, call: &ToolCallRequested, seq: u64, wall_ms: i64) {
        let sidx = match self.active_agent_step {
            Some(idx) if !self.steps[idx].observed => idx,
            _ => {
                let mut step = ConsolidatedStep::new("agent", wall_ms, seq, Some(call.turn));
                step.model = self.acc.model.clone();
                step.response_id = Some(self.acc.alloc_response_id());
                self.steps.push(step);
                self.steps.len() - 1
            }
        };
        self.active_agent_step = Some(sidx);
        let aid = self.acc.alloc_action_id(&call.call_id);
        let mut act_mods = Map::new();
        let redacted_args = redact_json_value(
            self.opts,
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
        if let Some(ext) = inner_extensions(self.opts, atelos) {
            act.insert("extensions".into(), ext);
        }
        let step = &mut self.steps[sidx];
        step.end_ms = step.end_ms.max(wall_ms);
        step.content
            .push(json!({ "type": "action", "action_id": aid }));
        let aidx = step.actions.len();
        step.actions.push(act);
        self.action_loc.insert(aid, (sidx, aidx));
        if let Some((resp, _)) = self.pending_response.take() {
            step.apply_response(self.pending_request.as_ref(), &resp, self.retries_seen);
            self.pending_request = None;
            self.retries_seen = 0;
        }
    }

    fn on_approval_denied(&mut self, denied: &ApprovalDenied, seq: u64, wall_ms: i64) {
        let (sidx, aidx) = self.find_or_create_action_loc(
            &denied.call_id,
            &denied.name,
            denied.turn,
            seq,
            wall_ms,
            false,
        );
        let (reason, fm) = redact_str(
            self.opts,
            "approval.reason",
            &denied.reason,
            &mut self.acc.modified_fields,
        );
        let denial_entry = self.acc.record_denial(seq, denied, &reason);
        let step = &mut self.steps[sidx];
        step.observed = true;
        step.end_ms = step.end_ms.max(wall_ms);
        let act = &mut step.actions[aidx];
        act.insert(
            "approval".into(),
            json!({
                "decision": "rejected",
                "authority": "policy",
                "reason": reason,
                "decision_time": format_rfc3339_utc_ms(wall_ms),
                "extensions": { TELOS_EXTENSION_NAMESPACE: denial_entry.clone() }
            }),
        );
        if let Some(fm) = fm {
            let mut mf = act
                .get("modified_fields")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            mf.insert("approval.reason".into(), fm);
            act.insert("modified_fields".into(), Value::Object(mf));
        }
        attach_action_telos(act, self.opts, "approval_denied", denial_entry);
    }

    fn on_tool_result(&mut self, res: &ToolResultAppended, seq: u64, wall_ms: i64) {
        let (sidx, aidx) = self.find_or_create_action_loc(
            &res.call_id,
            "unknown_tool",
            res.turn,
            seq,
            wall_ms,
            res.is_synthetic(),
        );
        let step = &mut self.steps[sidx];
        step.observed = true;
        step.end_ms = step.end_ms.max(wall_ms);
        let act = &mut step.actions[aidx];
        act.insert(
            "end_time".into(),
            Value::String(format_rfc3339_utc_ms(wall_ms)),
        );
        let mut mf = act
            .get("modified_fields")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if !res.ok {
            act.insert("errored".into(), Value::Bool(true));
            let raw_err = res.error.as_deref().unwrap_or("unknown error");
            let (err_msg, fm) = redact_str(
                self.opts,
                "error.message",
                raw_err,
                &mut self.acc.modified_fields,
            );
            if let Some(fm) = fm {
                mf.insert("error.message".into(), fm);
            }
            act.insert("error".into(), json!({ "message": err_msg }));
        }
        if !res.output.is_empty() {
            let (out_text, fm) = redact_str(
                self.opts,
                "output[0].text",
                &res.output,
                &mut self.acc.modified_fields,
            );
            let mut part = json!({ "type": "text", "text": out_text });
            if let Some(fm) = fm {
                if let Some(obj) = part.as_object_mut() {
                    obj.insert("modified_fields".into(), json!({ "text": fm.clone() }));
                }
                mf.insert("output[0].text".into(), fm);
            }
            act.insert("output".into(), Value::Array(vec![part]));
        }
        if !mf.is_empty() {
            act.insert("modified_fields".into(), Value::Object(mf));
        }
        attach_action_telos(act, self.opts, "ok", Value::Bool(res.ok));
        attach_action_telos(act, self.opts, "result_seq", json!(seq));
        if res.is_synthetic() {
            attach_action_telos(act, self.opts, "synthetic", Value::Bool(true));
        }
    }

    fn on_compaction(&mut self, c: &CompactionEvent, seq: u64, wall_ms: i64) {
        self.flush_pending_response();
        self.active_agent_step = None;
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
        let mut step = ConsolidatedStep::new("system", wall_ms, seq, Some(c.turn));
        step.compaction = Some(map_compaction(c));
        self.steps.push(step);
    }

    fn on_error(&mut self, e: &ErrorRaised, seq: u64, wall_ms: i64) {
        self.flush_pending_response();
        self.active_agent_step = None;
        let (msg, fm) = redact_str(
            self.opts,
            "error.message",
            &e.message,
            &mut self.acc.modified_fields,
        );
        self.acc.last_error = Some((e.code.clone(), msg.clone()));
        let mut step = ConsolidatedStep::new("system", wall_ms, seq, Some(e.turn));
        step.error = Some(json!({ "code": e.code, "message": msg }));
        if let Some(fm) = fm {
            step.modified_fields.insert("error.message".into(), fm);
        }
        self.steps.push(step);
    }

    fn process(&mut self, event: &Event) {
        let wall_ms = self.acc.observe(event);
        match &event.kind {
            EventKind::SessionStarted(s) => self.acc.record_session_started(s, self.opts),
            EventKind::TurnStarted(t) => {
                self.flush_pending_response();
                self.active_agent_step = None;
                let (source, content, mods) =
                    turn_input_content(&t.input, self.opts, &mut self.acc.modified_fields);
                let mut step = ConsolidatedStep::new(source, wall_ms, event.seq, Some(t.turn));
                step.content = content;
                step.modified_fields = mods;
                self.steps.push(step);
            }
            EventKind::Request(req) => {
                self.flush_pending_response();
                self.active_agent_step = None;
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
                self.flush_pending_response();
                self.pending_response = Some(((**resp).clone(), wall_ms));
            }
            EventKind::AssistantMessage(msg) => {
                self.on_assistant_message(msg, event.seq, wall_ms);
            }
            EventKind::ToolCallRequested(call) => self.on_tool_call(call, event.seq, wall_ms),
            EventKind::ApprovalDenied(denied) => {
                self.on_approval_denied(denied, event.seq, wall_ms);
            }
            EventKind::ToolResultAppended(res) => self.on_tool_result(res, event.seq, wall_ms),
            EventKind::Compaction(c) => self.on_compaction(c, event.seq, wall_ms),
            EventKind::ModelSwitch(ms) => {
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
                self.acc.model_switches.push(Value::Object(entry));
                if ms.role == crate::model_switch::POLICY_ROLE {
                    self.acc.model = Some(ms.new.clone());
                }
            }
            EventKind::ProvenanceLogged(p) => {
                let (source, _) = redact_str(
                    self.opts,
                    "provenance.source",
                    &p.source,
                    &mut self.acc.modified_fields,
                );
                self.acc.provenance.push(json!({
                    "kind": "provenance_logged",
                    "seq": event.seq,
                    "provider": p.provider,
                    "source": source,
                }));
            }
            EventKind::ErrorRaised(e) => self.on_error(e, event.seq, wall_ms),
            EventKind::TurnFinished(f) => {
                self.flush_pending_response();
                self.active_agent_step = None;
                self.acc.last_turn_finish = Some(f.reason);
            }
            EventKind::Censored(c) => {
                self.flush_pending_response();
                self.active_agent_step = None;
                self.acc.last_censor = Some(c.reason);
            }
            EventKind::SessionFinished(f) => {
                self.flush_pending_response();
                self.active_agent_step = None;
                self.acc.session_outcome = Some(f.outcome);
            }
            _ => {}
        }
    }

    fn finish(mut self) -> Result<String, AgentError> {
        self.flush_pending_response();
        let session_id = self.acc.effective_session_id();
        let trajectory_id = self.acc.effective_trajectory_id();
        let step_count = self.steps.len() as u64;
        let start_ms = self
            .steps
            .first()
            .map(|s| s.start_ms)
            .or(self.acc.first_wall_ms);
        let end_ms = self
            .steps
            .last()
            .map(|s| s.end_ms.max(s.start_ms))
            .or(self.acc.last_wall_ms)
            .map(|end| start_ms.map_or(end, |s| end.max(s)));
        let final_metrics = compute_final_metrics(&self.steps, start_ms, end_ms);
        let status = self.acc.resolved_status();
        let agent = self.acc.build_agent_metadata(self.opts);

        let mut session_obj = Map::new();
        if let Some(title) = &self.acc.title {
            session_obj.insert("title".into(), Value::String(title.clone()));
        }
        if let Some(ms) = start_ms {
            session_obj.insert(
                "start_time".into(),
                Value::String(format_rfc3339_utc_ms(ms)),
            );
        }
        if let Some(ms) = end_ms {
            session_obj.insert("end_time".into(), Value::String(format_rfc3339_utc_ms(ms)));
        }
        session_obj.insert("final_metrics".into(), final_metrics.clone());
        let mut sess_telos = Map::new();
        sess_telos.insert("event_schema_version".into(), json!(EVENT_SCHEMA_VERSION));
        if let Some(ext) = inner_extensions(self.opts, sess_telos) {
            session_obj.insert("extensions".into(), ext);
        }
        let session_rec = json!({
            "type": "session",
            "session_id": session_id,
            "session": Value::Object(session_obj),
        });

        let mut manifest_traj = Map::new();
        manifest_traj.insert("agent".into(), agent.clone());
        manifest_traj.insert("status".into(), Value::String(status.into()));
        manifest_traj.insert("step_count".into(), json!(step_count));
        if step_count > 0 {
            manifest_traj.insert("first_step_id".into(), json!(1));
        }
        if let Some(ms) = start_ms {
            manifest_traj.insert(
                "start_time".into(),
                Value::String(format_rfc3339_utc_ms(ms)),
            );
        }
        if let Some(ms) = end_ms {
            manifest_traj.insert("end_time".into(), Value::String(format_rfc3339_utc_ms(ms)));
        }
        let manifest = json!({
            "sessions": [session_rec.clone()],
            "trajectories": [{
                "type": "trajectory",
                "session_id": session_id,
                "trajectory_id": trajectory_id,
                "trajectory": Value::Object(manifest_traj),
            }]
        });

        let mut traj = Map::new();
        traj.insert("ancestor_trajectory_ids".into(), json!([]));
        traj.insert("trajectory_depth".into(), json!(0));
        traj.insert("status".into(), Value::String(status.into()));
        if let Some((code, msg)) = &self.acc.last_error {
            traj.insert("error".into(), json!({ "code": code, "message": msg }));
        }
        if let Some(ms) = start_ms {
            traj.insert(
                "start_time".into(),
                Value::String(format_rfc3339_utc_ms(ms)),
            );
        }
        if let Some(ms) = end_ms {
            traj.insert("end_time".into(), Value::String(format_rfc3339_utc_ms(ms)));
        }
        traj.insert("step_count".into(), json!(step_count));
        if step_count > 0 {
            traj.insert("first_step_id".into(), json!(1));
        }
        traj.insert("agent".into(), agent);
        if let Some(envs) = self.acc.build_environments() {
            traj.insert("environments".into(), envs);
        }
        traj.insert("final_metrics".into(), final_metrics);
        if let Some(mf) = self.acc.trajectory_modified_fields() {
            traj.insert("modified_fields".into(), mf);
        }
        if let Some(ext) = inner_extensions(self.opts, self.acc.trajectory_telos_ext(self.opts)) {
            traj.insert("extensions".into(), ext);
        }
        let traj_rec = json!({
            "type": "trajectory",
            "session_id": session_id,
            "trajectory_id": trajectory_id,
            "trajectory": Value::Object(traj),
        });

        let mut buf = Vec::new();
        write_ndjson_line(
            &mut buf,
            &meta_record("trajectories", self.opts, Some(manifest)),
        )?;
        write_ndjson_line(&mut buf, &session_rec)?;
        write_ndjson_line(&mut buf, &traj_rec)?;
        for (idx, step) in self.steps.iter().enumerate() {
            write_ndjson_line(
                &mut buf,
                &step.to_record(&session_id, &trajectory_id, idx as u64 + 1, self.opts),
            )?;
        }
        String::from_utf8(buf).map_err(|e| AgentError::Log(format!("ATIF UTF-8 error: {e}")))
    }
}

fn attach_action_telos(
    act: &mut Map<String, Value>,
    opts: &AtifExportOptions,
    key: &str,
    val: Value,
) {
    let mut telos = act
        .get("extensions")
        .and_then(|e| e.get(TELOS_EXTENSION_NAMESPACE))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    telos.insert(key.into(), val);
    if let Some(ext) = inner_extensions(opts, telos) {
        act.insert("extensions".into(), ext);
    }
}

fn compute_final_metrics(
    steps: &[ConsolidatedStep],
    start_ms: Option<i64>,
    end_ms: Option<i64>,
) -> Value {
    let mut out = Map::new();
    let (mut any_in, mut sum_in) = (false, 0u64);
    let (mut any_out, mut sum_out) = (false, 0u64);
    let (mut any_cr, mut sum_cr) = (false, 0u64);
    let (mut any_cw, mut sum_cw) = (false, 0u64);
    let (mut any_reas, mut sum_reas) = (false, 0u64);
    let (mut any_cost, mut sum_cost) = (false, 0.0f64);
    let mut all_reported = true;
    let (mut any_dur, mut sum_dur) = (false, 0.0f64);
    let mut llm_calls = 0u64;

    for step in steps {
        if let Some(m) = &step.metrics {
            llm_calls += 1;
            if let Some(v) = m.input_tokens {
                any_in = true;
                sum_in = sum_in.saturating_add(v);
            }
            if let Some(v) = m.output_tokens {
                any_out = true;
                sum_out = sum_out.saturating_add(v);
            }
            if let Some(v) = m.cache_read_tokens {
                any_cr = true;
                sum_cr = sum_cr.saturating_add(v);
            }
            if let Some(v) = m.cache_write_tokens {
                any_cw = true;
                sum_cw = sum_cw.saturating_add(v);
            }
            if let Some(v) = m.reasoning_tokens {
                any_reas = true;
                sum_reas = sum_reas.saturating_add(v);
            }
            if let Some(v) = m.cost_usd {
                any_cost = true;
                sum_cost += v;
                if m.cost_source != Some("reported") {
                    all_reported = false;
                }
            }
            if let Some(v) = m.duration_ms {
                any_dur = true;
                sum_dur += v;
            }
        }
    }

    if any_in {
        out.insert("total_input_tokens".into(), json!(sum_in));
        if any_cr {
            out.insert("total_cache_read_tokens".into(), json!(sum_cr));
        }
        if any_cw {
            out.insert("total_cache_write_tokens".into(), json!(sum_cw));
        }
    }
    if any_out {
        out.insert("total_output_tokens".into(), json!(sum_out));
        if any_reas {
            out.insert("total_reasoning_tokens".into(), json!(sum_reas));
        }
    }
    if any_cost {
        out.insert("total_cost_usd".into(), json!(sum_cost));
        out.insert(
            "cost_source".into(),
            Value::String(
                if all_reported {
                    "reported"
                } else {
                    "estimated"
                }
                .into(),
            ),
        );
    }
    out.insert("total_steps".into(), json!(steps.len() as u64));
    out.insert("total_llm_calls".into(), json!(llm_calls));
    if any_dur {
        out.insert("total_duration_ms".into(), json!(sum_dur));
    } else if let (Some(a), Some(b)) = (start_ms, end_ms) {
        out.insert("total_duration_ms".into(), json!((b - a).max(0) as f64));
    }
    Value::Object(out)
}

/// Convert a slice of Telos [`Event`]s into a consolidated ATIF v2.0 `.atif.jsonl` string.
pub fn events_to_atif_consolidated(
    events: &[Event],
    options: &AtifExportOptions,
) -> Result<String, AgentError> {
    options.validate()?;
    let mut consolidator = Consolidator::new(options);
    for event in events {
        consolidator.process(event);
    }
    consolidator.finish()
}
