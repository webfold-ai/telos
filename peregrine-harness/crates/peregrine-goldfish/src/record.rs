//! The `caretaker.review-loop/1` record a finished loop leaves behind.
//!
//! Peregrine/caretaker's `caretaker-gate review-loop` verifies it. Output only,
//! so a small JSON writer is enough and this crate stays dependency-free.

use std::fmt::Write as _;

use crate::{
	persona::REVIEWER_TOOLS,
	review_loop::{LoopResult, ReviewerRecord, RoundRecord},
};

pub const SCHEMA_ID: &str = "caretaker.review-loop/1";

fn json_string(out: &mut String, s: &str) {
	out.push('"');
	for c in s.chars() {
		match c {
			'"' => out.push_str("\\\""),
			'\\' => out.push_str("\\\\"),
			'\n' => out.push_str("\\n"),
			'\r' => out.push_str("\\r"),
			'\t' => out.push_str("\\t"),
			c if (c as u32) < 0x20 || c == '\u{7f}' || c == '\u{2028}' || c == '\u{2029}' => {
				let _ = write!(out, "\\u{:04x}", c as u32);
			},
			c => out.push(c),
		}
	}
	out.push('"');
}

fn json_array<T>(out: &mut String, items: &[T], mut each: impl FnMut(&mut String, &T)) {
	out.push('[');
	for (i, item) in items.iter().enumerate() {
		if i > 0 {
			out.push(',');
		}
		each(out, item);
	}
	out.push(']');
}

fn reviewer_json(out: &mut String, r: &ReviewerRecord) {
	out.push_str("{\"reviewer\":");
	json_string(out, &r.reviewer);
	out.push_str(",\"instance\":");
	json_string(out, &r.instance);
	out.push_str(",\"status\":");
	json_string(out, r.status.as_str());
	let _ = write!(out, ",\"attempts\":{}", r.attempts);
	// The context type cannot carry a conversation, so this is a statement of fact,
	// not a hope.
	out.push_str(",\"conversation_history\":false,\"tools\":");
	json_array(out, &REVIEWER_TOOLS, |o, t| json_string(o, t));
	out.push_str(",\"inputs\":");
	json_array(out, &r.inputs, |o, (role, path)| {
		o.push_str("{\"role\":");
		json_string(o, role);
		o.push_str(",\"path\":");
		json_string(o, path);
		o.push('}');
	});
	out.push_str(",\"findings\":");
	json_array(out, &r.findings, |o, f| {
		o.push_str("{\"id\":");
		json_string(o, &f.id);
		o.push_str(",\"severity\":");
		json_string(o, f.severity.as_str());
		o.push_str(",\"scope\":");
		json_string(o, &f.scope);
		let _ = write!(o, ",\"settled\":{}}}", f.settled);
	});
	out.push('}');
}

fn round_json(out: &mut String, r: &RoundRecord) {
	let _ = write!(out, "{{\"round\":{},\"clean\":{},\"reviewers\":", r.round, r.clean);
	json_array(out, &r.reviewers, reviewer_json);
	out.push('}');
}

/// Serialize a finished loop. `target` is the draft path the loop reviewed.
pub fn to_json(target: &str, result: &LoopResult) -> String {
	let mut out = String::new();
	let _ = write!(out, "{{\"schema\":\"{SCHEMA_ID}\",\"target\":");
	json_string(&mut out, target);
	out.push_str(",\"harness\":{\"fresh_context_spawn\":true},\"draft_references\":");
	json_array(&mut out, &result.draft_references, |o, p| json_string(o, p));
	out.push_str(",\"rounds\":");
	json_array(&mut out, &result.rounds, round_json);
	out.push_str(",\"outcome\":");
	json_string(&mut out, result.outcome.as_str());
	out.push('}');
	out
}
