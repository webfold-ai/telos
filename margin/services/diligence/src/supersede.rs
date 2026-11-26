//! Supersession index (kalsin): newer authoritative documents supersede
//! older facts; pinned facts are immune.

use serde::{Deserialize, Serialize};

/// Stable identity for a fact across documents (name-aware dedup: same
/// entity in different forms collapses; genuinely distinct stay distinct).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FactId(pub String);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Supersession {
    pub old: FactId,
    pub new: FactId,
    pub superseded_by_document: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SupersessionIndex {
    supersessions: Vec<Supersession>,
    pinned: Vec<FactId>,
}

impl SupersessionIndex {
    /// Record a supersession. Refusals (source: kalsin supersession laws):
    ///
    /// 1. `old == new` — self-supersession is meaningless and refused.
    /// 2. `old` is pinned — pinned facts are IMMUNE to supersession.
    /// 3. `new` is already superseded — no chains into the past; supersede
    ///    the current head instead.
    /// 4. duplicate pair — the same `old -> new` edge is recorded once.
    /// 5. `old` is already superseded — no forks; a fact has exactly one
    ///    successor, so `current()` is unambiguous.
    pub fn apply(&mut self, new_supersession: Supersession) -> Result<(), String> {
        let old = &new_supersession.old;
        let new = &new_supersession.new;

        if old == new {
            return Err(format!(
                "self-supersession refused: '{}' cannot supersede itself",
                old.0
            ));
        }
        if self.is_pinned(old) {
            return Err(format!("pinned fact '{}' is immune to supersession", old.0));
        }
        if self.is_superseded(new) {
            return Err(format!(
                "no chains: '{}' is already superseded — supersede the current head instead",
                new.0
            ));
        }
        if self
            .supersessions
            .iter()
            .any(|s| &s.old == old && &s.new == new)
        {
            return Err(format!(
                "duplicate supersession: '{}' -> '{}' is already recorded",
                old.0, new.0
            ));
        }
        if self.is_superseded(old) {
            return Err(format!(
                "'{}' is already superseded — supersede its current head instead",
                old.0
            ));
        }

        self.supersessions.push(new_supersession);
        Ok(())
    }

    /// Is this fact superseded? Transitive by construction: chains only ever
    /// extend at the head (`apply` refuses everything else), so every node
    /// in a chain except the head appears as some supersession's `old`.
    /// A->B->C ⇒ A and B superseded, C current.
    pub fn is_superseded(&self, id: &FactId) -> bool {
        self.supersessions.iter().any(|s| &s.old == id)
    }

    /// Walk the chain to the current head fact. An unsuperseded fact is its
    /// own head.
    pub fn current(&self, id: &FactId) -> FactId {
        let mut head = id.clone();
        let mut visited = std::collections::HashSet::new();
        while let Some(link) = self.supersessions.iter().find(|s| s.old == head) {
            // Cycle guard — unreachable after apply()'s checks, but walking
            // an index that was deserialized from outside must not loop.
            if !visited.insert(head.clone()) {
                break;
            }
            head = link.new.clone();
        }
        head
    }

    /// Pin a fact: pinned facts are immune to supersession (kalsin).
    pub fn pin(&mut self, id: &FactId) {
        if !self.is_pinned(id) {
            self.pinned.push(id.clone());
        }
    }

    pub fn is_pinned(&self, id: &FactId) -> bool {
        self.pinned.iter().any(|p| p == id)
    }

    /// The effective fact set: unsuperseded heads only, input order
    /// preserved. Pinned facts are always kept — `apply` already refuses to
    /// supersede them, so the pin check is belt and braces.
    pub fn effective_facts(&self, all: &[FactId]) -> Vec<FactId> {
        all.iter()
            .filter(|f| !self.is_superseded(f) || self.is_pinned(f))
            .cloned()
            .collect()
    }
}
