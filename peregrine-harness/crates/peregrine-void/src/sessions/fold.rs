//! A session's canonical transcript folded into the panel's view of it.

use chrono::{DateTime, Utc};

use super::{
	ActivityAgent, ActivityEvent, ActivitySession, WorkspaceSessionMeta,
	record::{Record, format_ts},
	tools,
};

/// The detail an event or a tool summary carries: one line, this many
/// characters.
pub(super) const DETAIL_CHARS: usize = 240;
/// The status word and glyph of the session's one agent while it is live, and
/// once it is history.
const ACTIVE: (&str, char) = ("active", '●');
const IDLE: (&str, char) = ("idle", '◌');
/// The graph's name for a session's main agent.
const MAIN: &str = "main";

/// Fold one session's canonical records into the panel's view of it.
///
/// A transcript is one conversation, so the session has one agent. Its
/// working directory and model are the last ones the transcript states,
/// falling back to what the store's path said. `meta` records are bookkeeping
/// (usage, the session start, model changes): they stay off the timeline and
/// are the only source of the output-token count.
pub fn fold(meta: WorkspaceSessionMeta, live: bool, records: Vec<Record>) -> ActivitySession {
	let tools = tools::tools(&records);
	let mut state = State::new(&meta);
	for record in &records {
		state.apply(&meta.provider, record);
	}
	let replay_item_count = state.timeline.len();
	let State { agent_type, directory, model, output_tokens, first_at, last_at, timeline } = state;
	let (status, glyph) = if live { ACTIVE } else { IDLE };
	ActivitySession {
		id: meta.id,
		provider: meta.provider,
		title: meta.title,
		directory,
		source_path: meta.source_path,
		updated_at: meta.updated_at,
		status: meta.status,
		live,
		agents: vec![ActivityAgent {
			id: MAIN.into(),
			kind: "main".into(),
			status: status.into(),
			glyph: glyph.to_string(),
			agent_type: Some(agent_type),
			description: None,
			parent: None,
			model: Some(model).filter(|model| !model.is_empty()),
			tool_calls: tools.len(),
			output_tokens,
			first_at: first_at.map(format_ts),
			last_at: last_at.map(format_ts),
			tools,
		}],
		timeline,
		replay_item_count,
		following: live,
		linked_sessions: Vec::new(),
	}
}

/// What one pass over a transcript accumulates.
struct State {
	agent_type:    String,
	directory:     String,
	model:         String,
	output_tokens: u64,
	first_at:      Option<DateTime<Utc>>,
	last_at:       Option<DateTime<Utc>>,
	timeline:      Vec<ActivityEvent>,
}

impl State {
	fn new(meta: &WorkspaceSessionMeta) -> Self {
		State {
			agent_type:    meta.provider.clone(),
			directory:     meta.directory.clone(),
			model:         String::new(),
			output_tokens: 0,
			first_at:      None,
			last_at:       None,
			timeline:      Vec::new(),
		}
	}

	fn apply(&mut self, provider: &str, record: &Record) {
		let ts = record.timestamp();
		if !record.cwd.is_empty() {
			self.directory = record.cwd.clone();
		}
		if !record.model.is_empty() {
			self.model = record.model.clone();
		}
		if let Some(usage) = record.usage {
			self.output_tokens += usage.output;
		}
		if ts.is_some() {
			if self.first_at.is_none() {
				self.first_at = ts;
			}
			self.last_at = ts;
		}
		if let Some(mut event) = event_of(provider, record, ts) {
			event.sequence = self.timeline.len();
			self.timeline.push(event);
		}
	}
}

/// The timeline event a record stands for. `None` for `meta`, the
/// transcript's bookkeeping.
fn event_of(provider: &str, record: &Record, ts: Option<DateTime<Utc>>) -> Option<ActivityEvent> {
	let (kind, label, detail, actor) = match (record.kind.as_str(), record.role.as_str()) {
		("text", "user") => ("prompt", "user prompt".into(), Some(short_text(&record.text)), "user"),
		("text", "assistant") => {
			("message", "assistant message".into(), Some(short_text(&record.text)), "main")
		},
		("tool_call", _) => {
			("tool", format!("tool · {}", record.tool_name), Some(short_text(&record.args)), "main")
		},
		("tool_result", _) => {
			("tool-result", "tool result".into(), Some(short_text(&record.text)), "tool")
		},
		("compaction", _) => ("compaction", "compaction".into(), None, "system"),
		("meta", _) => return None,
		// A kind a later telos-session writes is shown by its own name, not dropped.
		(kind, role) => (kind, kind.to_owned(), None, role),
	};
	Some(ActivityEvent {
		sequence: 0,
		timestamp: ts.map(format_ts),
		actor: actor.into(),
		kind: format!("{provider}:{kind}"),
		label,
		detail,
	})
}

/// A transcript's words on one line, cut to [`DETAIL_CHARS`].
pub(super) fn short_text(text: &str) -> String {
	let flattened = text.replace('\n', " ");
	let mut chars = flattened.chars();
	let head: String = chars.by_ref().take(DETAIL_CHARS).collect();
	if chars.next().is_some() {
		format!("{head}…")
	} else {
		head
	}
}

#[cfg(test)]
mod tests {
	use super::{super::record::parse, *};

	const T0: &str = "2026-01-01T00:00:00.000Z";
	const T1: &str = "2026-01-01T00:00:01.000Z";

	fn meta(provider: &str) -> WorkspaceSessionMeta {
		WorkspaceSessionMeta {
			id:          "cx-1".into(),
			provider:    provider.into(),
			title:       "Codex session".into(),
			directory:   String::new(),
			source_path: "/store/cx-1.jsonl".into(),
			updated_at:  None,
			status:      "replay".into(),
		}
	}

	/// One canonical line: `kind` plus the given fields, as `telos-session`
	/// writes it.
	fn line(kind: &str, fields: serde_json::Value) -> String {
		let mut value = serde_json::json!({ "kind": kind });
		for (key, field) in fields.as_object().unwrap() {
			value[key] = field.clone();
		}
		format!("{value}\n")
	}

	fn folded(live: bool, lines: &str) -> ActivitySession {
		fold(meta("codex"), live, parse(lines.as_bytes()).unwrap())
	}

	#[test]
	fn a_transcript_folds_into_one_main_agent_with_sequential_events() {
		let session = folded(
			false,
			&format!(
				"{}{}{}",
				line("text", serde_json::json!({ "role": "user", "text": "fix it", "ts": T0 })),
				line("meta", serde_json::json!({ "role": "system", "text": "session start" })),
				line("text", serde_json::json!({ "role": "assistant", "text": "done", "ts": T1 })),
			),
		);
		let agent = &session.agents[0];
		assert_eq!(session.agents.len(), 1);
		assert_eq!((agent.id.as_str(), agent.kind.as_str()), ("main", "main"));
		assert_eq!((agent.parent.as_deref(), agent.agent_type.as_deref()), (None, Some("codex")));
		assert_eq!((agent.status.as_str(), agent.glyph.as_str()), ("idle", "◌"));
		assert_eq!((agent.first_at.as_deref(), agent.last_at.as_deref()), (Some(T0), Some(T1)));
		let kinds: Vec<&str> = session
			.timeline
			.iter()
			.map(|event| event.kind.as_str())
			.collect();
		assert_eq!(kinds, ["codex:prompt", "codex:message"]);
		assert_eq!(session.timeline[1].label, "assistant message");
		let sequences: Vec<usize> = session
			.timeline
			.iter()
			.map(|event| event.sequence)
			.collect();
		assert_eq!(sequences, [0, 1]);
		assert_eq!(session.replay_item_count, session.timeline.len());
		assert_eq!(
			(session.id.as_str(), session.source_path.as_str()),
			("cx-1", "/store/cx-1.jsonl")
		);
	}

	#[test]
	fn a_live_session_follows_and_its_agent_is_active() {
		let session = folded(true, "");
		assert!(session.live && session.following);
		assert_eq!(
			(session.agents[0].status.as_str(), session.agents[0].glyph.as_str()),
			("active", "●")
		);
	}

	#[test]
	fn bookkeeping_stays_off_the_timeline_and_only_its_tokens_are_counted() {
		let session = folded(
			false,
			&format!(
				"{}{}{}{}",
				line("meta", serde_json::json!({ "text": "session start" })),
				line("meta", serde_json::json!({ "text": "model openai/gpt-x", "model": "gpt-x" })),
				line(
					"meta",
					serde_json::json!({ "text": "usage", "model": "gpt-x", "usage": { "input": 9, "output": 10 } })
				),
				line(
					"meta",
					serde_json::json!({ "text": "usage", "model": "gpt-x", "usage": { "output": 20 } })
				),
			),
		);
		assert!(session.timeline.is_empty());
		assert_eq!(session.replay_item_count, 0);
		let agent = &session.agents[0];
		assert_eq!(agent.output_tokens, 30);
		assert_eq!(agent.model.as_deref(), Some("gpt-x"));
	}

	#[test]
	fn the_last_directory_a_transcript_states_wins_and_one_without_any_keeps_the_path_s() {
		let lines = [
			line("text", serde_json::json!({ "cwd": "/first", "model": "m-1" })),
			line("text", serde_json::json!({ "cwd": "/second", "model": "" })),
		]
		.concat();
		let session = fold(meta("codex"), false, parse(lines.as_bytes()).unwrap());
		assert_eq!(session.directory, "/second");
		assert_eq!(session.agents[0].model.as_deref(), Some("m-1"));
		let bare = fold(meta("codex"), false, Vec::new());
		assert_eq!(bare.directory, "");
	}

	#[test]
	fn a_kind_a_later_telos_session_writes_is_shown_by_its_own_name() {
		let lines = [
			line("thinking", serde_json::json!({ "role": "assistant", "text": "hm" })),
			line("compaction", serde_json::json!({ "role": "system", "text": "summary" })),
		]
		.concat();
		let session = fold(meta("pi"), false, parse(lines.as_bytes()).unwrap());
		let events: Vec<(&str, &str)> = session
			.timeline
			.iter()
			.map(|event| (event.kind.as_str(), event.label.as_str()))
			.collect();
		assert_eq!(events, [("pi:thinking", "thinking"), ("pi:compaction", "compaction")]);
		assert!(session.timeline.iter().all(|event| event.detail.is_none()));
	}

	#[test]
	fn a_detail_is_one_line_cut_at_240_characters() {
		let long = format!("{}\n{}", "a".repeat(300), "b".repeat(300));
		let detail = short_text(&long);
		assert!(!detail.contains('\n'));
		assert_eq!(detail.chars().count(), DETAIL_CHARS + 1);
		assert_eq!(short_text("exact"), "exact");
	}
}
