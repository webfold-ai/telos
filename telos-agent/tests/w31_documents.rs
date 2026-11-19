//! W31 acceptance tests at the boundary between the notes core and the W02
//! edit anchor (control D10) and the additive `note` event (T7).
//!
//! Run with `cargo test -p telos-agent --test w31_documents`.

use telos_agent::types::{Event, EventKind, NoteEvent};

/// Control D10: the note anchor and the W02 edit anchor are one hash
/// vocabulary. Both are lowercase hex SHA-256 over the raw bytes — a note and
/// an edit must never disagree about "which revision".
#[test]
fn one_hash_vocabulary() {
    let vectors: Vec<&[u8]> = vec![
        b"",
        b"abc",
        b"a revision of a file\n",
        &[0u8, 1, 2, 3, 255, 254],
        "unicode ünïcode\n".as_bytes(),
    ];
    for vector in vectors {
        let note = telos_core::notes::content_hash(vector);
        let edit = telos_agent::tools::hash::content_hash(vector);
        assert_eq!(
            note, edit,
            "the note anchor and the W02 edit anchor MUST agree: {note} != {edit}"
        );
        assert_eq!(note.len(), 64);
    }
}

/// A note's `file_hash` is that same value, so an anchor built from a file and
/// an edit anchor for the same bytes are interchangeable.
#[test]
fn a_note_anchor_uses_the_edit_hash() {
    let bytes = b"hello intent\n";
    let anchor = telos_core::notes::Anchor::from_range(bytes, 0, 5).expect("anchor");
    assert_eq!(
        anchor.file_hash,
        telos_agent::tools::hash::content_hash(bytes)
    );
    assert_eq!(anchor.quote, "hello");
}

/// T7: the `note` event is additive on schema v1 — a v1 log without it replays
/// unchanged, and the new row round-trips with its `note` tag.
#[test]
fn note_event_is_additive_on_schema_v1() {
    let event = EventKind::Note(Box::new(NoteEvent {
        op: "add".into(),
        note_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".into()),
        doc: "src/lib.rs".into(),
        author: "agent:ses_9".into(),
        session: "ses_9".into(),
        kind: Some("comment".into()),
        receipt_id: Some("rcpt_1".into()),
    }));
    assert_eq!(event.tag(), "note");
    let line = serde_json::to_string(&Event::new(7, event)).expect("serialize");
    assert!(line.contains("\"type\":\"note\""), "{line}");
    let back: Event = serde_json::from_str(&line).expect("replay");
    assert_eq!(back.kind.tag(), "note");

    // A v1 line written before the kind existed still replays unchanged.
    let legacy = r#"{"v":1,"seq":0,"type":"assistant_message","turn":1,"content":"x"}"#;
    let back: Event = serde_json::from_str(legacy).expect("legacy replays");
    assert_eq!(back.kind.tag(), "assistant_message");
}

/// An agent-authored note carries `author=agent:<session>` and a receipt; the
/// store refuses a curation that would retract or supersede an operator record.
#[test]
fn agent_records_are_labelled_and_cannot_retract_operator_records() {
    let dir = std::env::temp_dir().join(format!("intent-w31-agent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let store = telos_core::notes::NoteStore::project(&dir);
    let bytes = b"hello world\n";
    let anchor = telos_core::notes::Anchor::from_range(bytes, 0, 5).expect("anchor");
    let operator = store
        .append_annotation(
            "a.txt",
            anchor.clone(),
            "operator note",
            telos_core::notes::NoteKind::Comment,
            telos_core::notes::Author::Operator,
            "ses_op",
            telos_core::notes::LabeledWall::from_system(1),
            None,
            None,
        )
        .expect("operator record");
    let agent = telos_core::notes::Author::Agent {
        session: "ses_agent".into(),
    };
    assert_eq!(agent.as_wire(), "agent:ses_agent");
    let refused = store.retract(
        &operator,
        "agent tries to retract",
        agent.clone(),
        "ses_agent",
        telos_core::notes::LabeledWall::from_system(2),
        Some("rcpt_1".into()),
    );
    assert!(
        refused.is_err(),
        "an agent MUST NOT retract an operator record"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
