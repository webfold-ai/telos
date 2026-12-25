//! The timeline events a canonical transcript's records stand for.

use chrono::{DateTime, Utc};

use super::record::{format_ts, Record};
use super::ActivityEvent;

/// The detail an event or a tool summary carries: one line, this many characters.
pub(super) const DETAIL_CHARS: usize = 240;

/// The timeline event a record stands for. `None` for `meta`, the
/// transcript's bookkeeping (usage, the session start, model changes).
pub fn event_of(provider: &str, record: &Record, ts: Option<DateTime<Utc>>) -> Option<ActivityEvent> {
    let (kind, label, detail, actor) = match (record.kind.as_str(), record.role.as_str()) {
        ("text", "user") => {
            ("prompt", "user prompt".into(), Some(short_text(&record.text)), "user")
        }
        ("text", "assistant") => {
            ("message", "assistant message".into(), Some(short_text(&record.text)), "main")
        }
        ("tool_call", _) => {
            ("tool", format!("tool · {}", record.tool_name), Some(short_text(&record.args)), "main")
        }
        ("tool_result", _) => {
            ("tool-result", "tool result".into(), Some(short_text(&record.text)), "tool")
        }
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
    let mut chars = text.replace('\n', " ").chars();
    let head: String = chars.by_ref().take(DETAIL_CHARS).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::super::record::{line, parse};
    use super::*;

    const T0: &str = "2026-01-01T00:00:00.000Z";

    /// `(kind, label, actor, has a detail)` per event a transcript's lines stand for.
    fn events(lines: &[String]) -> Vec<(String, String, String, bool)> {
        parse(lines.concat().as_bytes())
            .unwrap()
            .iter()
            .filter_map(|record| event_of("codex", record, record.timestamp()))
            .map(|event| {
                (
                    event.kind,
                    event.label,
                    event.actor,
                    event.detail.is_some(),
                )
            })
            .collect()
    }

    #[test]
    fn each_record_kind_becomes_the_event_the_panel_labels_and_bookkeeping_becomes_none() {
        let shown = events(&[
            line("text", serde_json::json!({ "role": "user", "text": "fix it", "ts": T0 })),
            line("text", serde_json::json!({ "role": "assistant", "text": "done" })),
            line("tool_call", serde_json::json!({ "tool_name": "shell", "args": "{\"cmd\":\"ls\"}" })),
            line("tool_result", serde_json::json!({ "text": "a b" })),
            line("meta", serde_json::json!({ "text": "session start" })),
            line("meta", serde_json::json!({ "text": "usage", "usage": { "output": 9 } })),
        ]);
        let expected = [
            ("codex:prompt", "user prompt", "user", true),
            ("codex:message", "assistant message", "main", true),
            ("codex:tool", "tool · shell", "main", true),
            ("codex:tool-result", "tool result", "tool", true),
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn an_event_carries_its_record_s_timestamp_only_when_the_record_has_one() {
        let records = parse(
            line("text", serde_json::json!({ "role": "user", "text": "a", "ts": T0 })).as_bytes(),
        )
        .unwrap();
        assert_eq!(event_of("pi", &records[0], records[0].timestamp()).unwrap().timestamp.as_deref(), Some(T0));
        let undated = parse(line("text", serde_json::json!({ "role": "user", "text": "a" })).as_bytes()).unwrap();
        assert_eq!(event_of("pi", &undated[0], undated[0].timestamp()).unwrap().timestamp, None);
    }

    #[test]
    fn a_kind_a_later_telos_session_writes_is_shown_by_its_own_name() {
        // A compaction and an unknown kind each become one event, without a detail.
        let shown = events(&[
            line("compaction", serde_json::json!({ "role": "system", "text": "summary" })),
            line("thinking", serde_json::json!({ "role": "assistant", "text": "hm" })),
        ]);
        let expected = [
            ("codex:compaction", "compaction", "system", false),
            ("codex:thinking", "thinking", "assistant", false),
        ];
        assert_eq!(shown, expected);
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
