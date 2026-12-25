use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// User-editable Void interaction bindings. Keep these as readable strings so
/// the file is useful to people and portable across keyboard layouts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
	#[serde(default = "default_pan_toggle")]
	pub pan_toggle:      String,
	#[serde(default = "default_palette")]
	pub command_palette: String,
	#[serde(default = "default_sidebar")]
	pub toggle_sidebar:  String,
	#[serde(default = "default_minimap")]
	pub toggle_minimap:  String,
	#[serde(default = "default_grid")]
	pub toggle_grid:     String,
}

fn default_pan_toggle() -> String {
	"Space".into()
}
fn default_palette() -> String {
	"Ctrl+Shift+P".into()
}
fn default_sidebar() -> String {
	"Ctrl+B".into()
}
fn default_minimap() -> String {
	"Ctrl+M".into()
}
fn default_grid() -> String {
	"Ctrl+G".into()
}

impl Default for Settings {
	fn default() -> Self {
		Self {
			pan_toggle:      default_pan_toggle(),
			command_palette: default_palette(),
			toggle_sidebar:  default_sidebar(),
			toggle_minimap:  default_minimap(),
			toggle_grid:     default_grid(),
		}
	}
}

impl Settings {
	fn path() -> Option<PathBuf> {
		Some(
			directories::ProjectDirs::from("", "", "void")?
				.data_dir()
				.join("settings.json"),
		)
	}

	pub fn load() -> Self {
		Self::path()
			.and_then(|path| std::fs::read_to_string(path).ok())
			.and_then(|body| serde_json::from_str(&body).ok())
			.unwrap_or_default()
	}

	pub fn save(&self) {
		let Some(path) = Self::path() else { return };
		let Some(parent) = path.parent() else { return };
		if std::fs::create_dir_all(parent).is_err() {
			return;
		}
		if let Ok(body) = serde_json::to_string_pretty(self) {
			let _ = std::fs::write(path, body);
		}
	}
}
