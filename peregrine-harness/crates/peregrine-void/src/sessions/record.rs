//! One canonical transcript as `telos-session import` writes it: a line per
//! `telos.session.v1` record.

use chrono::{DateTime, Utc};
use serde::Deserialize;

/// One canonical record.
///
/// `telos-session` leaves an empty field out and may add fields, so every
/// field but `kind` is read as absent by default and the rest are ignored.
#[derive(Debug, Deserialize)]
pub struct Record {
	pub(super) kind:      String,
	#[serde(default)]
	pub(super) role:      String,
	#[serde(default)]
	pub(super) text:      String,
	#[serde(default)]
	pub(super) tool_name: String,
	#[serde(default)]
	pub(super) call_id:   String,
	#[serde(default)]
	pub(super) args:      String,
	#[serde(default)]
	ts:                   String,
	#[serde(default)]
	pub(super) cwd:       String,
	#[serde(default)]
	pub(super) model:     String,
	#[serde(default)]
	pub(super) usage:     Option<Usage>,
}

/// The token count of one model response, carried by a `meta` record whose
/// text is `usage`. Only `output` is read.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Usage {
	#[serde(default)]
	pub output: u64,
}

/// Read `telos-session import` output as canonical records.
///
/// Output that is not the canonical schema is an error: a session shown with
/// less in it than it holds is worse than one that says it could not be read.
/// The error names the record's position, never its words.
pub fn parse(stdout: &[u8]) -> Result<Vec<Record>, String> {
	String::from_utf8_lossy(stdout)
		.lines()
		.filter(|line| !line.trim().is_empty())
		.enumerate()
		.map(|(index, line)| {
			serde_json::from_str::<Record>(line).map_err(|error| {
				format!("record {} is not a canonical transcript line: {error}", index + 1)
			})
		})
		.collect()
}

impl Record {
	/// When the record happened, as an instant.
	pub fn timestamp(&self) -> Option<DateTime<Utc>> {
		DateTime::parse_from_rfc3339(&self.ts)
			.ok()
			.map(|ts| ts.with_timezone(&Utc))
	}
}

/// An instant in the timestamp form the panel's strings carry.
pub fn format_ts(ts: DateTime<Utc>) -> String {
	ts.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// One canonical line as `telos-session` writes it: `kind` plus the given
/// fields.
#[cfg(test)]
pub(super) fn line(kind: &str, fields: serde_json::Value) -> String {
	let mut value = serde_json::json!({ "kind": kind });
	for (key, field) in fields.as_object().expect("fields is an object") {
		value[key] = field.clone();
	}
	format!("{value}\n")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn output_that_is_not_canonical_is_an_error_naming_the_record_s_position() {
		let error = parse(b"{\"schema\":\"telos.session.v1\"}\n{\"kind\":\"text\"}\n").unwrap_err();
		assert!(error.starts_with("record 1 is not a canonical transcript line"), "{error}");
		assert!(!error.contains("schema"), "the error does not echo the record: {error}");
	}

	#[test]
	fn blank_lines_are_no_records_and_absent_fields_are_empty() {
		let records = parse(b"\n {\"kind\":\"tool_call\",\"call_id\":\"c1\"}\n\n").unwrap();
		assert_eq!(records.len(), 1);
		assert_eq!((records[0].kind.as_str(), records[0].call_id.as_str()), ("tool_call", "c1"));
		assert!(records[0].text.is_empty() && records[0].ts.is_empty());
		assert_eq!(records[0].timestamp(), None);
	}

	#[test]
	fn a_canonical_timestamp_is_read_to_the_millisecond() {
		let records = parse(
			b"{\"kind\":\"text\",\"ts\":\"2026-11-07T09:18:03.509Z\",\"usage\":{\"output\":7}}\n",
		)
		.unwrap();
		assert_eq!(
			records[0].timestamp().map(format_ts).as_deref(),
			Some("2026-11-07T09:18:03.509Z")
		);
		assert_eq!(records[0].usage.map(|usage| usage.output), Some(7));
	}
}
