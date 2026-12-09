//! the two-layer curated store: a small bounded curated layer
//! (Hermes defaults: 2200 chars of notes, 1375 of user info) plus
//! retrievable, searchable history.
//!
//! A replace returns the exact text it overwrote and archives it into
//! history, so a write is never silent about the loss. The layer holds
//! at most `layer.budget()` chars, truncated on a char boundary.
//! History is append-only: nothing is dropped.

/// The curated notes budget, in characters (Hermes default).
pub const NOTES_BUDGET_CHARS: usize = 2200;

/// The curated user-info budget, in characters (Hermes default).
pub const USER_INFO_BUDGET_CHARS: usize = 1375;

/// The two curated layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Notes,
    UserInfo,
}

impl Layer {
    /// The layer's character budget.
    pub fn budget(self) -> usize {
        match self {
            Layer::Notes => NOTES_BUDGET_CHARS,
            Layer::UserInfo => USER_INFO_BUDGET_CHARS,
        }
    }
}

/// One archived layer text, retrievable and searchable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    /// Fresh id of the form `h<counter>`.
    pub entry_id: String,
    /// The layer the text was overwritten from.
    pub layer: Layer,
    /// The exact text that was overwritten.
    pub body: String,
}

/// The result of one [`CuratedStore::replace`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    /// The layer that was written.
    pub layer: Layer,
    /// The exact text replaced; empty only when there was no prior text.
    pub overwritten: String,
    /// The history entry holding `overwritten`.
    pub entry_id: String,
    /// Whether the new text fit the layer budget.
    pub within_budget: bool,
    /// Whether the new text was truncated to the layer budget.
    pub truncated_to_budget: bool,
}

/// The bounded curated store: two budgeted layers plus append-only history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CuratedStore {
    notes: String,
    user_info: String,
    history: Vec<HistoryEntry>,
    counter: u64,
}

impl CuratedStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The store over two plain layer texts, with empty history.
    /// the constructor for layers loaded from the owner's
    /// plain files, where no write has archived anything yet.
    pub fn from_layers(notes: String, user_info: String) -> Self {
        Self {
            notes,
            user_info,
            history: Vec::new(),
            counter: 0,
        }
    }

    /// The current text of `layer`.
    pub fn current(&self, layer: Layer) -> &str {
        match layer {
            Layer::Notes => &self.notes,
            Layer::UserInfo => &self.user_info,
        }
    }

    /// Archive the previous layer text into searchable history, then set the
    /// layer to `text` truncated to the layer budget. The return names the
    /// exact overwritten text and the history entry holding it, so a write is
    /// never silent about what it replaced.
    pub fn replace(&mut self, layer: Layer, text: impl Into<String>) -> Replaced {
        let budget = layer.budget();
        let overwritten = match layer {
            Layer::Notes => std::mem::take(&mut self.notes),
            Layer::UserInfo => std::mem::take(&mut self.user_info),
        };
        self.counter += 1;
        let entry_id = format!("h{}", self.counter);
        self.history.push(HistoryEntry {
            entry_id: entry_id.clone(),
            layer,
            body: overwritten.clone(),
        });
        let new_text = text.into();
        let within_budget = new_text.chars().count() <= budget;
        let truncated_to_budget = !within_budget;
        let stored: String = new_text.chars().take(budget).collect();
        match layer {
            Layer::Notes => self.notes = stored,
            Layer::UserInfo => self.user_info = stored,
        }
        Replaced {
            layer,
            overwritten,
            entry_id,
            within_budget,
            truncated_to_budget,
        }
    }

    /// The history entries whose body contains `needle` (substring match).
    pub fn search_history(&self, needle: &str) -> Vec<&HistoryEntry> {
        self.history
            .iter()
            .filter(|entry| entry.body.contains(needle))
            .collect()
    }

    /// The full append-only history, oldest first.
    pub fn history(&self) -> &[HistoryEntry] {
        &self.history
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_returns_the_exact_overwritten_text() {
        let mut store = CuratedStore::new();
        store.replace(Layer::Notes, "first draft of the notes");
        let replaced = store.replace(Layer::Notes, "second draft");
        assert_eq!(replaced.overwritten, "first draft of the notes");
        assert_eq!(replaced.layer, Layer::Notes);
        assert_eq!(store.current(Layer::Notes), "second draft");
        assert!(replaced.within_budget);
        assert!(!replaced.truncated_to_budget);
    }

    #[test]
    fn overwritten_text_stays_retrievable_in_history() {
        let mut store = CuratedStore::new();
        store.replace(Layer::UserInfo, "prefers the night shift");
        let replaced = store.replace(Layer::UserInfo, "prefers mornings");
        let hits = store.search_history("night shift");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].body, "prefers the night shift");
        assert_eq!(hits[0].entry_id, replaced.entry_id);
        assert_eq!(hits[0].layer, Layer::UserInfo);
        // Every replace archives exactly one entry, so `entry_id`
        // always resolves; the first write archived the empty prior
        // state, the second the text above.
        assert_eq!(store.history().len(), 2);
        assert_eq!(replaced.overwritten, "prefers the night shift");
    }

    #[test]
    fn layers_hold_their_budgets() {
        let mut store = CuratedStore::new();
        let over_notes = "x".repeat(NOTES_BUDGET_CHARS + 500);
        let replaced = store.replace(Layer::Notes, over_notes);
        assert_eq!(
            store.current(Layer::Notes).chars().count(),
            NOTES_BUDGET_CHARS
        );
        assert!(!replaced.within_budget);
        assert!(replaced.truncated_to_budget);

        let over_user = "y".repeat(USER_INFO_BUDGET_CHARS + 500);
        store.replace(Layer::UserInfo, over_user);
        assert_eq!(
            store.current(Layer::UserInfo).chars().count(),
            USER_INFO_BUDGET_CHARS
        );

        // Exactly at budget fits without truncation.
        let exact = "z".repeat(USER_INFO_BUDGET_CHARS);
        let replaced = store.replace(Layer::UserInfo, exact);
        assert!(replaced.within_budget);
        assert!(!replaced.truncated_to_budget);
        assert_eq!(
            store.current(Layer::UserInfo).chars().count(),
            USER_INFO_BUDGET_CHARS
        );

        // Multi-byte text truncates on a char boundary: every char intact,
        // so the byte length is exactly two bytes per character.
        let multibyte = "é".repeat(NOTES_BUDGET_CHARS + 10);
        store.replace(Layer::Notes, multibyte);
        let current = store.current(Layer::Notes);
        assert_eq!(current.chars().count(), NOTES_BUDGET_CHARS);
        assert_eq!(current.len(), NOTES_BUDGET_CHARS * 2);
    }

    #[test]
    fn a_write_is_never_silent_about_the_loss() {
        let mut store = CuratedStore::new();
        store.replace(Layer::Notes, "the prior text");
        let loss = "w".repeat(NOTES_BUDGET_CHARS + 1);
        let replaced = store.replace(Layer::Notes, loss);
        assert!(!replaced.within_budget);
        assert!(replaced.truncated_to_budget);
        assert_eq!(replaced.overwritten, "the prior text");
        assert_eq!(store.search_history("prior text").len(), 1);
    }
}
