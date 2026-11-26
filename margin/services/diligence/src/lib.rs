//! margin-diligence — the integrity layer for outbound diligence material.
//!
//! Built from four reference platforms (feature/coverage recon, Sep 15 2026):
//!
//! - **kalsin** (Knowledge Bank): raw verbatim source text is stored BEFORE
//!   anything is derived from it; every claim anchors to a hash-verified
//!   quote; newer authoritative sources supersede older facts (pinned facts
//!   immune); fidelity-to-source over plausible regeneration.
//! - **fundlens**: structured extraction with per-field confidence, explicit
//!   `fields_not_found` honesty, tracked manual overrides (never silent),
//!   flagged discrepancies, and cross-field arithmetic identities
//!   (e.g. DPI + RVPI = TVPI, called + uncalled = commitments).
//! - **data-room-skill**: enforced-vs-stored feature honesty — never claim a
//!   room is watermarked or download-locked when the flag is stored but not
//!   enforced; entitlement gate before any room operation; never fabricate
//!   diligence numbers; secrets scan before publish.
//! - **data-room**: fail-closed resolution (unknown variant → locked, no
//!   fallback to default); NDA/expiry enforced at serve time; enum-only
//!   access modes; server-derived viewer identity.
//!
//! The fail-safes this crate exists to enforce (typos, mistakes, incorrect
//! data, misleading claims):
//!
//! 1. Unknown field names REFUSE with an edit-distance suggestion — a typo
//!    (`carry_interest`) can never silently create a parallel field.
//! 2. Every extracted claim carries evidence: a verbatim quote that must
//!    byte-match its source document, hash-anchored. Unverifiable ⇒ refuse.
//! 3. Manual overrides are tracked (field, original, override, by, at,
//!    reason) and must be DISCLOSED in the published artifact — an override
//!    can never masquerade as extracted data.
//! 4. Claims about product features require the feature to be ENFORCED, not
//!    merely stored (`enforcement_status`, data-room-skill's watermark rule).
//! 5. Cross-field arithmetic identities are checked at publish
//!    (rust_decimal, exact) — inconsistent numbers refuse.
//! 6. Room access resolves fail-closed: unknown variant or lookup error ⇒
//!    Locked (zero documents), never a fallback to a broader room.
//!
//! Layer position: this is the 4th decision context (`DecisionLayer::
//! Integrity`) — after Cedar (identity), ZEN (commercial), P&L (solvency) —
//! because a solvent, authorized action can still publish a misleading
//! number. Money stays in `rust_decimal` (Dec) end to end.

pub mod claims;
pub mod features;
pub mod integrity;
pub mod room;
pub mod store;
pub mod supersede;

pub use claims::{
    Claim, Confidence, FieldRegistry, FieldSpec, ManualOverride, ValueType,
};
pub use features::{EnforcementStatus, FeatureRegistry};
pub use integrity::{IntegrityEngine, PublishRequest, PublishVerdict};
pub use room::{AccessMode, Room, RoomDocument, RoomState};
pub use store::{Evidence, EvidenceRef, QuoteHash, SourceDocument, SourceStore};
pub use supersede::{FactId, SupersessionIndex};
