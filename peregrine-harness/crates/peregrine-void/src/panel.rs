// CanvasPanel — unified wrapper for panels on the canvas

use egui::{Color32, Pos2, Rect, Vec2};
use uuid::Uuid;

use crate::{
	agent::{AgentPanel, AgentPanelInfo},
	document::DocumentPanel,
	terminal::panel::{PanelInteraction, TerminalPanel},
};

pub enum CanvasPanel {
	Terminal(TerminalPanel),
	Agent(AgentPanel),
	Document(DocumentPanel),
}

impl CanvasPanel {
	pub fn id(&self) -> Uuid {
		match self {
			Self::Terminal(t) => t.id,
			Self::Agent(a) => a.id,
			Self::Document(d) => d.id,
		}
	}

	pub fn title(&self) -> &str {
		match self {
			Self::Terminal(t) => &t.title,
			Self::Agent(a) => &a.title,
			Self::Document(d) => &d.title,
		}
	}

	pub fn set_title(&mut self, title: String) {
		match self {
			Self::Terminal(t) => t.title = title,
			Self::Agent(a) => a.title = title,
			Self::Document(d) => d.title = title,
		}
	}

	pub fn position(&self) -> Pos2 {
		match self {
			Self::Terminal(t) => t.position,
			Self::Agent(a) => a.position,
			Self::Document(d) => d.position,
		}
	}

	pub fn set_position(&mut self, pos: Pos2) {
		match self {
			Self::Terminal(t) => t.position = pos,
			Self::Agent(a) => a.position = pos,
			Self::Document(d) => d.position = pos,
		}
	}

	pub fn size(&self) -> Vec2 {
		match self {
			Self::Terminal(t) => t.size,
			Self::Agent(a) => a.size,
			Self::Document(d) => d.size,
		}
	}

	pub fn color(&self) -> Color32 {
		match self {
			Self::Terminal(t) => t.color,
			Self::Agent(a) => a.color,
			Self::Document(d) => d.color,
		}
	}

	pub fn z_index(&self) -> u32 {
		match self {
			Self::Terminal(t) => t.z_index,
			Self::Agent(a) => a.z_index,
			Self::Document(d) => d.z_index,
		}
	}

	pub fn set_z_index(&mut self, z: u32) {
		match self {
			Self::Terminal(t) => t.z_index = z,
			Self::Agent(a) => a.z_index = z,
			Self::Document(d) => d.z_index = z,
		}
	}

	pub fn focused(&self) -> bool {
		match self {
			Self::Terminal(t) => t.focused,
			Self::Agent(a) => a.focused,
			Self::Document(d) => d.focused,
		}
	}

	pub fn set_focused(&mut self, f: bool) {
		match self {
			Self::Terminal(t) => t.focused = f,
			Self::Agent(a) => a.focused = f,
			Self::Document(d) => d.focused = f,
		}
	}

	pub fn rect(&self) -> Rect {
		match self {
			Self::Terminal(t) => t.rect(),
			Self::Agent(a) => a.rect(),
			Self::Document(d) => d.rect(),
		}
	}

	pub fn is_alive(&self) -> bool {
		match self {
			Self::Terminal(t) => t.is_alive(),
			Self::Agent(a) => a.is_alive(),
			Self::Document(d) => d.is_alive(),
		}
	}

	pub fn drag_virtual_pos(&self) -> Option<Pos2> {
		match self {
			Self::Terminal(t) => t.drag_virtual_pos,
			Self::Agent(a) => a.drag_virtual_pos,
			Self::Document(d) => d.drag_virtual_pos,
		}
	}

	pub fn set_drag_virtual_pos(&mut self, pos: Option<Pos2>) {
		match self {
			Self::Terminal(t) => t.drag_virtual_pos = pos,
			Self::Agent(a) => a.drag_virtual_pos = pos,
			Self::Document(d) => d.drag_virtual_pos = pos,
		}
	}

	pub fn resize_virtual_rect(&self) -> Option<Rect> {
		match self {
			Self::Terminal(t) => t.resize_virtual_rect,
			Self::Agent(a) => a.resize_virtual_rect,
			Self::Document(d) => d.resize_virtual_rect,
		}
	}

	pub fn set_resize_virtual_rect(&mut self, rect: Option<Rect>) {
		match self {
			Self::Terminal(t) => t.resize_virtual_rect = rect,
			Self::Agent(a) => a.resize_virtual_rect = rect,
			Self::Document(d) => d.resize_virtual_rect = rect,
		}
	}

	pub fn apply_resize(&mut self, delta: Vec2) {
		match self {
			Self::Terminal(t) => t.apply_resize(delta),
			Self::Agent(a) => a.apply_resize(delta),
			Self::Document(d) => d.apply_resize(delta),
		}
	}

	#[allow(dead_code)]
	pub fn apply_resize_left(&mut self, delta: Vec2) {
		match self {
			Self::Terminal(t) => t.apply_resize_left(delta),
			Self::Agent(a) => {
				let old_right = a.position.x + a.size.x;
				a.position.x += delta.x;
				a.size.x = (old_right - a.position.x).max(360.0);
				a.apply_resize(Vec2::new(0.0, delta.y));
			},
			Self::Document(d) => {
				let old_right = d.position.x + d.size.x;
				d.position.x += delta.x;
				d.size.x = (old_right - d.position.x).max(420.0);
				d.apply_resize(Vec2::new(0.0, delta.y));
			},
		}
	}

	pub fn show(
		&mut self,
		ui: &mut egui::Ui,
		transform: egui::emath::TSTransform,
		screen_clip: Rect,
	) -> PanelInteraction {
		match self {
			Self::Terminal(t) => t.show(ui, transform, screen_clip),
			Self::Agent(a) => a.show(ui, transform, screen_clip),
			Self::Document(d) => d.show(ui, transform, screen_clip),
		}
	}

	pub fn to_saved(&self) -> crate::state::persistence::PanelState {
		match self {
			Self::Terminal(t) => t.to_saved(),
			Self::Agent(a) => a.to_saved(),
			Self::Document(d) => d.to_saved(),
		}
	}

	pub fn scroll_hit_test(&self, canvas_pos: Pos2) -> bool {
		match self {
			Self::Terminal(t) => t.scroll_hit_test(canvas_pos),
			Self::Agent(a) => a.scroll_hit_test(canvas_pos),
			Self::Document(d) => d.rect().contains(canvas_pos),
		}
	}

	pub fn handle_scroll(&mut self, ctx: &egui::Context, scroll_y: f32) {
		match self {
			Self::Terminal(t) => t.handle_scroll(ctx, scroll_y),
			Self::Agent(a) => a.handle_scroll(ctx, scroll_y),
			Self::Document(_) => {},
		}
	}

	pub fn sync_title(&mut self) {
		match self {
			Self::Terminal(t) => t.sync_title(),
			Self::Agent(_) => {},
			Self::Document(_) => {},
		}
	}

	pub fn handle_input(&mut self, ctx: &egui::Context) {
		match self {
			Self::Terminal(t) => t.handle_input(ctx),
			Self::Agent(a) => a.handle_input(ctx),
			Self::Document(_) => {},
		}
	}

	pub fn agent_session_key(&self) -> Option<String> {
		match self {
			Self::Terminal(_) => None,
			Self::Agent(a) => Some(a.session_key()),
			Self::Document(_) => None,
		}
	}

	pub fn agent_info(&self) -> Option<AgentPanelInfo> {
		match self {
			Self::Agent(agent) => Some(agent.info()),
			Self::Terminal(_) | Self::Document(_) => None,
		}
	}

	pub fn linked_agent_sessions(&self) -> Vec<String> {
		match self {
			Self::Terminal(_) => Vec::new(),
			Self::Agent(a) => a.linked_session_keys().map(str::to_owned).collect(),
			Self::Document(_) => Vec::new(),
		}
	}
}
