//! peregrine-void — the Void infinite-canvas terminal surface.
//!
//! One GUI executable, two surfaces: `peregrine-desktop --frontend void` calls
//! [`run`] in-process instead of exec'ing a second binary, so there is nothing
//! to ship, sign, or launch alongside the session controller.
//!
//! Void's own argv vocabulary (`--syndesi`, a `void://` deep link) is forwarded
//! here unchanged by the merged binary; logging is installed only when the
//! caller has not done so already.

mod agent;
mod app;
mod canvas;
mod command_palette;
mod deeplink;
mod document;
mod panel;
mod sessions;
mod shortcuts;
mod sidebar;
mod state;
mod terminal;
mod theme;
mod update;
mod utils;

use std::sync::Arc;

use anyhow::Result;

/// The name this surface answers to on `peregrine-desktop --frontend <name>`
/// and through `PEREGRINE_FRONTEND`.
pub const FRONTEND: &str = peregrine_frontend::VOID_NAME;

/// Launch the Void surface.
///
/// `argv` is the forwarded tail of the merged binary's arguments: `--syndesi`,
/// a `void://` deep link, or nothing at all.
pub fn run(argv: Vec<String>) -> Result<()> {
	// The desktop frontend installs a `tracing` subscriber; a bare launch has no
	// logger at all. `try_init` covers the second case without fighting the first
	// (egui/eframe and the ported Void modules log through the `log` facade).
	let _ = env_logger::try_init();
	log::info!("Starting Void terminal...");

	deeplink::register::ensure_registered();

	let syndesi_bootstrap = argv.iter().any(|arg| arg == "--syndesi");
	let url_arg = argv.iter().find(|arg| arg.starts_with("void://")).cloned();

	if let Some(ref url) = url_arg {
		if deeplink::ipc::try_send_to_running(url) {
			log::info!("Sent deep-link to running instance: {url}");
			return Ok(());
		}
	}

	let icon = {
		let png = include_bytes!("../assets/icon.png");
		let img = image::load_from_memory(png)
			.expect("Failed to load app icon")
			.to_rgba8();
		let (w, h) = img.dimensions();
		egui::IconData { rgba: img.into_raw(), width: w, height: h }
	};

	let options = eframe::NativeOptions {
		viewport: egui::ViewportBuilder::default()
			.with_title(format!("Syndesi · Void | v{}", env!("CARGO_PKG_VERSION")))
			.with_inner_size([1024.0, 640.0])
			.with_min_inner_size([640.0, 400.0])
			.with_icon(Arc::new(icon)),
		renderer: eframe::Renderer::Wgpu,
		..Default::default()
	};

	eframe::run_native(
		"Syndesi · Void",
		options,
		Box::new(move |cc| Ok(Box::new(app::VoidApp::new(cc, url_arg, syndesi_bootstrap)))),
	)
	.map_err(|e| anyhow::anyhow!("eframe error: {}", e))?;

	Ok(())
}
