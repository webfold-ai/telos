//! Native Markdown workspace panel.  It is intentionally a canvas object,
//! not a browser or an embedded second application.

use std::path::PathBuf;

use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, TextEdit, Vec2};
use uuid::Uuid;

use crate::terminal::panel::{PanelAction, PanelInteraction};

const TITLE_HEIGHT: f32 = 36.0;
const MIN_WIDTH: f32 = 420.0;
const MIN_HEIGHT: f32 = 280.0;

pub struct DocumentPanel {
	pub id:                  Uuid,
	pub title:               String,
	pub path:                Option<PathBuf>,
	pub content:             String,
	pub preview:             bool,
	dirty:                   bool,
	pub position:            Pos2,
	pub size:                Vec2,
	pub color:               Color32,
	pub z_index:             u32,
	pub focused:             bool,
	pub drag_virtual_pos:    Option<Pos2>,
	pub resize_virtual_rect: Option<Rect>,
}

impl DocumentPanel {
	pub fn blank(position: Pos2, size: Vec2, color: Color32) -> Self {
		Self {
            id: Uuid::new_v4(),
            title: "Untitled.md".into(),
            path: None,
            content: "# New note\n\nWrite Markdown here. Mermaid diagrams use fenced blocks:\n\n```mermaid\ngraph TD\n  A[Start] --> B[Work]\n```\n".into(),
            preview: false,
            dirty: true,
            position,
            size,
            color,
            z_index: 0,
            focused: false,
            drag_virtual_pos: None,
            resize_virtual_rect: None,
        }
	}

	pub fn from_path(path: PathBuf, position: Pos2, size: Vec2, color: Color32) -> Option<Self> {
		let content = std::fs::read_to_string(&path).ok()?;
		let title = path
			.file_name()
			.map(|name| name.to_string_lossy().into_owned())
			.unwrap_or_else(|| "Document.md".into());
		Some(Self {
			path: Some(path),
			title,
			content,
			dirty: false,
			..Self::blank(position, size, color)
		})
	}

	pub fn from_saved(state: &crate::state::persistence::PanelState) -> Self {
		let position = Pos2::new(state.position[0], state.position[1]);
		let size = Vec2::new(state.size[0], state.size[1]);
		let color = Color32::from_rgb(state.color[0], state.color[1], state.color[2]);
		let mut panel = if let Some(path) = &state.document_path {
			Self::from_path(path.clone(), position, size, color)
				.unwrap_or_else(|| Self::blank(position, size, color))
		} else {
			Self::blank(position, size, color)
		};
		panel.id = state
			.id
			.as_deref()
			.and_then(|id| Uuid::parse_str(id).ok())
			.unwrap_or_else(Uuid::new_v4);
		panel.title = state.title.clone();
		panel.preview = state.document_preview;
		panel.dirty = false;
		if panel.path.is_none() && !state.document_content.is_empty() {
			panel.content = state.document_content.clone();
		}
		panel.z_index = state.z_index;
		panel.focused = state.focused;
		panel
	}

	pub fn rect(&self) -> Rect {
		Rect::from_min_size(self.position, self.size)
	}

	pub fn is_alive(&self) -> bool {
		false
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
			kind:              "document".into(),
			agent_provider:    None,
			agent_session_id:  None,
			agent_directory:   None,
			agent_source_path: None,
			agent_live:        false,
			document_path:     self.path.clone(),
			document_content:  self.content.clone(),
			document_preview:  self.preview,
		}
	}

	fn save(&mut self) {
		if let Some(path) = &self.path {
			if let Err(error) = std::fs::write(path, &self.content) {
				log::warn!("could not save {}: {error}", path.display());
			} else {
				self.dirty = false;
			}
		}
	}

	fn save_as(&mut self) {
		let Some(path) = rfd::FileDialog::new()
			.set_title("Save Markdown or Mermaid document")
			.add_filter("Markdown", &["md", "markdown", "mdx"])
			.add_filter("Mermaid", &["mmd", "mermaid"])
			.add_filter("Text", &["txt"])
			.set_file_name(&self.title)
			.save_file()
		else {
			return;
		};
		self.path = Some(path.clone());
		self.title = path
			.file_name()
			.map(|name| name.to_string_lossy().into_owned())
			.unwrap_or_else(|| "Document.md".into());
		self.save();
	}

	pub fn show(
		&mut self,
		ui: &mut egui::Ui,
		transform: egui::emath::TSTransform,
		screen_clip: Rect,
	) -> PanelInteraction {
		let mut ix = PanelInteraction::default();
		let rect = self.rect();
		let zoom = transform.scaling;
		let screen = Rect::from_min_max(transform * rect.min, transform * rect.max);
		let painter = ui
			.ctx()
			.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("document")))
			.with_clip_rect(screen.intersect(screen_clip));
		painter.rect_filled(screen, 8.0 * zoom, Color32::from_rgb(24, 25, 29));
		painter.rect_stroke(
			screen,
			8.0 * zoom,
			Stroke::new(
				zoom.max(0.6),
				if self.focused {
					self.color
				} else {
					Color32::from_rgb(55, 60, 70)
				},
			),
		);
		painter.text(
			transform * Pos2::new(rect.left() + 14.0, rect.top() + 9.0),
			egui::Align2::LEFT_TOP,
			format!(
				"▤  {}{}",
				self.title,
				if self.preview {
					"  · preview"
				} else {
					if self.dirty {
						"  · edit *"
					} else {
						"  · edit"
					}
				}
			),
			FontId::monospace((13.0 * zoom).max(8.0)),
			Color32::from_rgb(220, 225, 235),
		);

		let title = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TITLE_HEIGHT));
		let title_response =
			ui.interact(title, egui::Id::new(self.id).with("document-title"), Sense::click_and_drag());
		if title_response.clicked() {
			ix.clicked = true;
		}
		if title_response.dragged_by(egui::PointerButton::Primary) {
			ix.clicked = true;
			ix.dragging_title = true;
			ix.drag_delta = title_response.drag_delta();
		} else {
			self.drag_virtual_pos = None;
		}

		let close = Rect::from_min_size(
			Pos2::new(rect.right() - 30.0, rect.top() + 7.0),
			Vec2::new(22.0, 22.0),
		);
		if ui
			.interact(close, egui::Id::new(self.id).with("document-close"), Sense::click())
			.clicked()
		{
			ix.action = Some(PanelAction::Close);
		}
		painter.text(
			transform * close.center(),
			egui::Align2::CENTER_CENTER,
			"×",
			FontId::proportional((16.0 * zoom).max(9.0)),
			Color32::from_rgb(150, 155, 170),
		);

		let body = Rect::from_min_max(
			Pos2::new(rect.left() + 10.0, rect.top() + TITLE_HEIGHT + 8.0),
			Pos2::new(rect.right() - 10.0, rect.bottom() - 10.0),
		);
		let body_response =
			ui.interact(body, egui::Id::new(self.id).with("document-body"), Sense::click());
		if body_response.clicked() {
			ix.clicked = true;
		}
		let toolbar = Rect::from_min_max(
			Pos2::new(body.left(), body.top()),
			Pos2::new(body.right(), body.top() + 28.0),
		);
		if ui
			.put(
				Rect::from_min_size(toolbar.left_top(), Vec2::new(62.0, 24.0)),
				egui::Button::new("Save"),
			)
			.clicked()
		{
			if self.path.is_some() {
				self.save();
			} else {
				self.save_as();
			}
		}
		if ui
			.put(
				Rect::from_min_size(toolbar.left_top() + Vec2::new(68.0, 0.0), Vec2::new(78.0, 24.0)),
				egui::Button::new("Save as…"),
			)
			.clicked()
		{
			self.save_as();
		}
		if self.preview {
			let preview_body = body.translate(Vec2::new(0.0, 34.0));
			render_markdown(painter.clone(), &self.content, transform, preview_body, zoom);
		} else {
			let editor_body = body.translate(Vec2::new(0.0, 34.0));
			let response = ui
				.allocate_ui_at_rect(editor_body, |ui| {
					ui.add(
						TextEdit::multiline(&mut self.content)
							.font(FontId::monospace((12.0 * zoom).max(8.0)))
							.desired_width(editor_body.width())
							.desired_rows(16),
					)
				})
				.inner;
			if response.changed() {
				self.dirty = true;
			}
			if response.has_focus()
				&& ui.input(|input| input.modifiers.ctrl && input.key_pressed(egui::Key::S))
			{
				if self.path.is_some() {
					self.save();
				} else {
					self.save_as();
				}
			}
		}

		let toggle = Rect::from_min_size(
			Pos2::new(rect.left() + 10.0, rect.bottom() - 30.0),
			Vec2::new(118.0, 22.0),
		);
		if ui
			.put(
				toggle,
				egui::Button::new(if self.preview {
					"Edit Markdown"
				} else {
					"Preview"
				}),
			)
			.clicked()
		{
			self.preview = !self.preview;
		}
		let resize = Rect::from_min_max(
			Pos2::new(rect.right() - 10.0, rect.bottom() - 10.0),
			Pos2::new(rect.right() + 8.0, rect.bottom() + 8.0),
		);
		let resize_response =
			ui.interact(resize, egui::Id::new(self.id).with("document-resize"), Sense::drag());
		if resize_response.dragged_by(egui::PointerButton::Primary) {
			ix.resizing = true;
			ix.resize_delta = resize_response.drag_delta();
		}
		ix
	}

	pub fn apply_resize(&mut self, delta: Vec2) {
		self.size.x = (self.size.x + delta.x).max(MIN_WIDTH);
		self.size.y = (self.size.y + delta.y).max(MIN_HEIGHT);
	}
}

fn render_markdown(
	painter: egui::Painter,
	markdown: &str,
	transform: egui::emath::TSTransform,
	body: Rect,
	zoom: f32,
) {
	let mut y = body.top();
	let mut in_code = false;
	let mut mermaid = false;
	let mut diagram = Vec::new();
	for line in markdown.lines() {
		if line.trim_start().starts_with("```") {
			if in_code && mermaid {
				draw_mermaid(&painter, &diagram, transform, body, y, zoom);
				y += 90.0;
				diagram.clear();
			}
			in_code = !in_code;
			mermaid = in_code && line.contains("mermaid");
			continue;
		}
		if in_code && mermaid {
			diagram.push(line.to_string());
			continue;
		}
		if y > body.bottom() - 34.0 {
			break;
		}
		let (text, size, color) = if let Some(text) = line.strip_prefix("# ") {
			(text, 20.0, Color32::from_rgb(240, 220, 130))
		} else if let Some(text) = line.strip_prefix("## ") {
			(text, 16.0, Color32::from_rgb(225, 205, 140))
		} else if line.starts_with("- ") {
			(line, 13.0, Color32::from_rgb(190, 205, 220))
		} else {
			(line, 13.0, Color32::from_rgb(205, 210, 220))
		};
		painter.text(
			transform * Pos2::new(body.left() + 8.0, y),
			egui::Align2::LEFT_TOP,
			text,
			FontId::monospace((size * zoom).max(8.0)),
			color,
		);
		y += if size > 16.0 { 28.0 } else { 20.0 };
	}
}

fn draw_mermaid(
	painter: &egui::Painter,
	lines: &[String],
	transform: egui::emath::TSTransform,
	body: Rect,
	y: f32,
	zoom: f32,
) {
	let mut x = body.left() + 14.0;
	for line in lines.iter().filter(|line| line.contains("-->")).take(4) {
		let mut parts = line.split("-->").map(str::trim);
		let Some(left) = parts.next() else { continue };
		let Some(right) = parts.next() else { continue };
		let left = left.trim_matches(|c| c == '[' || c == ']');
		let right = right.trim_matches(|c| c == '[' || c == ']');
		let a = Rect::from_min_size(Pos2::new(x, y), Vec2::new(110.0, 34.0));
		let b = Rect::from_min_size(Pos2::new(x + 150.0, y), Vec2::new(130.0, 34.0));
		for node in [a, b] {
			painter.rect_stroke(
				transform * node,
				4.0 * zoom,
				Stroke::new(1.0 * zoom, Color32::from_rgb(95, 170, 205)),
			);
		}
		painter.text(
			transform * a.center(),
			egui::Align2::CENTER_CENTER,
			left,
			FontId::monospace((11.0 * zoom).max(8.0)),
			Color32::WHITE,
		);
		painter.text(
			transform * b.center(),
			egui::Align2::CENTER_CENTER,
			right,
			FontId::monospace((11.0 * zoom).max(8.0)),
			Color32::WHITE,
		);
		painter.line_segment(
			[
				transform * Pos2::new(a.right(), a.center().y),
				transform * Pos2::new(b.left(), b.center().y),
			],
			Stroke::new(1.0 * zoom, Color32::from_rgb(220, 180, 90)),
		);
		x += 300.0;
	}
}
