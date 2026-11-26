//! The three honesty laws, pinned by test:
//!
//! - features (source repo: data-room-skill) — enforced-vs-stored honesty:
//!   a StoredOnly flag is never claimable; only Enforced features may be
//!   asserted in marketing/publish material.
//! - room (source repo: data-room) — fail-closed resolution (lookup error ⇒
//!   Locked, zero documents, NO fallback), NDA/expiry enforced at serve
//!   time, enum-only access modes as the typo failsafe.
//! - supersede (source repo: kalsin) — supersession invariants (no self, no
//!   pinned, no chains, no duplicates), transitive head-following, and
//!   effective-facts filtering.
//!
//! Timestamp law exercised here: all times are ISO strings in the fixed
//! format `YYYY-MM-DDTHH:MM:SSZ`, so expiry is a pure lexicographic compare
//! and `now == expires_at` is expired.

use margin_diligence::features::{EnforcementStatus, FeatureRegistry};
use margin_diligence::room::{AccessMode, Room, RoomDocument, RoomState};
use margin_diligence::supersede::{FactId, Supersession, SupersessionIndex};

const NOW: &str = "2026-09-15T12:00:00Z";

fn fid(s: &str) -> FactId {
    FactId(s.to_string())
}

fn sup(old: &str, new: &str) -> Supersession {
    Supersession {
        old: fid(old),
        new: fid(new),
        superseded_by_document: "doc-2".to_string(),
        at: NOW.to_string(),
    }
}

fn live_room() -> Room {
    Room {
        id: "room-1".to_string(),
        access_mode: AccessMode::Email,
        state: RoomState::Live,
        nda_text: Some("standard NDA".to_string()),
        expires_at: None,
        documents: vec![
            RoomDocument {
                slug: "deck".to_string(),
                nda_required: true,
            },
            RoomDocument {
                slug: "financials".to_string(),
                nda_required: false,
            },
        ],
    }
}

// ---------------------------------------------------------------- features

/// data-room-skill watermark rule: a StoredOnly flag must refuse the claim.
#[test]
fn stored_only_watermark_refuses_claim() {
    let registry = FeatureRegistry::seed_margin();
    let err = registry.assert_claimable("room_watermark").unwrap_err();
    assert!(err.contains("stored but NOT enforced"), "got: {err}");
    assert!(err.contains("room_watermark"), "got: {err}");
}

/// An Enforced feature is claimable.
#[test]
fn enforced_evidence_stamp_is_claimable() {
    let registry = FeatureRegistry::seed_margin();
    assert!(registry.assert_claimable("evidence_stamp").is_ok());
    assert!(registry.assert_claimable("nda_gate").is_ok());
}

/// Unknown and NotReal features refuse as nonexistent.
#[test]
fn unknown_feature_refuses() {
    let mut registry = FeatureRegistry::seed_margin();
    registry.register("ai_blockchain_synergy", EnforcementStatus::NotReal);
    assert_eq!(
        registry.assert_claimable("no_such_feature").unwrap_err(),
        "feature does not exist"
    );
    assert_eq!(
        registry
            .assert_claimable("ai_blockchain_synergy")
            .unwrap_err(),
        "feature does not exist"
    );
}

/// claimable_features() is exactly the Enforced set — what marketing may say.
#[test]
fn claimable_features_are_only_enforced() {
    let registry = FeatureRegistry::seed_margin();
    let claimable = registry.claimable_features();
    assert_eq!(
        claimable,
        vec![
            "evidence_stamp",
            "nda_gate",
            "room_expiry",
            "viewer_analytics_identity"
        ]
    );
    assert!(!claimable.contains(&"room_watermark"));
    assert!(!claimable.contains(&"room_allow_download"));
}

// -------------------------------------------------------------------- room

/// A locked room holds zero documents — fail closed.
#[test]
fn locked_room_has_zero_documents() {
    let room = Room::locked("room-x");
    assert_eq!(room.state, RoomState::Locked);
    assert!(room.documents.is_empty());
}

/// data-room LAW: lookup error ⇒ Locked, never a fallback to a default room.
#[test]
fn resolve_for_lookup_error_locks_with_no_fallback() {
    let room = Room::resolve_for("viewer@example.com", |_| None);
    assert_eq!(room.state, RoomState::Locked);
    assert!(room.documents.is_empty());
    let err = room.serve_document("anything", Some(NOW), NOW).unwrap_err();
    assert!(err.contains("room locked — fail closed"), "got: {err}");
}

/// A successful lookup returns the resolved room as-is.
#[test]
fn resolve_for_returns_matched_room() {
    let resolved = Room::resolve_for("viewer@example.com", |_| Some(live_room()));
    assert_eq!(resolved.state, RoomState::Live);
    assert_eq!(resolved.id, "room-1");
    assert_eq!(resolved.documents.len(), 2);
}

/// Deleted rooms are archives: the URL stops serving (HTTP 410 semantics).
#[test]
fn archived_room_returns_410() {
    let mut room = live_room();
    room.state = RoomState::Archived;
    let err = room.serve_document("financials", None, NOW).unwrap_err();
    assert!(err.contains("410 gone"), "got: {err}");
}

/// NDA-gated document refuses an unsigned viewer (403).
#[test]
fn unsigned_nda_returns_403() {
    let room = live_room();
    let err = room.serve_document("deck", None, NOW).unwrap_err();
    assert!(
        err.contains("NDA required and unsigned — 403"),
        "got: {err}"
    );
}

/// A signed NDA serves — and the outcome reports what is ACTUALLY enforced:
/// watermarking and download-locking are StoredOnly, so both are false
/// (data-room-skill honesty law; never claim a stored-but-unenforced flag).
#[test]
fn signed_nda_serves_with_stored_only_features_off() {
    let room = live_room();
    let outcome = room
        .serve_document("deck", Some("2026-09-10T09:00:00Z"), NOW)
        .unwrap();
    assert_eq!(outcome.slug, "deck");
    assert!(!outcome.watermarked, "room_watermark is StoredOnly");
    assert!(!outcome.downloadable, "room_allow_download is StoredOnly");
}

/// Expiry is a lexicographic compare on `YYYY-MM-DDTHH:MM:SSZ`;
/// `now == expires_at` is expired — the room serves up to but not
/// including the deadline.
#[test]
fn expiry_boundary_now_equals_expiry_refuses() {
    let mut room = live_room();
    room.expires_at = Some("2026-12-31T23:59:59Z".to_string());

    // Before the deadline: serves.
    assert!(room
        .serve_document("financials", None, "2026-12-31T23:59:58Z")
        .is_ok());
    // Exactly at the deadline: refused.
    let err = room
        .serve_document("financials", None, "2026-12-31T23:59:59Z")
        .unwrap_err();
    assert!(err.contains("room expired — 410"), "got: {err}");
    // After the deadline: refused.
    assert!(room
        .serve_document("financials", None, "2027-01-01T00:00:00Z")
        .is_err());
}

/// Unknown slug refuses — there is NO default document (fail closed).
#[test]
fn unknown_slug_refuses_no_default_document() {
    let room = live_room();
    let err = room.serve_document("typo-slug", None, NOW).unwrap_err();
    assert!(err.contains("unknown document slug"), "got: {err}");
}

/// Enum-only access modes are the typo failsafe (data-room): `"magic_link"`
/// — a mode the reference repo explicitly does not support — fails at parse
/// time; a valid mode parses and grants.
#[test]
fn access_mode_enum_rejects_unknown_string() {
    let bad = r#"{"id":"r1","access_mode":"magic_link","state":"live","nda_text":null,"expires_at":null,"documents":[]}"#;
    assert!(serde_json::from_str::<Room>(bad).is_err());

    let good = r#"{"id":"r1","access_mode":"passcode","state":"live","nda_text":null,"expires_at":null,"documents":[]}"#;
    let mut room: Room = serde_json::from_str(good).unwrap();
    assert_eq!(room.access_mode, AccessMode::Passcode);

    room.grant_access(AccessMode::Allowlist);
    assert_eq!(room.access_mode, AccessMode::Allowlist);
}

// --------------------------------------------------------------- supersede

/// A fact cannot supersede itself.
#[test]
fn self_supersession_refused() {
    let mut index = SupersessionIndex::default();
    let err = index.apply(sup("a", "a")).unwrap_err();
    assert!(err.contains("self-supersession"), "got: {err}");
}

/// Pinned facts are immune to supersession (kalsin).
#[test]
fn pinned_fact_immune_to_supersession() {
    let mut index = SupersessionIndex::default();
    index.pin(&fid("a"));
    let err = index.apply(sup("a", "b")).unwrap_err();
    assert!(err.contains("immune"), "got: {err}");
    assert!(!index.is_superseded(&fid("a")));
}

/// No chains into the past (the new fact must not already be superseded),
/// and no duplicate edges.
#[test]
fn chain_and_duplicate_supersession_refused() {
    let mut index = SupersessionIndex::default();
    index.apply(sup("a", "b")).unwrap();

    // Chain into the past: `a` is already superseded, so `c -> a` refuses —
    // supersede the current head (`b`) instead.
    let err = index.apply(sup("c", "a")).unwrap_err();
    assert!(err.contains("no chains"), "got: {err}");

    // Duplicate pair refuses.
    let err = index.apply(sup("a", "b")).unwrap_err();
    assert!(err.contains("duplicate"), "got: {err}");
}

/// Chains extend at the head: A->B->C leaves A and B superseded, C current;
/// current() walks to the head.
#[test]
fn transitive_supersession_and_current() {
    let mut index = SupersessionIndex::default();
    index.apply(sup("a", "b")).unwrap();
    index.apply(sup("b", "c")).unwrap();

    assert!(index.is_superseded(&fid("a")));
    assert!(index.is_superseded(&fid("b")));
    assert!(!index.is_superseded(&fid("c")));

    assert_eq!(index.current(&fid("a")), fid("c"));
    assert_eq!(index.current(&fid("b")), fid("c"));
    assert_eq!(index.current(&fid("c")), fid("c"));
}

/// effective_facts keeps unsuperseded heads only, in input order — and a
/// pinned fact can never leave the effective set.
#[test]
fn effective_facts_excludes_superseded_keeps_pinned() {
    let mut index = SupersessionIndex::default();
    index.apply(sup("a", "b")).unwrap();
    index.pin(&fid("d"));

    let all = vec![fid("a"), fid("b"), fid("c"), fid("d")];
    assert_eq!(
        index.effective_facts(&all),
        vec![fid("b"), fid("c"), fid("d")]
    );

    // Pinning makes `d` immune, so it stays effective no matter what.
    assert!(index.apply(sup("d", "e")).is_err());
    assert_eq!(
        index.effective_facts(&all),
        vec![fid("b"), fid("c"), fid("d")]
    );
}
