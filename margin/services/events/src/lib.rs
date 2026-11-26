//! margin-events — Margin's append-only state-transition surface.
//!
//! ## What this is
//!
//! Every Margin operating-loop transition (`DISCOVER → … → REINVEST`) and
//! every `WorkOrder` state change publishes one event. The event is durable,
//! content-addressed, and addressable by a stable URI so any consumer —
//! `ptyktos ops margin events tail`, the personal-assistant feed, an MCP
//! client subscribed via `subscriptions/listen`, or a Slack/email adapter —
//! can find it without polling a bespoke endpoint.
//!
//! ## Why it writes the hcom lake directly
//!
//! `conduit::hcom` is the canonical coordination bus, and its storage is a
//! `kleis::kvlog` collection named `hcom` under `$HCOM_LEDGER` (default
//! `~/.syndesi/hcom.lake`) — see `conduit/src/hcom.rs::hcom_lake_for`.
//!
//! Margin writes that same lake, in that same key format, rather than
//! re-implementing a bus. That is deliberate:
//!
//! - **No duplication.** The key format, the collection name, the hex-value
//!   encoding and the dedup-by-content-hash rule are copied verbatim from
//!   `conduit/src/hcom.rs::append_hcom_event`, so events written here are
//!   indistinguishable from events conduit writes.
//! - **No HTTP dependency.** `conduit`'s catalog server exposes no
//!   `/api/v1/hcom/*` route; the `POST /api/v1/hcom/publish` endpoint named in
//!   `ptyktos-coding-agent/extensions/conduit-helpers.ts` does not exist. The
//!   durable substrate is `kleis::kvlog`, so Margin writes there.
//! - **Convergent.** When `conduit` builds again, `conduit::hcom` reads these
//!   events with zero changes, because they are already in its lake.
//!
//! See `docs/GROK-CONDUIT-AIGATEWAY-TELOS-MEMORYFOLD-CARETAKERD-PTYKTOSAPI.md`
//! sections 3 and 8 for the full audit.
//!
//! ## The wire format (identical to `conduit::hcom`)
//!
//! ```text
//! lake dir : $HCOM_LEDGER, else $HOME/.syndesi/hcom.lake
//! collection: "hcom"
//! key      : hcom:{session_id}|{kind}|{agent_id}|{body_hash:016x}
//! value    : hex(body bytes)
//! ```
//!
//! `body_hash` makes the ref stable per event body, so **reads** of the same
//! event are idempotent: `get()` always returns the same value no matter how
//! many times the event was published.
//!
//! It is NOT a log-level dedup. `kleis::kvlog` is an append-only AOF:
//! `set()` always appends a line, so re-publishing the same event N times
//! writes N lines with the same key. That is deliberate for an audit ledger —
//! a replay of a state transition is itself evidence — but callers that need
//! exactly-once *storage* must check `read_back` first. See
//! `tests::replaying_an_event_appends_but_reads_are_idempotent`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use kleis::kvlog::Kvlog;

/// The hcom lake directory — `$HCOM_LEDGER` or `~/.syndesi/hcom.lake`.
///
/// Mirrors `conduit::hcom::hcom_lake_dir()`. Kept identical on purpose: if
/// these ever diverge, Margin's events stop being visible to conduit.
pub fn hcom_lake_dir() -> PathBuf {
    if let Ok(p) = std::env::var("HCOM_LEDGER") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    Path::new(&home).join(".syndesi").join("hcom.lake")
}

/// The collection name inside the lake. Must equal `conduit::hcom`'s `"hcom"`.
pub const HCOM_COLLECTION: &str = "hcom";

/// Hex-encode bytes the way conduit's `hex_encode` does (lowercase, 2 chars
/// per byte). Reimplemented because conduit does not export it.
fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Build the hcom key for an event.
///
/// Verbatim from `conduit::hcom::append_hcom_event`: the body hash makes the
/// ref stable per event body, so repeated publishes of one event read back
/// identically. It does not collapse the append-only log; see the module docs.
pub fn hcom_key(session_id: &str, kind: &str, agent_id: &str, body: &str) -> String {
    let mut h = DefaultHasher::new();
    body.hash(&mut h);
    format!("{session_id}|{kind}|{agent_id}|{:016x}", h.finish())
}

/// The stable, consumer-facing URI for a Margin event.
///
/// Scheme is `ptyktos://` to match the substrate's existing convention
/// (e.g. `ptyktos://agent_architecture/runtime_environment`) rather than
/// inventing an `event://` scheme only Margin uses. An MCP client can
/// `subscriptions/listen` on this URI and then `resources/read` it.
pub fn event_uri(workorder_id: &str, state: &str) -> String {
    format!("ptyktos://margin/{workorder_id}/{state}")
}

/// A published Margin event.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MarginEvent {
    /// The `WorkOrder` this transition belongs to.
    pub workorder_id: String,
    /// The state entered (`discover`, `market`, `reconcile`, …).
    pub state: String,
    /// The consumer-facing URI (`ptyktos://margin/<workorder_id>/<state>`).
    pub uri: String,
    /// The event body (JSON). Stored hex-encoded in the lake.
    pub body: String,
    /// The hcom key this event was written under.
    pub key: String,
}

/// An error from the event surface. Never panics on I/O; the caller decides
/// whether a failed publish is fatal (it is not — a dropped event degrades
/// the feed, it does not corrupt the ledger).
#[derive(Debug)]
pub enum EventError {
    /// The lake could not be opened or appended to.
    Io(std::io::Error),
    /// The lake's kvlog refused to open: an I/O failure, a corrupt record or a torn tail. Kept whole so the
    /// caller can tell a corrupt lake from a missing directory.
    Kvlog(kleis::kvlog::KvlogError),
    /// The body was not valid JSON.
    Serialize(serde_json::Error),
}

impl std::fmt::Display for EventError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EventError::Io(e) => write!(f, "event lake io: {e}"),
            EventError::Kvlog(e) => write!(f, "event lake: {e}"),
            EventError::Serialize(e) => write!(f, "event body serialize: {e}"),
        }
    }
}

impl std::error::Error for EventError {}

/// The Margin event publisher. Opens the hcom lake once and reuses it.
pub struct EventPublisher {
    lake: Mutex<Kvlog>,
    session_id: String,
    agent_id: String,
}

impl EventPublisher {
    /// Open (or create) the hcom lake at the conventional path.
    pub fn open() -> Result<Self, EventError> {
        Self::open_at(hcom_lake_dir())
    }

    /// Open the lake at an explicit directory (used by tests, and by
    /// multi-tenant deployments that pin `HCOM_LEDGER` per tenant).
    pub fn open_at(dir: PathBuf) -> Result<Self, EventError> {
        let kvlog = Kvlog::open(&dir, HCOM_COLLECTION).map_err(EventError::Kvlog)?;
        Ok(Self {
            lake: Mutex::new(kvlog),
            session_id: "margin".to_string(),
            agent_id: "margin-control-plane".to_string(),
        })
    }

    /// Override the session/agent identity written into every hcom key.
    pub fn with_identity(mut self, session_id: &str, agent_id: &str) -> Self {
        self.session_id = session_id.to_string();
        self.agent_id = agent_id.to_string();
        self
    }

    /// Publish one state transition. Returns the stored event.
    ///
    /// The body must be a JSON object; the `uri` is derived from the
    /// workorder + state so a consumer can always reconstruct it.
    pub fn publish(
        &self,
        workorder_id: &str,
        state: &str,
        body: &serde_json::Value,
    ) -> Result<MarginEvent, EventError> {
        let body_text = serde_json::to_string(body).map_err(EventError::Serialize)?;
        let key = hcom_key(&self.session_id, state, &self.agent_id, &body_text);
        let lake_key = format!("hcom:{key}");

        {
            let mut lake = self.lake.lock().unwrap_or_else(|e| e.into_inner());
            lake.set(&lake_key, &hex_encode(body_text.as_bytes()))
                .map_err(EventError::Io)?;
        }

        Ok(MarginEvent {
            workorder_id: workorder_id.to_string(),
            state: state.to_string(),
            uri: event_uri(workorder_id, state),
            key,
            body: body_text,
        })
    }

    /// Read one event back by workorder + state + body.
    ///
    /// Present so consumers (and the e2e test) can prove the write actually
    /// landed, rather than trusting the returned struct. Returns `None` when
    /// the key is absent, when the stored value is not valid hex, or when it
    /// is odd-length — it never panics on a malformed or foreign record.
    pub fn read_back(&self, key: &str) -> Option<String> {
        let lake = self.lake.lock().unwrap_or_else(|e| e.into_inner());
        let hexed = lake.get(&format!("hcom:{key}"))?;
        // Byte-indexed loop: `get` returns ASCII hex for anything this crate
        // writes, but the lake is shared with conduit, so a foreign or
        // truncated value must not panic the reader.
        if hexed.len() % 2 != 0 {
            return None;
        }
        let bytes = hexed.as_bytes();
        let mut out = Vec::with_capacity(bytes.len() / 2);
        for pair in bytes.chunks_exact(2) {
            let hi = (pair[0] as char).to_digit(16)?;
            let lo = (pair[1] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_lake() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "margin-events-test-{}-{:?}",
            uuid::Uuid::new_v4(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp lake");
        dir
    }

    #[test]
    fn uri_uses_the_ptyktos_scheme() {
        assert_eq!(
            event_uri("wo-42", "reconcile"),
            "ptyktos://margin/wo-42/reconcile"
        );
    }

    #[test]
    fn publish_round_trips_through_the_lake() {
        let dir = tmp_lake();
        let pub_ = EventPublisher::open_at(dir).expect("open lake");
        let body = serde_json::json!({"delta": "-12.50", "entity": "acme"});

        let ev = pub_.publish("wo-1", "discover", &body).expect("publish");

        // The URI is reconstructible and points at the event we just wrote.
        assert_eq!(ev.uri, "ptyktos://margin/wo-1/discover");
        // The body is what we handed in.
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&ev.body).expect("json"),
            body
        );
        // And it is actually durable — read it back out of the lake.
        let stored = pub_.read_back(&ev.key).expect("event readable from lake");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&stored).expect("json"),
            body
        );
    }

    #[test]
    fn replaying_an_event_appends_but_reads_are_idempotent() {
        // The honest version of the dedup property, verified against the lake
        // rather than against the key we just computed ourselves.
        //
        // Previously this test only asserted `a.key == b.key`, which is true by
        // construction and proved nothing: kleis::kvlog is an append-only AOF,
        // so N identical publishes write N lines. A probe caught that the
        // "dedup by construction" claim was false at the log level.
        let dir = tmp_lake();
        let pub_ = EventPublisher::open_at(dir.clone()).expect("open lake");
        let body = serde_json::json!({"state": "same"});

        let first = pub_.publish("wo-2", "screen", &body).expect("first");
        let first_read = pub_.read_back(&first.key).expect("read after first publish");

        for _ in 0..4 {
            let again = pub_.publish("wo-2", "screen", &body).expect("replay");
            assert_eq!(again.key, first.key, "the key must be stable across replays");
        }

        // Reads are idempotent: the value is unchanged by the replays.
        let after = pub_.read_back(&first.key).expect("read after replays");
        assert_eq!(after, first_read, "replays must not change what a read returns");

        // Storage is append-only: the replays are recorded, not collapsed.
        // That is the intended behaviour for an audit ledger — a replay of a
        // state transition is itself evidence — but it means the lake grows,
        // and callers wanting exactly-once storage must read first.
        let mut lines = 0usize;
        for entry in std::fs::read_dir(&dir).expect("read lake dir") {
            let path = entry.expect("dir entry").path();
            if path.is_file() {
                lines += std::fs::read_to_string(&path)
                    .expect("read lake file")
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count();
            }
        }
        assert_eq!(lines, 5, "five publishes must append five records");
    }

    #[test]
    fn read_back_rejects_malformed_and_odd_length_values() {
        // The lake is shared with conduit, so a foreign or truncated value
        // must not panic the reader. Before this guard, read_back indexed
        // `hexed[i..i+2]` over a `0..len` range and panicked on odd length.
        let dir = tmp_lake();
        let pub_ = EventPublisher::open_at(dir.clone()).expect("open lake");

        // Absent key.
        assert!(pub_.read_back("no-such-key").is_none());

        // Write a value the reader must refuse: odd length.
        {
            let mut lake = kleis::kvlog::Kvlog::open(&dir, HCOM_COLLECTION).expect("reopen lake");
            lake.set("hcom:odd", "abc").expect("write odd-length value");
            lake.set("hcom:bad", "zzzz").expect("write non-hex value");
        }
        assert!(pub_.read_back("odd").is_none(), "odd-length value must be rejected");
        assert!(pub_.read_back("bad").is_none(), "non-hex value must be rejected");

        // A well-formed value still reads back.
        let ev = pub_
            .publish("wo-ok", "verify", &serde_json::json!({"ok": true}))
            .expect("publish");
        assert!(pub_.read_back(&ev.key).is_some(), "valid value must still read");
    }

    #[test]
    fn different_bodies_produce_different_keys() {
        let dir = tmp_lake();
        let pub_ = EventPublisher::open_at(dir).expect("open lake");
        let a = pub_
            .publish("wo-3", "screen", &serde_json::json!({"n": 1}))
            .expect("first");
        let b = pub_
            .publish("wo-3", "screen", &serde_json::json!({"n": 2}))
            .expect("second");
        assert_ne!(a.key, b.key);
    }

    #[test]
    fn key_format_matches_the_conduit_hcom_shape() {
        // Guards the copy of conduit's key format. If conduit ever changes
        // its key shape, this test is where we find out.
        let key = hcom_key("margin", "verify", "margin-control-plane", "{\"a\":1}");
        let parts: Vec<&str> = key.split('|').collect();
        assert_eq!(parts.len(), 4, "session|kind|agent|hash");
        assert_eq!(parts[0], "margin");
        assert_eq!(parts[1], "verify");
        assert_eq!(parts[2], "margin-control-plane");
        assert_eq!(parts[3].len(), 16, "body hash is 16 hex chars");
    }

    #[test]
    fn hex_encoding_is_lowercase_and_two_chars_per_byte() {
        assert_eq!(hex_encode(&[0x00, 0x0f, 0xff]), "000fff");
        assert_eq!(hex_encode(b"ab"), "6162");
    }

    #[test]
    fn identity_override_changes_the_key_but_not_the_uri() {
        let dir = tmp_lake();
        let pub_ = EventPublisher::open_at(dir)
            .expect("open")
            .with_identity("tenant-a", "operator-7");
        let ev = pub_
            .publish("wo-4", "reinvest", &serde_json::json!({"ok": true}))
            .expect("publish");
        assert!(ev.key.starts_with("tenant-a|reinvest|operator-7|"));
        // The URI is consumer-facing and identity-independent.
        assert_eq!(ev.uri, "ptyktos://margin/wo-4/reinvest");
    }

    #[test]
    fn a_conduit_reader_can_open_our_events() {
        // The cross-compat property that matters most: `conduit::hcom` reads
        // the lake by opening collection "hcom" and looking up `hcom:{key}`.
        // If Margin wrote to a different collection, or used a different key
        // prefix, conduit would silently see an empty bus. This test opens
        // the lake exactly the way conduit does and reads our event back.
        let dir = tmp_lake();
        let ev = EventPublisher::open_at(dir.clone())
            .expect("open publisher")
            .publish("wo-5", "attribute", &serde_json::json!({"amount": "10.00"}))
            .expect("publish");

        // This is conduit's read path, verbatim: Kvlog::open(dir, "hcom").
        let reader = Kvlog::open(&dir, HCOM_COLLECTION).expect("conduit-style open");
        let raw = reader
            .get(&format!("hcom:{}", ev.key))
            .expect("conduit reader must see the event");

        // The stored value is hex; decoding it must give back our JSON body.
        let bytes: Vec<u8> = raw
            .as_bytes()
            .chunks(2)
            .filter_map(|c| {
                let s = std::str::from_utf8(c).ok()?;
                u8::from_str_radix(s, 16).ok()
            })
            .collect();
        let decoded: serde_json::Value =
            serde_json::from_slice(&bytes).expect("decoded body is json");
        assert_eq!(decoded, serde_json::json!({"amount": "10.00"}));
    }

    #[test]
    fn collection_name_matches_conduit() {
        // conduit/src/hcom.rs: `Kvlog::open(&dir, "hcom")`. If this constant
        // drifts, conduit stops reading Margin's events.
        assert_eq!(HCOM_COLLECTION, "hcom");
    }

    #[test]
    fn lake_dir_honours_hcom_ledger_then_falls_back_to_syndesi() {
        // Multi-tenant deployments pin HCOM_LEDGER; otherwise both Margin and
        // conduit must land on $HOME/.syndesi/hcom.lake. If these two ever
        // disagree, Margin writes events conduit never reads.
        //
        // Uses a scratch HOME so the fallback branch is asserted without
        // touching the real one. No other test reads these vars.
        let scratch = tmp_lake();
        let prior_home = std::env::var("HOME").ok();
        let prior_ledger = std::env::var("HCOM_LEDGER").ok();

        // Branch 1: HCOM_LEDGER wins.
        std::env::set_var("HCOM_LEDGER", &scratch);
        std::env::set_var("HOME", "/nonexistent-home");
        assert_eq!(hcom_lake_dir(), scratch);

        // Branch 2: unset, so the $HOME/.syndesi/hcom.lake default applies.
        std::env::remove_var("HCOM_LEDGER");
        assert_eq!(
            hcom_lake_dir(),
            Path::new("/nonexistent-home")
                .join(".syndesi")
                .join("hcom.lake")
        );

        // Restore whatever the process had.
        match prior_ledger {
            Some(v) => std::env::set_var("HCOM_LEDGER", v),
            None => std::env::remove_var("HCOM_LEDGER"),
        }
        match prior_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
    }
}
