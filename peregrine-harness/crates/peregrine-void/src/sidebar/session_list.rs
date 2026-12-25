// Agent fleet/session list — Jean-style operational navigation for the real
// Void agent panels. The inventory is metadata-first: history does not become
// a canvas terminal until the user chooses it.

use egui::{Color32, Pos2, Vec2};
use uuid::Uuid;

use crate::{
	agent::AgentPanelInfo,
	panel::CanvasPanel,
	sessions::WorkspaceSessionMeta,
	sidebar::{
		HOVER_BG, ITEM_BG, ITEM_ROUNDING, SidebarResponse, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
	},
};

struct SessionRow {
	info:          AgentPanelInfo,
	key:           String,
	panel_id:      Option<Uuid>,
	metadata_only: bool,
}

pub fn draw_session_list(
	ui: &mut egui::Ui,
	panels: &[CanvasPanel],
	inventory: &[WorkspaceSessionMeta],
) -> Vec<SidebarResponse> {
	let mut responses = Vec::new();
	let available_width = ui.available_width();
	let mut sessions = Vec::with_capacity(inventory.len() + panels.len());

	for meta in inventory {
		let key = format!("{}:{}", meta.provider, meta.id);
		let materialized = panels
			.iter()
			.find(|panel| panel.agent_session_key().as_deref() == Some(key.as_str()));
		let (info, panel_id, metadata_only) = if let Some(panel) = materialized {
			(
				panel
					.agent_info()
					.expect("agent session key implies agent panel"),
				Some(panel.id()),
				false,
			)
		} else {
			(
				AgentPanelInfo {
					title:        meta.title.clone(),
					provider:     meta.provider.clone(),
					directory:    meta.directory.clone(),
					status:       meta.status.clone(),
					live:         false,
					child_count:  0,
					tool_count:   0,
					event_count:  0,
					latest_event: None,
				},
				None,
				true,
			)
		};
		sessions.push(SessionRow { info, key, panel_id, metadata_only });
	}

	// Restored or manually-created agent panels can briefly predate a fresh
	// inventory response. Keep them visible instead of making them vanish.
	for panel in panels {
		let Some(info) = panel.agent_info() else {
			continue;
		};
		let key = panel.agent_session_key().unwrap_or_default();
		if !sessions.iter().any(|row| row.key == key) {
			sessions.push(SessionRow { info, key, panel_id: Some(panel.id()), metadata_only: false });
		}
	}

	ui.add_space(8.0);
	ui.horizontal(|ui| {
		ui.label(
			egui::RichText::new("AGENT FLEET")
				.size(10.0)
				.color(TEXT_MUTED)
				.strong(),
		);
		ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
			ui.label(
				egui::RichText::new(sessions.len().to_string())
					.size(10.0)
					.color(TEXT_MUTED),
			);
		});
	});
	ui.add_space(6.0);

	if sessions.is_empty() {
		ui.add_space(18.0);
		ui.painter().text(
			Pos2::new(ui.cursor().center().x, ui.cursor().min.y),
			egui::Align2::CENTER_TOP,
			"No discovered sessions",
			egui::FontId::proportional(11.0),
			TEXT_MUTED,
		);
		ui.allocate_exact_size(Vec2::new(available_width, 28.0), egui::Sense::hover());
		ui.label(
			egui::RichText::new("Syndesi will list Claude, Codex, OpenCode, and Orca sessions here.")
				.size(9.5)
				.color(TEXT_MUTED),
		);
		return responses;
	}

	for row in sessions {
		let is_focused = row
			.panel_id
			.and_then(|id| panels.iter().find(|panel| panel.id() == id))
			.is_some_and(CanvasPanel::focused);
		let (item_rect, _) =
			ui.allocate_exact_size(Vec2::new(available_width, 66.0), egui::Sense::hover());
		let response =
			ui.interact(item_rect, egui::Id::new("session_item").with(&row.key), egui::Sense::click());
		let painter = ui.painter();
		if is_focused {
			painter.rect_filled(item_rect, ITEM_ROUNDING, ITEM_BG);
		} else if response.hovered() {
			painter.rect_filled(item_rect, ITEM_ROUNDING, HOVER_BG);
		}

		let status = status_color(&row.info.status, row.info.live);
		painter.circle_filled(
			Pos2::new(item_rect.left() + 13.0, item_rect.top() + 18.0),
			4.0,
			status,
		);
		painter.text(
			Pos2::new(item_rect.left() + 25.0, item_rect.top() + 10.0),
			egui::Align2::LEFT_TOP,
			format!("{}  {}", provider_glyph(&row.info.provider), shorten(&row.info.title, 25)),
			egui::FontId::proportional(11.5),
			if is_focused {
				TEXT_PRIMARY
			} else {
				TEXT_SECONDARY
			},
		);
		let lifecycle = if row.metadata_only {
			"HISTORY"
		} else {
			status_label(&row.info.status, row.info.live)
		};
		painter.text(
			Pos2::new(item_rect.left() + 25.0, item_rect.top() + 29.0),
			egui::Align2::LEFT_TOP,
			format!("{} · {}", lifecycle, short_dir(&row.info.directory)),
			egui::FontId::monospace(9.5),
			status,
		);

		let counts = if row.metadata_only {
			"metadata only · click to place".to_owned()
		} else if row.info.event_count == 0 {
			"open · activity not hydrated".to_owned()
		} else {
			format!(
				"{} events · {} tools{}",
				row.info.event_count,
				row.info.tool_count,
				if row.info.child_count == 0 {
					String::new()
				} else {
					format!(" · {} children", row.info.child_count)
				}
			)
		};
		painter.text(
			Pos2::new(item_rect.left() + 25.0, item_rect.top() + 47.0),
			egui::Align2::LEFT_TOP,
			counts,
			egui::FontId::monospace(9.0),
			TEXT_MUTED,
		);

		if response.clicked() {
			responses.push(match row.panel_id {
				Some(panel_id) => SidebarResponse::FocusPanel { panel_id },
				None => SidebarResponse::OpenSession { key: row.key.clone() },
			});
		}
		response.context_menu(|ui| {
			ui.label(
				egui::RichText::new(row.key.clone())
					.size(9.0)
					.color(TEXT_MUTED),
			);
			ui.label(
				egui::RichText::new(if row.metadata_only {
					"Click to place on the Void canvas"
				} else {
					"Click to focus the existing canvas panel"
				})
				.size(10.0),
			);
			if let Some(event) = row.info.latest_event.as_deref() {
				ui.label(egui::RichText::new(shorten(event, 56)).size(10.0));
			}
		});
	}

	ui.add_space(8.0);
	ui.label(
		egui::RichText::new("History stays in the fleet until you place it on the canvas")
			.size(9.0)
			.color(TEXT_MUTED),
	);
	responses
}

fn provider_glyph(provider: &str) -> &'static str {
	match provider {
		"claude" => "◈",
		"codex" => "◇",
		"opencode" => "◎",
		"orca" => "◉",
		_ => "●",
	}
}

fn status_label(status: &str, live: bool) -> &'static str {
	if live {
		return "LIVE";
	}
	match status.to_ascii_lowercase().as_str() {
		"waiting" | "permission" | "needs_review" => "ATTENTION",
		"completed" | "success" | "done" => "DONE",
		"failed" | "error" | "blocked" => "BLOCKED",
		_ => "DORMANT",
	}
}

fn status_color(status: &str, live: bool) -> Color32 {
	if live {
		return Color32::from_rgb(92, 220, 148);
	}
	match status.to_ascii_lowercase().as_str() {
		"waiting" | "permission" | "needs_review" => Color32::from_rgb(232, 182, 84),
		"completed" | "success" | "done" => Color32::from_rgb(118, 190, 240),
		"failed" | "error" | "blocked" => Color32::from_rgb(242, 112, 112),
		_ => Color32::from_rgb(154, 168, 190),
	}
}

fn short_dir(value: &str) -> String {
	if value.is_empty() {
		return "directory unavailable".into();
	}
	value
		.rsplit_once('/')
		.map(|(_, tail)| tail.to_owned())
		.unwrap_or_else(|| value.to_owned())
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
