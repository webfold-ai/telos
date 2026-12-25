//! Agent-aware Void canvas panels.
//!
//! An agent session is a normal Void canvas object.  `telos-session` supplies
//! the session facts; Void owns the panel, placement, focus, resize, and canvas
//! interaction.  There is deliberately no second graph viewport here.

use std::{
	path::Path,
	process::Command as ProcessCommand,
	sync::mpsc::{self, Receiver},
	thread,
	time::{Duration, Instant},
};

use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use uuid::Uuid;

use crate::{
	sessions::{ActivitySession, Provider, WorkspaceSessionMeta, session_activity},
	terminal::panel::{PanelAction, PanelInteraction, TerminalPanel},
};

const TITLE_HEIGHT: f32 = 36.0;
const MIN_WIDTH: f32 = 360.0;
const MIN_HEIGHT: f32 = 230.0;
const PANEL_BG: Color32 = Color32::from_rgb(18, 20, 24);
const BORDER: Color32 = Color32::from_rgb(52, 58, 70);
const TEXT: Color32 = Color32::from_rgb(210, 216, 228);
const MUTED: Color32 = Color32::from_rgb(132, 144, 164);

pub struct AgentPanel {
	pub id:                  Uuid,
	pub title:               String,
	pub provider:            String,
	pub session_id:          String,
	pub directory:           String,
	pub status:              String,
	pub source_path:         String,
	pub position:            Pos2,
	pub size:                Vec2,
	pub color:               Color32,
	pub z_index:             u32,
	pub focused:             bool,
	pub drag_virtual_pos:    Option<Pos2>,
	pub resize_virtual_rect: Option<Rect>,
	activity:                Option<ActivitySession>,
	loading:                 bool,
	load_rx:                 Option<Receiver<Result<ActivitySession, String>>>,
	error:                   Option<String>,
	/// A provider session is dormant until it is opened. Once opened this is
	/// the same Void PTY used by an ordinary terminal panel; the activity
	/// adapter is never the interactive surface.
	terminal:                Option<TerminalPanel>,
	orca_handle:             Option<String>,
	orca_screen:             String,
	orca_input:              String,
	orca_loading:            bool,
	orca_rx:                 Option<Receiver<Result<String, String>>>,
	orca_last_poll:          Instant,
}

/// Small, owned projection for fleet/session navigation surfaces.
/// The sidebar reads this from the real canvas panel; it does not own another
/// session registry or transcript model.
#[derive(Clone, Debug)]
pub struct AgentPanelInfo {
	pub title:        String,
	pub provider:     String,
	pub directory:    String,
	pub status:       String,
	pub live:         bool,
	pub child_count:  usize,
	pub tool_count:   usize,
	pub event_count:  usize,
	pub latest_event: Option<String>,
}

impl AgentPanel {
	pub fn from_meta(
		meta: WorkspaceSessionMeta,
		position: Pos2,
		size: Vec2,
		color: Color32,
	) -> Self {
		let orca_handle = meta
			.source_path
			.strip_prefix("orca://terminal/")
			.map(str::to_owned);
		Self {
			id: Uuid::new_v4(),
			title: if meta.title.is_empty() {
				format!("{} session", meta.provider)
			} else {
				meta.title.clone()
			},
			provider: meta.provider,
			session_id: meta.id,
			directory: meta.directory,
			status: meta.status,
			source_path: meta.source_path,
			position,
			size,
			color,
			z_index: 0,
			focused: false,
			drag_virtual_pos: None,
			resize_virtual_rect: None,
			activity: None,
			loading: false,
			load_rx: None,
			error: None,
			terminal: None,
			orca_handle,
			orca_screen: String::new(),
			orca_input: String::new(),
			orca_loading: false,
			orca_rx: None,
			orca_last_poll: Instant::now() - Duration::from_secs(1),
		}
	}

	pub fn from_saved(
		state: &crate::state::persistence::PanelState,
		color: Color32,
	) -> Option<Self> {
		let provider = state.agent_provider.clone()?;
		let session_id = state.agent_session_id.clone()?;
		Some(Self {
			id: state
				.id
				.as_deref()
				.and_then(|id| Uuid::parse_str(id).ok())
				.unwrap_or_else(Uuid::new_v4),
			title: state.title.clone(),
			provider,
			session_id,
			directory: state
				.agent_directory
				.as_ref()
				.map(|path| path.display().to_string())
				.unwrap_or_default(),
			status: if state.agent_live {
				"running".into()
			} else {
				"dormant".into()
			},
			source_path: state.agent_source_path.clone().unwrap_or_default(),
			position: Pos2::new(state.position[0], state.position[1]),
			size: Vec2::new(state.size[0], state.size[1]),
			color,
			z_index: state.z_index,
			focused: state.focused,
			drag_virtual_pos: None,
			resize_virtual_rect: None,
			activity: None,
			loading: false,
			load_rx: None,
			error: None,
			terminal: None,
			orca_handle: state
				.agent_source_path
				.as_deref()
				.and_then(|path| path.strip_prefix("orca://terminal/"))
				.map(str::to_owned),
			orca_screen: String::new(),
			orca_input: String::new(),
			orca_loading: false,
			orca_rx: None,
			orca_last_poll: Instant::now() - Duration::from_secs(1),
		})
	}

	/// Start the provider's real interactive CLI in this panel. The argv is
	/// deliberately the same provider-resume contract Orca uses: Claude
	/// `--resume`, Codex `resume`, and OpenCode `--session`.
	pub fn start_live(&mut self, ctx: &egui::Context) {
		if self.terminal.is_some() || self.provider == "orca" {
			return;
		}
		let Some((program, args)) = resume_command(&self.provider, &self.session_id) else {
			self.error = Some(format!("{} cannot be resumed from this session record", self.provider));
			return;
		};
		let cwd = (!self.directory.is_empty())
			.then(|| Path::new(&self.directory))
			.filter(|path| path.is_dir());
		let mut terminal = TerminalPanel::new_with_command(
			ctx,
			self.position,
			self.size,
			self.color,
			&format!("{}  {}", provider_glyph(&self.provider), self.title),
			Some(program),
			&args,
			cwd,
		);
		terminal.id = self.id;
		terminal.z_index = self.z_index;
		terminal.focused = self.focused;
		self.status = "running".into();
		self.error = None;
		self.terminal = Some(terminal);
	}

	pub fn rect(&self) -> Rect {
		Rect::from_min_size(self.position, self.size)
	}

	pub fn session_key(&self) -> String {
		format!("{}:{}", self.provider, self.session_id)
	}

	pub fn info(&self) -> AgentPanelInfo {
		let (child_count, tool_count, event_count, latest_event) =
			if let Some(activity) = &self.activity {
				let child_count = activity
					.agents
					.iter()
					.filter(|agent| agent.parent.is_some())
					.count();
				let tool_count = activity.agents.iter().map(|agent| agent.tool_calls).sum();
				let latest_event = activity.timeline.last().map(|event| {
					if event.label.is_empty() {
						event.kind.clone()
					} else {
						event.label.clone()
					}
				});
				(child_count, tool_count, activity.timeline.len(), latest_event)
			} else {
				(0, 0, 0, None)
			};

		AgentPanelInfo {
			title: self.title.clone(),
			provider: self.provider.clone(),
			directory: self.directory.clone(),
			status: self.status.clone(),
			live: self.is_alive(),
			child_count,
			tool_count,
			event_count,
			latest_event,
		}
	}

	pub fn linked_session_keys(&self) -> impl Iterator<Item = &str> {
		self
			.activity
			.as_ref()
			.into_iter()
			.flat_map(|activity| activity.linked_sessions.iter())
			.map(|link| link.session.as_str())
	}

	pub fn is_alive(&self) -> bool {
		if let Some(terminal) = &self.terminal {
			return terminal.is_alive();
		}
		matches!(self.status.to_ascii_lowercase().as_str(), "running" | "active" | "working")
	}

	pub fn request_activity(&mut self, ctx: &egui::Context) {
		if self.activity.is_some() || self.loading {
			return;
		}
		self.loading = true;
		self.error = None;
		let provider = self.provider.clone();
		let session_id = self.session_id.clone();
		let (tx, rx) = mpsc::channel();
		let repaint = ctx.clone();
		thread::spawn(move || {
			let result = match Provider::parse(&provider) {
				Some(provider) => session_activity(provider, &session_id),
				None => Err(format!("{provider} is not a store void reads sessions from")),
			};
			let _ = tx.send(result);
			repaint.request_repaint();
		});
		self.load_rx = Some(rx);
	}

	pub fn handle_scroll(&mut self, ctx: &egui::Context, scroll_y: f32) {
		if let Some(terminal) = &mut self.terminal {
			terminal.handle_scroll(ctx, scroll_y);
		}
	}

	pub fn handle_input(&mut self, ctx: &egui::Context) {
		if let Some(terminal) = &mut self.terminal {
			terminal.handle_input(ctx);
		}
	}

	pub fn scroll_hit_test(&self, canvas_pos: Pos2) -> bool {
		self
			.terminal
			.as_ref()
			.map(|terminal| terminal.scroll_hit_test(canvas_pos))
			.unwrap_or_else(|| self.rect().contains(canvas_pos))
	}

	fn poll(&mut self) {
		let Some(rx) = &self.load_rx else {
			return;
		};
		match rx.try_recv() {
			Ok(Ok(activity)) => {
				self.status = activity.status.clone();
				self.activity = Some(activity);
				self.loading = false;
				self.load_rx = None;
			},
			Ok(Err(error)) => {
				self.error = Some(error);
				self.loading = false;
				self.load_rx = None;
			},
			Err(mpsc::TryRecvError::Empty) => {},
			Err(mpsc::TryRecvError::Disconnected) => {
				self.loading = false;
				self.load_rx = None;
			},
		}
	}

	fn request_orca_screen(&mut self, ctx: &egui::Context) {
		let Some(handle) = self.orca_handle.clone() else {
			return;
		};
		if self.orca_loading || self.orca_last_poll.elapsed() < Duration::from_millis(250) {
			return;
		}
		self.orca_loading = true;
		self.orca_last_poll = Instant::now();
		let (tx, rx) = mpsc::channel();
		let repaint = ctx.clone();
		thread::spawn(move || {
			let executable = std::env::var("ORCA_CLI_COMMAND").unwrap_or_else(|_| "orca-ide".into());
			let output = ProcessCommand::new(executable)
				.args(["terminal", "read", "--terminal", &handle, "--screen", "--json"])
				.output();
			let result = output
				.map_err(|error| error.to_string())
				.and_then(|output| {
					let value: serde_json::Value =
						serde_json::from_slice(&output.stdout).map_err(|error| error.to_string())?;
					let text = value
						.pointer("/result/terminal/tail")
						.and_then(serde_json::Value::as_array)
						.map(|lines| {
							lines
								.iter()
								.filter_map(serde_json::Value::as_str)
								.collect::<Vec<_>>()
								.join("\n")
						})
						.unwrap_or_else(|| "Orca terminal screen unavailable".into());
					Ok(text)
				});
			let _ = tx.send(result);
			repaint.request_repaint();
		});
		self.orca_rx = Some(rx);
	}

	fn poll_orca_screen(&mut self) {
		let Some(rx) = &self.orca_rx else { return };
		match rx.try_recv() {
			Ok(Ok(screen)) => {
				self.orca_screen = screen;
				self.orca_loading = false;
				self.orca_rx = None;
			},
			Ok(Err(error)) => {
				self.orca_screen = error;
				self.orca_loading = false;
				self.orca_rx = None;
			},
			Err(mpsc::TryRecvError::Empty) => {},
			Err(mpsc::TryRecvError::Disconnected) => {
				self.orca_loading = false;
				self.orca_rx = None;
			},
		}
	}

	fn send_orca_input(&mut self, ctx: &egui::Context, text: String) {
		let Some(handle) = self.orca_handle.clone() else {
			return;
		};
		if text.is_empty() {
			return;
		}
		let repaint = ctx.clone();
		thread::spawn(move || {
			let executable = std::env::var("ORCA_CLI_COMMAND").unwrap_or_else(|_| "orca-ide".into());
			let _ = ProcessCommand::new(executable)
				.args(["terminal", "send", "--terminal", &handle, "--text", &text, "--enter"])
				.output();
			repaint.request_repaint();
		});
	}

	pub fn to_saved(&self) -> crate::state::persistence::PanelState {
		crate::state::persistence::PanelState {
			id:                Some(self.id.to_string()),
			title:             self.title.clone(),
			position:          [self.position.x, self.position.y],
			size:              [self.size.x, self.size.y],
			color:             [self.color.r(), self.color.g(), self.color.b()],
			z_index:           self.z_index,
			focused:           self.focused,
			kind:              "agent".into(),
			agent_provider:    Some(self.provider.clone()),
			agent_session_id:  Some(self.session_id.clone()),
			agent_directory:   Some(self.directory.clone().into()),
			agent_source_path: Some(self.source_path.clone()),
			agent_live:        self.terminal.is_some(),
			document_path:     None,
			document_content:  String::new(),
			document_preview:  false,
		}
	}

	pub fn show(
		&mut self,
		ui: &mut egui::Ui,
		transform: egui::emath::TSTransform,
		screen_clip: Rect,
	) -> PanelInteraction {
		if let Some(terminal) = &mut self.terminal {
			terminal.position = self.position;
			terminal.size = self.size;
			terminal.color = self.color;
			terminal.focused = self.focused;
			return terminal.show(ui, transform, screen_clip);
		}
		self.poll();
		self.poll_orca_screen();
		if self.provider == "orca" && self.focused {
			self.request_orca_screen(ui.ctx());
		}
		let mut ix = PanelInteraction::default();
		let pr = self.rect();
		let zoom = transform.scaling;
		let screen_pr = Rect::from_min_max(transform * pr.min, transform * pr.max);
		let shared_layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("term_text"));
		let painter = ui
			.ctx()
			.layer_painter(shared_layer)
			.with_clip_rect(screen_pr.intersect(screen_clip));

		painter.rect_filled(screen_pr, 10.0 * zoom, PANEL_BG);
		painter.rect_stroke(
			screen_pr,
			10.0 * zoom,
			Stroke::new(zoom.max(0.6), if self.focused { self.color } else { BORDER }),
		);
		painter.line_segment(
			[
				transform * Pos2::new(pr.left() + 8.0, pr.top() + TITLE_HEIGHT),
				transform * Pos2::new(pr.right() - 8.0, pr.top() + TITLE_HEIGHT),
			],
			Stroke::new((0.7 * zoom).max(0.5), BORDER),
		);

		let title_color = status_color(&self.status);
		let title = format!("{}  {}", provider_glyph(&self.provider), self.title);
		painter.text(
			transform * Pos2::new(pr.left() + 14.0, pr.top() + 9.0),
			egui::Align2::LEFT_TOP,
			title,
			FontId::monospace((13.0 * zoom).max(8.0)),
			TEXT,
		);
		painter.circle_filled(
			transform * Pos2::new(pr.left() + 8.0, pr.top() + TITLE_HEIGHT * 0.5),
			(3.0 * zoom).max(1.5),
			title_color,
		);

		let body = Rect::from_min_max(
			Pos2::new(pr.left() + 12.0, pr.top() + TITLE_HEIGHT + 10.0),
			Pos2::new(pr.right() - 12.0, pr.bottom() - 12.0),
		);
		let body_response =
			ui.interact(body, egui::Id::new(self.id).with("agent-body"), Sense::click());
		if body_response.clicked() {
			ix.clicked = true;
			if self.provider != "orca" {
				self.start_live(ui.ctx());
			} else {
				self.request_activity(ui.ctx());
			}
		}

		let body_painter = ui
			.ctx()
			.layer_painter(shared_layer)
			.with_clip_rect(Rect::from_min_max(transform * body.min, transform * body.max));
		body_painter.text(
			transform * body.left_top(),
			egui::Align2::LEFT_TOP,
			format!("{}  ·  {}", self.status, self.directory),
			FontId::monospace((11.0 * zoom).max(8.0)),
			title_color,
		);
		body_painter.text(
			transform * (body.left_top() + Vec2::new(0.0, 22.0)),
			egui::Align2::LEFT_TOP,
			format!("{}:{}", self.provider, self.session_id),
			FontId::monospace((10.0 * zoom).max(7.0)),
			MUTED,
		);

		let mut y = 50.0;
		if self.provider == "orca" {
			body_painter.text(
				transform * (body.left_top() + Vec2::new(0.0, y)),
				egui::Align2::LEFT_TOP,
				format!("LIVE ORCA  ·  {}", self.orca_handle.as_deref().unwrap_or("terminal")),
				FontId::monospace((10.0 * zoom).max(7.0)),
				title_color,
			);
			let screen_body = Rect::from_min_max(
				Pos2::new(body.left() + 4.0, body.top() + 24.0),
				Pos2::new(body.right() - 4.0, body.bottom() - 42.0),
			);
			body_painter.text(
				transform * screen_body.left_top(),
				egui::Align2::LEFT_TOP,
				if self.orca_screen.is_empty() {
					"Connecting to live Orca terminal…"
				} else {
					&self.orca_screen
				},
				FontId::monospace((10.0 * zoom).max(7.0)),
				TEXT,
			);
			let input_rect = Rect::from_min_max(
				Pos2::new(body.left() + 2.0, body.bottom() - 32.0),
				Pos2::new(body.right() - 2.0, body.bottom() - 4.0),
			);
			let response = ui.put(
				input_rect,
				egui::TextEdit::singleline(&mut self.orca_input)
					.hint_text("Send input to the live Orca terminal…")
					.font(FontId::monospace((11.0 * zoom).max(8.0))),
			);
			if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
				let text = std::mem::take(&mut self.orca_input);
				self.send_orca_input(ui.ctx(), text);
			}
		} else if let Some(activity) = &self.activity {
			let tool_count: usize = activity.agents.iter().map(|agent| agent.tool_calls).sum();
			body_painter.text(
				transform * (body.left_top() + Vec2::new(0.0, y)),
				egui::Align2::LEFT_TOP,
				format!(
					"{} agents  ·  {} tools  ·  {} events  ·  {}",
					activity.agents.len(),
					tool_count,
					activity.timeline.len(),
					if activity.live { "LIVE" } else { "HISTORY" }
				),
				FontId::monospace((10.0 * zoom).max(7.0)),
				TEXT,
			);
			y += 24.0;
			for event in activity.timeline.iter().rev().take(5) {
				body_painter.text(
					transform * (body.left_top() + Vec2::new(0.0, y)),
					egui::Align2::LEFT_TOP,
					format!("{}  {}", event.kind, shorten(&event.label, 42)),
					FontId::monospace((10.0 * zoom).max(7.0)),
					MUTED,
				);
				y += 18.0;
			}
			if let Some(agent) = activity.agents.iter().find(|agent| agent.parent.is_none()) {
				let child_count = activity
					.agents
					.iter()
					.filter(|child| child.parent.as_deref() == Some(agent.id.as_str()))
					.count();
				body_painter.text(
					transform * Pos2::new(body.left(), body.bottom() - 16.0),
					egui::Align2::LEFT_BOTTOM,
					format!("{} children  ·  {} tok", child_count, fmt_tokens(agent.output_tokens)),
					FontId::monospace((10.0 * zoom).max(7.0)),
					title_color,
				);
			}
		} else if self.loading {
			body_painter.text(
				transform * (body.left_top() + Vec2::new(0.0, y)),
				egui::Align2::LEFT_TOP,
				"Loading session activity…",
				FontId::monospace((11.0 * zoom).max(8.0)),
				MUTED,
			);
		} else if let Some(error) = &self.error {
			body_painter.text(
				transform * (body.left_top() + Vec2::new(0.0, y)),
				egui::Align2::LEFT_TOP,
				shorten(error, 48),
				FontId::monospace((10.0 * zoom).max(7.0)),
				Color32::from_rgb(240, 120, 120),
			);
		} else {
			body_painter.text(
				transform * (body.left_top() + Vec2::new(0.0, y)),
				egui::Align2::LEFT_TOP,
				"Click to run/resume  ·  title to inspect history",
				FontId::monospace((11.0 * zoom).max(8.0)),
				MUTED,
			);
		}

		let title_response = ui.interact(
			Rect::from_min_size(pr.min, Vec2::new(pr.width(), TITLE_HEIGHT)),
			egui::Id::new(self.id).with("agent-title"),
			Sense::click_and_drag(),
		);
		if title_response.clicked_by(egui::PointerButton::Primary) {
			ix.clicked = true;
			self.request_activity(ui.ctx());
		}
		if title_response.dragged_by(egui::PointerButton::Primary) {
			ix.clicked = true;
			ix.dragging_title = true;
			ix.drag_delta = title_response.drag_delta();
		} else {
			self.drag_virtual_pos = None;
		}

		let close_rect = Rect::from_min_max(
			Pos2::new(pr.right() - 28.0, pr.top() + 7.0),
			Pos2::new(pr.right() - 7.0, pr.top() + 29.0),
		);
		let close_response =
			ui.interact(close_rect, egui::Id::new(self.id).with("agent-close"), Sense::click());
		if close_response.clicked() {
			ix.action = Some(PanelAction::Close);
		}
		painter.text(
			transform * close_rect.center(),
			egui::Align2::CENTER_CENTER,
			"×",
			FontId::proportional((16.0 * zoom).max(9.0)),
			if close_response.hovered() {
				Color32::from_rgb(240, 100, 100)
			} else {
				MUTED
			},
		);

		let resize_rect = Rect::from_min_max(
			Pos2::new(pr.right() - 10.0, pr.bottom() - 10.0),
			Pos2::new(pr.right() + 8.0, pr.bottom() + 8.0),
		);
		let resize_response =
			ui.interact(resize_rect, egui::Id::new(self.id).with("agent-resize"), Sense::drag());
		if resize_response.dragged_by(egui::PointerButton::Primary) {
			ix.resizing = true;
			ix.resize_delta = resize_response.drag_delta();
		}
		if resize_response.hovered() || resize_response.dragged() {
			ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
		}
		painter.line_segment(
			[
				transform * Pos2::new(pr.right() - 16.0, pr.bottom() - 5.0),
				transform * Pos2::new(pr.right() - 5.0, pr.bottom() - 16.0),
			],
			Stroke::new((1.0 * zoom).max(0.5), MUTED),
		);
		ix
	}

	pub fn apply_resize(&mut self, delta: Vec2) {
		self.size.x = (self.size.x + delta.x).max(MIN_WIDTH);
		self.size.y = (self.size.y + delta.y).max(MIN_HEIGHT);
	}
}

fn resume_command(provider: &str, session_id: &str) -> Option<(&'static str, Vec<String>)> {
	if session_id.is_empty() || session_id.chars().any(|c| c.is_control()) {
		return None;
	}
	match provider {
		"claude" => Some(("claude", vec!["--resume".into(), session_id.into()])),
		"codex" => Some(("codex", vec!["resume".into(), session_id.into()])),
		"opencode" => Some(("opencode", vec!["--session".into(), session_id.into()])),
		// peregrine/pi: interactive resume of an on-disk session transcript.
		"pi" => Some(("pi", vec!["--resume".into(), session_id.into()])),
		_ => None,
	}
}

fn provider_glyph(provider: &str) -> &'static str {
	match provider {
		"claude" => "◈",
		"codex" => "◇",
		"opencode" => "◎",
		"orca" => "◉",
		"pi" => "π",
		_ => "●",
	}
}

fn status_color(status: &str) -> Color32 {
	match status.to_ascii_lowercase().as_str() {
		"running" | "active" | "working" => Color32::from_rgb(92, 220, 148),
		"waiting" | "permission" | "needs_review" => Color32::from_rgb(232, 182, 84),
		"completed" | "success" | "done" => Color32::from_rgb(118, 190, 240),
		"failed" | "error" | "blocked" => Color32::from_rgb(242, 112, 112),
		_ => Color32::from_rgb(154, 168, 190),
	}
}

fn fmt_tokens(tokens: u64) -> String {
	if tokens < 1_000 {
		tokens.to_string()
	} else if tokens < 1_000_000 {
		format!("{:.1}k", tokens as f64 / 1_000.0)
	} else {
		format!("{:.1}M", tokens as f64 / 1_000_000.0)
	}
}

fn shorten(value: &str, max: usize) -> String {
	let mut chars = value.chars();
	let text: String = chars.by_ref().take(max).collect();
	if chars.next().is_some() {
		format!("{text}…")
	} else {
		text
	}
}
