//! End-to-end over a committed log.
//!
//! `fixtures/receipts.jsonl` is not hand-written JSON: it is four
//! `telos_receipt::DecisionReceipt` values serialized with the crate's own
//! `Serialize`, carrying the field set `telos-gate`'s `TelosDecider::receipt`
//! fills (`telos-gate/src/main.rs`). That is what makes it drift detection: if
//! a future telos rev renames or retypes a field the gate writes, the parse
//! below fails here rather than in an operator's terminal.
//!
//! The whole path is exercised — file bytes -> `Feed` -> `Screen` -> rendered
//! characters — because that is the contract a user of this binary observes.

use std::path::{Path, PathBuf};

use ratatui::{Terminal, backend::TestBackend};
use peregrine_tui::{DEFAULT_LIMIT, Feed, Filter, Screen, ui};

fn fixture() -> PathBuf {
	Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/receipts.jsonl")
}

fn screen_over(path: &Path) -> Screen {
	let mut feed = Feed::new(path, DEFAULT_LIMIT);
	feed.poll().expect("read the receipt log");
	Screen::new(feed)
}

fn render(screen: &Screen, width: u16, height: u16) -> String {
	let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
	terminal
		.draw(|frame| ui::draw(frame, screen))
		.expect("draw the view");
	let buffer = terminal.backend().buffer().clone();
	let mut out = String::new();
	for y in 0..buffer.area.height {
		for x in 0..buffer.area.width {
			out.push_str(buffer[(x, y)].symbol());
		}
		out.push('\n');
	}
	out
}

/// The four decisions on disk become four rows with the verdicts the receipts
/// recorded, counted in the header.
#[test]
fn every_receipt_in_the_log_becomes_a_row_with_its_verdict() {
	let screen = screen_over(&fixture());
	let counts = screen.counts();
	assert_eq!(counts.total(), 4);
	assert_eq!(counts.allow, 2);
	assert_eq!(counts.deny, 2);
	assert_eq!(counts.unreadable, 0);
	assert_eq!(screen.visible().len(), 4);

	let tools: Vec<&str> = screen
		.visible()
		.iter()
		.map(|&index| {
			screen.feed.entries()[index]
				.row()
				.expect("parsed")
				.tool
				.as_str()
		})
		.collect();
	assert_eq!(
		tools,
		["kubectl_get", "argocd_sync", "rm_everything", "helm_rollback"],
		"stream order, not sorted: this is a log"
	);
}

/// Watching the gate means being able to answer "why was that refused" without
/// leaving the view. The layer and the engine's reason are on screen for the
/// denial that was selected.
#[test]
fn the_selected_denial_shows_the_layer_and_the_reason() {
	let mut screen = screen_over(&fixture());
	screen.set_filter(Filter::Deny);
	screen.follow = false;
	screen.to_start();
	let text = render(&screen, 100, 30);
	assert!(text.contains("argocd_sync"), "{text}");
	assert!(text.contains("deny"), "{text}");
	assert!(text.contains("cedar"), "{text}");
	assert!(text.contains("change freeze cf-2026-11 in effect until 18:00Z"), "{text}");
	assert!(text.contains("write_external"), "side effect is shown: {text}");
	assert!(text.contains("sre-mcp"), "the caller is shown: {text}");
}

/// The reason of the third receipt carries a BEL byte and a tab
/// (`"cedar policy denies\u{7}\t…"`). Neither may reach the terminal; the rest
/// of the text must still be legible.
#[test]
fn a_control_byte_in_the_log_never_reaches_the_terminal() {
	let mut screen = screen_over(&fixture());
	// Third receipt: the denial whose reason carries the control bytes.
	screen.follow = false;
	screen.selected = 2;
	let text = render(&screen, 100, 40);
	assert!(!text.contains('\u{7}'), "a BEL byte reached the screen");
	assert!(!text.contains('\t'), "a tab reached the screen");
	assert!(text.contains("rm_everything"), "{text}");
	assert!(
		text.contains("the request names a destructive capability outside the tenant"),
		"{text}"
	);
}

/// A log written by something other than `telos-gate` — margin writes its own
/// receipts — leaves lines this view cannot read. They are shown and counted as
/// unreadable (a row on screen, not a gap), because a silently skipped line is
/// a decision the operator does not know they missed.
#[test]
fn a_foreign_line_appended_to_the_log_is_shown_as_unreadable() {
	let dir = tempfile::tempdir().expect("temp dir");
	let path = dir.path().join("receipts.jsonl");
	let mut text = std::fs::read_to_string(fixture()).expect("read fixture");
	text.push_str("{\"kind\":\"margin-cycle\",\"cycle\":7,\"pnl\":\"1.20\"}\n");
	text.push_str("{\"v\":1,\"seq\":0,\"type\":\"assistant_mess\"}\n");
	std::fs::write(&path, text).expect("write log");

	let screen = screen_over(&path);
	let counts = screen.counts();
	assert_eq!(counts.total(), 6);
	assert_eq!(counts.allow, 2);
	assert_eq!(counts.deny, 2);
	assert_eq!(counts.unreadable, 2, "one foreign document and one torn line, both kept");
	let text = render(&screen, 120, 30);
	assert!(text.contains("unreadable"), "{text}");
	assert!(text.contains("6 receipts: 2 allow · 2 deny · 2 unreadable"), "{text}");
}

/// The view is a viewer: opening a log must leave its bytes untouched. This is
/// the whole safety claim of the tool, so it is asserted rather than assumed.
#[test]
fn reading_the_log_does_not_modify_it() {
	let dir = tempfile::tempdir().expect("temp dir");
	let path = dir.path().join("receipts.jsonl");
	std::fs::copy(fixture(), &path).expect("copy fixture");
	let before = std::fs::read(&path).expect("read before");
	let screen = screen_over(&path);
	assert_eq!(screen.visible().len(), 4);
	let after = std::fs::read(&path).expect("read after");
	assert_eq!(before, after, "the receipt log was rewritten by a viewer");
}
