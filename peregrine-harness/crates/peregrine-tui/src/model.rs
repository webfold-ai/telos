//! The view state: which receipts are visible, which one is selected, and what
//! the operator has filtered to.
//!
//! All of it is derived from [`crate::feed::Feed`] on demand — there is no
//! cached copy of the stream, so the model can never disagree with what was
//! read. Filtering and selection are pure functions of (entries, filter,
//! query), which is what makes them testable without a terminal.

use std::io::{self};

use crate::{feed::Feed, receipt::Row};

/// Which verdicts the list shows. `Allow | Deny` are the two the gate writes;
/// a receipt whose verdict is neither is shown under [`Filter::All`] only,
/// because claiming it is an allow or a deny would be a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
	All,
	Allow,
	Deny,
}

impl Filter {
	pub fn label(&self) -> &'static str {
		match self {
			Filter::All => "all",
			Filter::Allow => "allow",
			Filter::Deny => "deny",
		}
	}

	fn admits(&self, row: &Row) -> bool {
		match self {
			Filter::All => true,
			Filter::Allow => row.decision.is_allow(),
			Filter::Deny => row.decision.is_deny(),
		}
	}
}

/// Totals over the retained window, unfiltered: an operator watching a gate
/// wants "3 allowed, 11 denied" even while looking at one of the denials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
	pub allow:      usize,
	pub deny:       usize,
	pub unreadable: usize,
}

impl Counts {
	pub fn total(&self) -> usize {
		self.allow + self.deny + self.unreadable
	}
}

pub struct Screen {
	pub feed:      Feed,
	/// Index into [`Screen::visible`], not into the feed.
	pub selected:  usize,
	pub follow:    bool,
	pub filter:    Filter,
	pub query:     String,
	pub searching: bool,
}

impl Screen {
	pub fn new(feed: Feed) -> Self {
		Screen {
			feed,
			selected: 0,
			follow: true,
			filter: Filter::All,
			query: String::new(),
			searching: false,
		}
	}

	pub fn poll(&mut self) -> io::Result<usize> {
		let appended = self.feed.poll()?;
		self.clamp();
		Ok(appended)
	}

	/// Feed indices of the retained entries the operator has asked to see, in
	/// stream order.
	pub fn visible(&self) -> Vec<usize> {
		let needle = self.query.trim().to_lowercase();
		self
			.feed
			.entries()
			.iter()
			.enumerate()
			.filter(|(_, entry)| match entry.row() {
				// Unreadable lines carry no verdict to filter on and no text to
				// match, so they show only in the unfiltered, unsearched view.
				None => self.filter == Filter::All && needle.is_empty(),
				Some(row) => {
					self.filter.admits(row) && (needle.is_empty() || row.haystack.contains(&needle))
				},
			})
			.map(|(index, _)| index)
			.collect()
	}

	pub fn counts(&self) -> Counts {
		let mut counts = Counts::default();
		for entry in self.feed.entries() {
			match entry.row() {
				Some(row) if row.decision.is_allow() => counts.allow += 1,
				Some(row) if row.decision.is_deny() => counts.deny += 1,
				_ => counts.unreadable += 1,
			}
		}
		counts
	}

	/// The selected entry, if the selection points at one.
	pub fn current(&self) -> Option<&crate::receipt::Entry> {
		let index = *self.visible().get(self.selected)?;
		self.feed.entries().get(index)
	}

	/// Move by `delta` rows within the visible list. Moving away from the tail
	/// stops following: an operator who scrolled up is reading, and the view
	/// must not yank the cursor back down when the next decision lands.
	pub fn shift(&mut self, delta: isize) {
		let len = self.visible().len();
		if len == 0 {
			self.selected = 0;
			return;
		}
		let last = len - 1;
		let next = self.selected as isize + delta;
		self.selected = next.clamp(0, last as isize) as usize;
		if delta < 0 {
			self.follow = false;
		} else if self.selected == last {
			self.follow = true;
		}
	}

	pub fn to_start(&mut self) {
		self.selected = 0;
		self.follow = false;
	}

	pub fn to_end(&mut self) {
		self.selected = self.visible().len().saturating_sub(1);
		self.follow = true;
	}

	pub fn set_filter(&mut self, filter: Filter) {
		self.filter = filter;
		self.clamp();
	}

	pub fn push_query(&mut self, c: char) {
		self.query.push(c);
		self.clamp();
	}

	pub fn pop_query(&mut self) {
		self.query.pop();
		self.clamp();
	}

	pub fn clear_query(&mut self) {
		self.query.clear();
		self.clamp();
	}

	fn clamp(&mut self) {
		let len = self.visible().len();
		if len == 0 {
			self.selected = 0;
		} else if self.follow {
			// Following means the newest decision is the one on screen; the
			// stream growing must move the cursor, not leave it behind.
			self.selected = len - 1;
		} else {
			self.selected = self.selected.min(len - 1);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::feed::DEFAULT_LIMIT;

	fn receipt_json(tool: &str, decision: &str, reason: &str) -> String {
		serde_json::json!({
			"receipt_id": "6f1b0c9e-3a4d-4f7a-9b71-2c8f0d5e1a10",
			"action_id": "9a7e1d44-5b02-4c8f-8d3e-1f6a2b9c7d55",
			"tenant_id": "3c9f7a12-8e45-4b6d-a0c3-5d1e8f2b4a77",
			"cycle_id": "telos_a1b2c3d4",
			"emitted_at": "2026-11-27T15:09:22.418Z",
			"state_observed": {"tool": tool, "side_effect": "destructive", "caller": "sre-mcp"},
			"alternatives_considered": [],
			"forecast": {"mean": "0", "lower_bound": "0", "upper_bound": "0"},
			"rule_versions": {},
			"cedar_decision": {"decision": decision, "request_digest": "d", "determining_policies": []},
			"wallet_contract_checks": [],
			"tools_invoked": [],
			"outputs": {"reason": reason, "layer": "cedar"},
			"external_verification": [],
			"accounting_entries": [],
			"next_action": "halt",
			"canonical_hash": "0xabc"
		})
		.to_string()
	}

	/// Drive the real path: write the lines to a log, poll the feed, hand the
	/// resulting window to a screen. The temp dir is returned so it outlives the
	/// assertions.
	fn screen(lines: &[String]) -> (tempfile::TempDir, Screen) {
		let dir = tempfile::tempdir().expect("temp dir");
		let path = dir.path().join("receipts.jsonl");
		let mut text = String::new();
		for line in lines {
			text.push_str(line);
			text.push('\n');
		}
		std::fs::write(&path, text).expect("write log");
		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		feed.poll().expect("poll log");
		(dir, Screen::new(feed))
	}

	fn deny(tool: &str) -> String {
		receipt_json(tool, "DENY", "change freeze in effect")
	}

	fn allow(tool: &str) -> String {
		receipt_json(tool, "ALLOW", "all layers permit")
	}

	#[test]
	fn the_deny_filter_hides_allows_and_says_so_in_the_counts() {
		let (_dir, mut s) = screen(&[allow("a_get"), deny("argocd_sync"), deny("helm_rollback")]);
		assert_eq!(s.visible().len(), 3);
		assert_eq!(s.counts(), Counts { allow: 1, deny: 2, unreadable: 0 });
		s.set_filter(Filter::Deny);
		assert_eq!(s.visible(), vec![1, 2]);
		assert_eq!(
			s.current().unwrap().row().unwrap().tool,
			"helm_rollback",
			"following means the newest denial is the one on screen"
		);
		s.follow = false;
		s.set_filter(Filter::Deny);
		s.to_start();
		assert_eq!(s.current().unwrap().row().unwrap().tool, "argocd_sync");
		s.set_filter(Filter::Allow);
		assert_eq!(s.visible(), vec![0]);
	}

	/// A query matches the reason as well as the tool, because "why was this
	/// denied" is the question the view exists to answer.
	#[test]
	fn a_query_matches_the_reason_not_only_the_tool() {
		let (_dir, mut s) = screen(&[deny("argocd_sync"), allow("kubectl_get")]);
		for c in "freez".chars() {
			s.push_query(c);
		}
		assert_eq!(s.visible(), vec![0]);
		s.pop_query();
		assert_eq!(s.visible(), vec![0], "a shorter prefix still matches freeze");
		s.clear_query();
		assert_eq!(s.visible().len(), 2);
	}

	/// An unreadable line is not an allow and not a deny, so it shows only in
	/// the unfiltered view. Under a decision filter it must not be dressed up
	/// as one.
	#[test]
	fn an_unreadable_line_appears_only_unfiltered() {
		let (_dir, mut s) = screen(&[deny("a_deny"), r#"{"kind":"margin-cycle"}"#.to_owned()]);
		assert_eq!(s.visible().len(), 2);
		assert_eq!(s.counts().unreadable, 1);
		s.set_filter(Filter::Deny);
		assert_eq!(s.visible(), vec![0]);
		s.set_filter(Filter::Allow);
		assert!(s.visible().is_empty());
	}

	/// Scrolling up stops the follow, so an arriving decision cannot move the
	/// cursor away from what is being read.
	#[test]
	fn scrolling_up_stops_following_and_returning_to_the_tail_resumes_it() {
		let (_dir, mut s) = screen(&[deny("a_one"), deny("a_two"), deny("a_three")]);
		s.to_end();
		assert_eq!(s.selected, 2);
		assert!(s.follow);
		s.shift(-1);
		assert_eq!(s.selected, 1);
		assert!(!s.follow, "reading history is not following");
		s.shift(1);
		assert_eq!(s.selected, 2);
		assert!(s.follow, "back at the tail is following again");
		s.to_start();
		assert_eq!(s.selected, 0);
		assert!(!s.follow);
	}

	/// A paused selection survives a filter change that shortens the list
	/// instead of pointing past the end.
	#[test]
	fn the_selection_is_clamped_when_the_visible_list_shrinks() {
		let (_dir, mut s) = screen(&[allow("a_get"), deny("argocd_sync"), deny("helm_rollback")]);
		s.to_end();
		assert_eq!(s.selected, 2);
		s.follow = false;
		s.set_filter(Filter::Allow);
		assert_eq!(s.visible(), vec![0]);
		assert_eq!(s.selected, 0, "clamped onto the only visible row");
		assert!(s.current().is_some());
	}

	/// Following keeps the newest decision selected as the stream grows — the
	/// reason the view exists: the operator sees each decision as it is made.
	#[test]
	fn following_keeps_the_newest_row_selected_as_the_stream_grows() {
		let dir = tempfile::tempdir().expect("temp dir");
		let path = dir.path().join("receipts.jsonl");
		std::fs::write(&path, format!("{}\n", deny("a_one"))).expect("seed log");
		let mut feed = Feed::new(&path, DEFAULT_LIMIT);
		feed.poll().expect("poll log");
		let mut s = Screen::new(feed);
		s.to_end();
		assert_eq!(s.selected, 0);

		let mut file = std::fs::OpenOptions::new()
			.append(true)
			.open(&path)
			.expect("append");
		std::io::Write::write_all(&mut file, format!("{}\n", deny("a_two")).as_bytes())
			.expect("append line");
		assert_eq!(s.poll().expect("poll"), 1);
		assert_eq!(s.selected, 1, "the new decision is selected while following");
		assert_eq!(s.current().unwrap().row().unwrap().tool, "a_two");
	}
}
