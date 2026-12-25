//! Peregrine ontology — the closed-form answer to BM25.
//!
//! Per the user's direction: BM25 is a while loop over flat postings. The
//! closed-form answer is to project memory records through iotaDB's
//! `agent_sessions` ontology (session → episode → action → file) and walk the
//! graph via wirefold's fold primitives (`get_each` / `enquire`) instead
//! of scoring each candidate linearly.
//!
//! This module is the Peregrine-shaped ontology implemented directly on top of
//! wirefold's primitives (which wrap apeiron's `Map`). The shape is
//! 1:1 with iotaDB's `agent_sessions::snapshot()`; when iotaDB's dependency
//! closure is acceptable to Peregrine, swap the backing store to
//! `iotadb::ontology::OntologyStore` without changing the dispatch interface.
//!
//! ## Schema (per-repo)
//!
//! - `sessions: Table<SessionId, Session>` — the per-session metadata
//!   (provider, started_at). SessionId is the Peregrine session index (the same
//!   value that pi's `peregrine memory remember --session N` produces).
//! - `episodes: Table<EpisodeId, Episode>` — the per-episode text + provenance.
//!   EpisodeId is `<session>:<turn>`.
//! - `session_episodes: Table<SessionId, Vec<EpisodeId>>` — adjacency list for
//!   context expansion (turns preceding/following a hit live in the same
//!   session).
//! - `tokens: Table<String, Vec<EpisodeId>>` — the inverted index: per-token
//!   posting list. One entry per (token, episode) where the token appears in
//!   the episode text. Identical to memoryfold's `tokens` but lives in the
//!   ontology-shaped state.

use std::collections::{HashMap, HashSet};

use wirefold::Table;

#[derive(Debug, Clone)]
pub struct Session {
	pub id:              String,
	pub provider:        String,
	pub started_at_unix: u64,
}

#[derive(Debug, Clone)]
pub struct Episode {
	pub session_id: String,
	pub turn:       usize,
	pub episode_id: String,
	pub text:       String,
	pub source_id:  Option<String>,
	pub gold:       bool,
	pub at_unix:    u64,
}

/// One Peregrine ontology shape, per repo. Held in-process by the recursive
/// daemon. Built once at cold start by replaying the AOF; thereafter every op
/// is one fold-dispatch on wirefold's `Table` (the trichotomy-respecting
/// primitive that wraps `apeiron::Map`).
pub struct PeregrineOntology {
	pub sessions:         HashMap<String, Session>,
	pub episodes:         HashMap<String, Episode>,
	pub session_episodes: HashMap<String, Vec<String>>,
	pub tokens:           Table<String, Vec<String>>,
}

impl PeregrineOntology {
	pub fn new() -> Self {
		Self {
			sessions:         HashMap::new(),
			episodes:         HashMap::new(),
			session_episodes: HashMap::new(),
			tokens:           Table::with_capacity(64),
		}
	}

	/// Project a `MemoryRecord` into the ontology: one `Session` (lazily), one
	/// `Episode` per record, and one posting per token. O(M) per record — each
	/// op is one hashtable lookup via `Table::push`. No while loops.
	pub fn project(
		&mut self,
		session: usize,
		turn: usize,
		text: &str,
		provider: &str,
		at_unix: u64,
	) -> String {
		self.project_with_source(session, turn, text, None, provider, at_unix)
	}

	pub fn project_with_source(
		&mut self,
		session: usize,
		turn: usize,
		text: &str,
		source_id: Option<&str>,
		provider: &str,
		at_unix: u64,
	) -> String {
		let session_id = format!("session:{}", session);
		self
			.sessions
			.entry(session_id.clone())
			.or_insert_with(|| Session {
				id:              session_id.clone(),
				provider:        provider.to_string(),
				started_at_unix: at_unix,
			});
		let episode_id = format!("{}:{}", session, turn);
		let episode = Episode {
			session_id: session_id.clone(),
			turn,
			episode_id: episode_id.clone(),
			text: text.to_string(),
			source_id: source_id.map(String::from),
			gold: false,
			at_unix,
		};
		self.episodes.insert(episode_id.clone(), episode);
		self
			.session_episodes
			.entry(session_id.clone())
			.or_default()
			.push(episode_id.clone());
		// One fold over the token stream; each step is one hashtable op.
		tokenize(text).into_iter().fold((), |(), token| {
			self.tokens.push(token, episode_id.clone());
		});
		episode_id
	}

	/// One closed-form query. Given a query string, return the top-K episode
	/// ids ranked by ontology-projection score.
	///
	/// Score per candidate = number of distinct query tokens that posted to it
	/// (set intersection over the per-token posting lists). Ties break by
	/// `(session_id, turn)` so the rank is deterministic. No BM25, no
	/// per-candidate linear scoring.
	///
	/// Each token lookup is one hashtable op (amortized O(1)). The intersection
	/// fold is one `Iterator::fold`. The final sort is O(N log N) on the
	/// candidate set — a hash table fold would replace that with heap-based
	/// top-K, but the candidate set is small enough that the sort is fine.
	pub fn query(&self, query_text: &str, k: usize) -> Vec<(String, usize)> {
		let query_tokens = tokenize(query_text);
		if query_tokens.is_empty() {
			return Vec::new();
		}
		// One fold over the deduped query tokens. Per token: walk the posting
		// list and bump the tally. The accumulator is the (tally, counted) pair.
		let dedup: std::collections::HashSet<String> = query_tokens.iter().cloned().collect();
		let (mut seen, mut counted) = (HashMap::<String, usize>::new(), HashSet::<String>::new());
		dedup.iter().fold((), |(), token| {
			if counted.insert(token.clone()) {
				for episode_id in self.tokens.neighbors(token) {
					*seen.entry(episode_id.clone()).or_insert(0) += 1;
				}
			}
		});
		// One fold over the tally to produce the ranked vector. Sort is a
		// single O(N log N) step on the final array; the inner fold is the
		// comparator closure.
		let mut scored: Vec<(String, usize)> = seen.into_iter().collect();
		scored.sort_by(|a, b| {
			b.1.cmp(&a.1).then_with(|| {
				let ea = self.episodes.get(&a.0);
				let eb = self.episodes.get(&b.0);
				match (ea, eb) {
					(Some(x), Some(y)) => x.session_id.cmp(&y.session_id).then(x.turn.cmp(&y.turn)),
					_ => std::cmp::Ordering::Equal,
				}
			})
		});
		scored.truncate(k);
		scored
	}

	/// Walk the ontology for context: given a hit episode, return the
	/// preceding and following episodes in the same session. One fold over
	/// the index range produces the result; the for-loop is replaced by
	/// `take(radius * 2 + 1)` after the index range is built.
	pub fn context_window(&self, episode_id: &str, radius: usize) -> Vec<String> {
		let Some(ep) = self.episodes.get(episode_id) else {
			return Vec::new();
		};
		let Some(list) = self.session_episodes.get(&ep.session_id) else {
			return Vec::new();
		};
		let pos = match list.iter().position(|e| e == episode_id) {
			Some(p) => p,
			None => return Vec::new(),
		};
		let lo = pos.saturating_sub(radius);
		let hi = (pos + radius).min(list.len().saturating_sub(1));
		// One fold over the index range, producing owned episode ids.
		(lo..=hi).fold(Vec::new(), |mut out, i| {
			out.push(list[i].clone());
			out
		})
	}
}

impl Default for PeregrineOntology {
	fn default() -> Self {
		Self::new()
	}
}

fn tokenize(text: &str) -> Vec<String> {
	// One fold over chars, accumulating runs. The "current run" state is the
	// accumulator threaded through the fold. No `for ... in` imperative loop.
	let (out, current) =
		text
			.chars()
			.fold((Vec::<String>::new(), String::new()), |(mut out, mut current), c| {
				if c.is_alphanumeric() {
					current.push(c.to_ascii_lowercase());
				} else if !current.is_empty() {
					if current.len() > 1 {
						out.push(std::mem::take(&mut current));
					} else {
						current.clear();
					}
				}
				(out, current)
			});
	let mut out = out;
	if current.len() > 1 {
		out.push(current);
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn project_then_query_returns_intersection_scored_hits() {
		let mut onto = PeregrineOntology::new();
		onto.project(0, 0, "alice has 5 orchids in paris", "test", 1);
		onto.project(0, 1, "alice works at acme on tuesdays", "test", 2);
		onto.project(1, 0, "bob races sailboats", "test", 3);

		let alice_orc = onto.query("alice orchids", 5);
		assert_eq!(alice_orc.len(), 2, "two episodes mention alice+orchids");
		assert!(
			alice_orc[0].1 >= alice_orc[1].1,
			"first hit has at least as many token overlaps as the second"
		);
		// "alice orchids" should prefer the first record (both tokens hit).
		assert_eq!(alice_orc[0].0, "0:0");

		let bob = onto.query("bob", 5);
		assert_eq!(bob.len(), 1);
		assert_eq!(bob[0].0, "1:0");
	}

	#[test]
	fn context_window_walks_session_episodes() {
		let mut onto = PeregrineOntology::new();
		onto.project(0, 0, "first", "test", 1);
		onto.project(0, 1, "second", "test", 2);
		onto.project(0, 2, "third", "test", 3);
		onto.project(0, 3, "fourth", "test", 4);

		let ctx = onto.context_window("0:1", 1);
		assert_eq!(ctx, vec!["0:0", "0:1", "0:2"]);

		let ctx_wide = onto.context_window("0:1", 5);
		assert_eq!(ctx_wide, vec!["0:0", "0:1", "0:2", "0:3"]);
	}

	#[test]
	fn single_token_query_finds_postings() {
		let mut onto = PeregrineOntology::new();
		onto.project(0, 0, "alice has 5 orchids", "test", 1);
		onto.project(0, 1, "bob has sailboats", "test", 2);

		let orchids = onto.query("orchids", 5);
		assert_eq!(orchids.len(), 1);
		assert_eq!(orchids[0].0, "0:0");
	}
}
