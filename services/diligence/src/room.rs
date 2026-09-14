//! Room model (data-room): fail-closed variant resolution, enum-only access
//! modes, NDA/expiry enforced at serve, server-derived viewer identity.
//!
//! TIMESTAMP LAW: this crate never generates timestamps (chrono is not a
//! dependency). All times arrive as ISO-8601 strings from the caller, and
//! expiry comparisons are PURE STRING COMPARES on the fixed format
//! `YYYY-MM-DDTHH:MM:SSZ` — lexicographic order equals chronological order
//! for exactly that format. Callers must uphold the format; this module
//! documents the law and relies on it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessMode {
    Public,
    Email,
    Passcode,
    Allowlist,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomState {
    /// Serving normally.
    Live,
    /// Unknown variant / lookup error ⇒ zero documents, no fallback (LAW:
    /// a locked room is not a redirect to the default room; fail closed).
    Locked,
    /// Deleted rooms are archives; URL stops serving (HTTP 410 semantics).
    Archived,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomDocument {
    pub slug: String,
    pub nda_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub access_mode: AccessMode,
    pub state: RoomState,
    pub nda_text: Option<String>,
    pub expires_at: Option<String>,
    pub documents: Vec<RoomDocument>,
}

/// The result of a successful serve. `watermarked`/`downloadable` report
/// what is ACTUALLY enforced at serve time, never what flags are merely
/// stored (data-room-skill honesty law — see features.rs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServeOutcome {
    pub slug: String,
    pub watermarked: bool,
    pub downloadable: bool,
}

impl Room {
    /// LAW (source: data-room): resolution fails CLOSED. An unknown viewer
    /// variant or a lookup error yields a Locked room with ZERO documents —
    /// never a fallback to a default or broader room.
    pub fn resolve_for(viewer_email: &str, lookup: impl Fn(&str) -> Option<Room>) -> Room {
        match lookup(viewer_email) {
            Some(room) => room,
            None => Room::locked(format!("locked:{viewer_email}")),
        }
    }

    /// A locked room: serves nothing, holds nothing.
    pub fn locked(id: impl Into<String>) -> Room {
        Room {
            id: id.into(),
            // Most restrictive mode; irrelevant while Locked, but a locked
            // room must never carry a permissive-looking mode.
            access_mode: AccessMode::Allowlist,
            state: RoomState::Locked,
            nda_text: None,
            expires_at: None,
            documents: Vec::new(), // zero documents — fail closed
        }
    }

    /// Serve a document, enforcing room state, document existence, NDA, and
    /// expiry — in that order (source: data-room serve path).
    ///
    /// Expiry uses a pure lexicographic string compare on the fixed format
    /// `YYYY-MM-DDTHH:MM:SSZ` (module TIMESTAMP LAW). `now == expires_at` is
    /// expired: the room serves up to but NOT including the deadline.
    pub fn serve_document(
        &self,
        slug: &str,
        nda_signed_at: Option<&str>,
        now_iso: &str,
    ) -> Result<ServeOutcome, String> {
        match self.state {
            RoomState::Live => {}
            RoomState::Locked => return Err("room locked — fail closed".to_string()),
            RoomState::Archived => return Err("410 gone".to_string()),
        }

        // Unknown slug refuses. There is NO default document — serving a
        // fallback doc for an unknown slug would be a fail-open leak.
        let doc = self
            .documents
            .iter()
            .find(|d| d.slug == slug)
            .ok_or_else(|| {
                format!("unknown document slug '{slug}' — no default document (fail closed)")
            })?;

        if doc.nda_required && nda_signed_at.is_none() {
            return Err("NDA required and unsigned — 403".to_string());
        }

        if let Some(exp) = &self.expires_at {
            if now_iso >= exp.as_str() {
                return Err("room expired — 410".to_string());
            }
        }

        Ok(ServeOutcome {
            slug: doc.slug.clone(),
            // HONESTY LAW (data-room-skill watermark rule): `room_watermark`
            // and `room_allow_download` are StoredOnly — stored but NOT
            // enforced — so the outcome must never claim them. Both stay
            // hardcoded `false` until the features become Enforced.
            watermarked: false,
            downloadable: false,
        })
    }

    /// Change the access mode. The enum IS the validation: only the four
    /// variants exist, and any other string (e.g. a `"magic_link"` typo in
    /// stored JSON) fails at serde parse time — the typo failsafe
    /// (source: data-room, enum-only access modes).
    pub fn grant_access(&mut self, mode: AccessMode) {
        self.access_mode = mode;
    }
}
