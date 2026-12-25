//! Tool calls paired with their results.

use std::collections::{HashMap, VecDeque};

use chrono::{DateTime, Utc};

use super::{
	ActivityTool,
	fold::short_text,
	record::{Record, format_ts},
};

/// A call's state before its result arrives.
const PENDING: &str = "pending";
/// A call's state once its result arrived. The canonical record has no error
/// flag, so a failed result reads the same as a successful one.
const OK: &str = "ok";

/// An open call: where it sits in the log, and when it started.
type Open = (usize, Option<DateTime<Utc>>);

/// The tool calls of one transcript, paired with their results by `call_id`.
/// Calls that share an id are answered in order.
#[derive(Default)]
struct ToolLog {
	tools: Vec<ActivityTool>,
	open:  HashMap<String, VecDeque<Open>>,
}

impl ToolLog {
	fn call(&mut self, record: &Record, ts: Option<DateTime<Utc>>) {
		self
			.open
			.entry(record.call_id.clone())
			.or_default()
			.push_back((self.tools.len(), ts));
		self.tools.push(ActivityTool {
			id:          record.call_id.clone(),
			name:        record.tool_name.clone(),
			summary:     Some(short_text(&record.args)),
			state:       PENDING.into(),
			started_at:  ts.map(format_ts),
			ended_at:    None,
			duration_ms: None,
		});
	}

	/// Answer the oldest open call with the record's id. A result for an id
	/// nobody called is dropped, never held for a later call.
	fn result(&mut self, record: &Record, ts: Option<DateTime<Utc>>) {
		let answered = self
			.open
			.get_mut(&record.call_id)
			.and_then(|open| open.pop_front());
		let Some((index, started)) = answered else {
			return;
		};
		let tool = &mut self.tools[index];
		tool.state = OK.into();
		tool.ended_at = ts.map(format_ts);
		tool.duration_ms = match (started, ts) {
			(Some(started), Some(ended)) => Some((ended - started).num_milliseconds().max(0)),
			_ => None,
		};
	}
}

/// Fold a transcript's `tool_call` and `tool_result` records into its tool
/// calls.
pub fn tools(records: &[Record]) -> Vec<ActivityTool> {
	let mut log = ToolLog::default();
	for record in records {
		let ts = record.timestamp();
		match record.kind.as_str() {
			"tool_call" => log.call(record, ts),
			"tool_result" => log.result(record, ts),
			_ => {},
		}
	}
	log.tools
}

#[cfg(test)]
mod tests {
	use super::{super::record::parse, *};

	fn folded(lines: &str) -> Vec<ActivityTool> {
		tools(&parse(lines.as_bytes()).unwrap())
	}

	const CALL: &str = "{\"kind\":\"tool_call\",\"role\":\"assistant\",\"tool_name\":\"shell\",\"call_id\":\"c1\",\"args\":\"{\\\"cmd\\\":\\\"ls\\\"}\",\"ts\":\"2026-01-01T00:00:00.000Z\"}\n";
	const RESULT: &str = "{\"kind\":\"tool_result\",\"role\":\"tool\",\"call_id\":\"c1\",\"text\":\"a b\",\"ts\":\"2026-01-01T00:00:02.500Z\"}\n";

	#[test]
	fn a_call_and_its_result_pair_into_one_finished_tool() {
		let calls = folded(&format!("{CALL}{RESULT}"));
		assert_eq!(calls.len(), 1);
		let tool = &calls[0];
		assert_eq!((tool.id.as_str(), tool.name.as_str()), ("c1", "shell"));
		assert_eq!(tool.state, "ok");
		assert_eq!(tool.started_at.as_deref(), Some("2026-01-01T00:00:00.000Z"));
		assert_eq!(tool.ended_at.as_deref(), Some("2026-01-01T00:00:02.500Z"));
		assert_eq!(tool.duration_ms, Some(2500));
	}

	#[test]
	fn a_call_without_a_result_stays_pending() {
		// A result for an id nobody called is dropped, not held for the call after it.
		let calls = folded(&format!("{RESULT}{CALL}"));
		assert_eq!(calls.len(), 1);
		assert_eq!(calls[0].state, "pending");
		assert_eq!((calls[0].ended_at.as_deref(), calls[0].duration_ms), (None, None));
	}

	#[test]
	fn calls_sharing_an_id_are_answered_in_order() {
		let calls = folded(&format!("{CALL}{CALL}{RESULT}"));
		assert_eq!(calls.len(), 2);
		assert_eq!((calls[0].state.as_str(), calls[1].state.as_str()), ("ok", "pending"));
	}
}
