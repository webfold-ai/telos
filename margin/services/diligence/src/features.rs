//! Enforced-vs-stored feature honesty (data-room-skill's watermark rule):
//! never claim a feature works when the flag is stored but not enforced.

use serde::{Deserialize, Serialize};

/// Whether a claimed product feature is actually enforced at serve time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnforcementStatus {
    /// Enforced at serve time — safe to claim.
    Enforced,
    /// Stored but NOT enforced (data-room-skill Phase-2 watermark) — must
    /// never be claimed to the user.
    StoredOnly,
    /// Claimed feature does not exist at all.
    NotReal,
}

/// Registry of features and their enforcement status.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeatureRegistry {
    features: Vec<FeatureEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureEntry {
    pub name: String,
    pub status: EnforcementStatus,
}

impl FeatureRegistry {
    /// Register a feature with its enforcement status. Re-registering the
    /// same name updates the status in place — a registry must never hold
    /// two entries for one feature.
    pub fn register(&mut self, name: impl Into<String>, status: EnforcementStatus) {
        let name = name.into();
        match self.features.iter_mut().find(|f| f.name == name) {
            Some(entry) => entry.status = status,
            None => self.features.push(FeatureEntry { name, status }),
        }
    }

    /// Look up a feature by name.
    pub fn get(&self, name: &str) -> Option<FeatureEntry> {
        self.features.iter().find(|f| f.name == name).cloned()
    }

    /// LAW (source: data-room-skill, Phase-2 watermark): a feature flag that
    /// is *stored* but not *enforced* at serve time must NEVER be claimed in
    /// marketing or published material — claiming it is a misleading
    /// statement about the product. Only `Enforced` features are claimable.
    pub fn assert_claimable(&self, name: &str) -> Result<(), String> {
        match self.features.iter().find(|f| f.name == name).map(|f| f.status) {
            Some(EnforcementStatus::Enforced) => Ok(()),
            Some(EnforcementStatus::StoredOnly) => Err(format!(
                "feature '{name}' is stored but NOT enforced — must never be claimed (data-room-skill watermark rule)"
            )),
            Some(EnforcementStatus::NotReal) | None => {
                Err("feature does not exist".to_string())
            }
        }
    }

    /// The Margin registry, seeded from the data-room-skill feature/coverage
    /// recon (Sep 15 2026).
    ///
    /// `room_watermark` and `room_allow_download` are `StoredOnly`: the
    /// flags exist in the database but nothing enforces them at serve time,
    /// so `ServeOutcome` in room.rs hardcodes both to `false`.
    pub fn seed_margin() -> Self {
        let mut registry = Self::default();
        registry.register("evidence_stamp", EnforcementStatus::Enforced);
        registry.register("room_watermark", EnforcementStatus::StoredOnly);
        registry.register("room_allow_download", EnforcementStatus::StoredOnly);
        registry.register("nda_gate", EnforcementStatus::Enforced);
        registry.register("room_expiry", EnforcementStatus::Enforced);
        registry.register("viewer_analytics_identity", EnforcementStatus::Enforced);
        registry
    }

    /// What marketing/publish may assert: the `Enforced` set only.
    pub fn claimable_features(&self) -> Vec<&str> {
        self.features
            .iter()
            .filter(|f| f.status == EnforcementStatus::Enforced)
            .map(|f| f.name.as_str())
            .collect()
    }
}
