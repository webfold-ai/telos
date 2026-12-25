//! Terminal lifecycle and the central event loop.
//!
//! A single-task UI loop with event-driven dirty tracking and `tick_animation`
//! for marching-ant edge animation.
//! Installs mouse capture and a panic hook that also disables mouse capture
//! (ratatui's default hook restores the screen but not mouse capture). Draws
//! only when a visible delta exists; drains both channels after the `select!`
//! so input never lags.

use std::io::stdout;

use crossterm::{
	event::{DisableMouseCapture, EnableMouseCapture, Event},
	execute,
};
use ratatui::{
	Terminal,
	backend::{Backend, TestBackend},
	buffer::{Buffer, Cell},
	layout::{Rect, Size},
};
use tokio::{
	sync::mpsc,
	time::{Duration, Instant},
};

use crate::{
	handler,
	state::{App, Transport},
	tailer::{TailRequest, UiEvent},
	ui,
};

/// Frame/tick cadence. 16 ms ≈ 60 fps so marching-ant edges stay smooth.
const TICK: Duration = Duration::from_millis(16);

/// `rataflow`'s default marching-ant phase period. The dependency keeps its
/// internal clock private, so the adapter schedules the documented boundary
/// here and advances the clock with the accumulated elapsed duration.
const ANIMATION_PHASE: Duration = Duration::from_millis(120);

/// Interval for re-deriving time-based agent status (see `App::status_tick`).
const STATUS_TICK: Duration = Duration::from_secs(1);

/// Construct a Ratatui terminal without making the caller depend directly on
/// Ratatui's backend setup. Syndesi uses this with its Bedrock backend.
pub fn new_terminal<B>(backend: B) -> std::io::Result<Terminal<B>>
where
	B: Backend<Error = std::io::Error>,
{
	Terminal::new(backend)
}

/// A retained Ratatui surface for an embedding terminal backend.
///
/// Ratatui's normal `Terminal::draw` API deliberately asks widgets to repaint
/// the complete frame. That is correct for ordinary TUIs, but it is wasteful
/// for Zoetrope's only continuous visual: marching-ant edge animation. This
/// presenter keeps three cell surfaces:
///
/// - `current`: the image currently intended for the terminal;
/// - `underlay`: the last full scene with animated edges omitted;
/// - `presented`: the image known to have reached the backend.
///
/// Structural changes render the full Zoetrope widget tree into a memory
/// backend. Animation restores only old/new edge rectangles from `underlay`,
/// paints the animated paths, and diffs `current` against `presented`.
pub struct RetainedTerminal<B>
where
	B: Backend<Error = std::io::Error>,
{
	output:         B,
	render:         Terminal<TestBackend>,
	current:        Buffer,
	underlay:       Buffer,
	presented:      Buffer,
	animated_rects: Vec<Rect>,
	size:           Size,
}

impl<B> RetainedTerminal<B>
where
	B: Backend<Error = std::io::Error>,
{
	/// Create a retained presenter around the caller-owned terminal backend.
	pub fn new(output: B) -> std::io::Result<Self> {
		let size = output.size()?;
		let area = Rect::new(0, 0, size.width, size.height);
		let render = Terminal::new(TestBackend::new(size.width, size.height)).unwrap();
		Ok(Self {
			output,
			render,
			current: Buffer::empty(area),
			underlay: Buffer::empty(area),
			presented: Buffer::empty(area),
			animated_rects: Vec::new(),
			size,
		})
	}

	fn resize_if_needed(&mut self) -> std::io::Result<()> {
		let size = self.output.size()?;
		if size == self.size {
			return Ok(());
		}
		let area = Rect::new(0, 0, size.width, size.height);
		self.render.resize(area).unwrap();
		self.current = Buffer::empty(area);
		self.underlay = Buffer::empty(area);
		self.presented = Buffer::empty(area);
		self.animated_rects.clear();
		self.size = size;
		self.output.clear()?;
		self.output.flush()
	}

	/// Render a complete scene and rebuild the retained animated-edge underlay.
	pub fn draw_full(
		&mut self,
		app: &mut App,
		pilot: Option<&crate::autopilot::Autopilot>,
	) -> std::io::Result<()> {
		self.resize_if_needed()?;
		let normal = self
			.render
			.draw(|frame| {
				ui::draw(frame, app);
				if let Some(value) = pilot {
					value.draw(frame.buffer_mut());
				}
			})
			.unwrap();
		self.current = normal.buffer.clone();

		// Build the stable layer after the normal pass. The normal pass is
		// intentionally first because ui::draw resolves pending camera focus;
		// the underlay must reflect the settled viewport, not consume that
		// one-shot mutation itself.
		app.flow.set_animated_edges_hidden(true);
		let underlay = self
			.render
			.draw(|frame| {
				ui::draw(frame, app);
				if let Some(value) = pilot {
					value.draw(frame.buffer_mut());
				}
			})
			.unwrap();
		app.flow.set_animated_edges_hidden(false);
		self.underlay = underlay.buffer.clone();
		self.animated_rects = app.flow.animated_edge_terminal_rects();
		self.present()
	}

	/// Patch the active edge animation without re-running the widget tree.
	pub fn patch_animation(&mut self, app: &App) -> std::io::Result<()> {
		let next_rects = app.flow.animated_edge_terminal_rects();
		let old_rects = self.animated_rects.clone();
		for rect in old_rects.into_iter().chain(next_rects.iter().copied()) {
			self.restore_rect(rect);
		}
		app.flow.render_animated_edges(&mut self.current);
		self.animated_rects = next_rects;
		self.present()
	}

	fn restore_rect(&mut self, rect: Rect) {
		let area = self.current.area;
		let left = rect.x.max(area.x);
		let top = rect.y.max(area.y);
		let right = rect
			.x
			.saturating_add(rect.width)
			.min(area.x.saturating_add(area.width));
		let bottom = rect
			.y
			.saturating_add(rect.height)
			.min(area.y.saturating_add(area.height));
		if right <= left || bottom <= top {
			return;
		}
		for y in top..bottom {
			for x in left..right {
				self.current[(x, y)] = self.underlay[(x, y)].clone();
			}
		}
	}

	/// Present only cells whose value differs from the last emitted surface.
	fn present(&mut self) -> std::io::Result<()> {
		let changes: Vec<(u16, u16, Cell)> = self
			.presented
			.diff_iter(&self.current)
			.map(|(x, y, cell)| (x, y, cell.clone()))
			.collect();
		if changes.is_empty() {
			return Ok(());
		}
		self
			.output
			.draw(changes.iter().map(|(x, y, cell)| (*x, *y, cell)))?;
		for (x, y, cell) in changes {
			self.presented[(x, y)] = cell;
		}
		self.output.flush()
	}
}

/// Run Zoetrope with a caller-owned backend and event stream.
///
/// This is the integration seam for Syndesi: Zoetrope's spatial graph, camera,
/// timeline, and handlers remain unchanged, while Bedrock owns terminal I/O.
/// Unlike the upstream compatibility loop, this loop does not repaint an idle
/// screen at 60 Hz. It renders once initially, on activity/input, and at the
/// original animation cadence only when an animation phase actually changes.
pub async fn run_with_terminal<B>(
	mut app: App,
	_tail_tx: mpsc::Sender<TailRequest>,
	mut ui_rx: mpsc::Receiver<UiEvent>,
	mut terminal: RetainedTerminal<B>,
	mut event_rx: mpsc::UnboundedReceiver<Event>,
) -> anyhow::Result<()>
where
	B: Backend<Error = std::io::Error>,
{
	let mut animation_tick = tokio::time::interval(TICK);
	let mut animation_elapsed = Duration::ZERO;
	let mut last_tick = Instant::now();
	let mut last_status_tick = Instant::now();
	#[derive(Clone, Copy, PartialEq, Eq)]
	enum Dirty {
		None,
		Full,
		Animation,
	}
	let mut dirty = Dirty::Full;
	let demo = crate::autopilot::requested();
	let mut pilot: Option<crate::autopilot::Autopilot> = None;
	let mut draw_calls = 0u64;
	let started = Instant::now();

	loop {
		match dirty {
			Dirty::None => {},
			Dirty::Full => {
				draw_calls += 1;
				terminal.draw_full(&mut app, pilot.as_ref())?;
			},
			Dirty::Animation => {
				draw_calls += 1;
				terminal.patch_animation(&app)?;
			},
		}
		let mut next_dirty;

		tokio::select! {
			 _ = animation_tick.tick() => {
				  let now = Instant::now();
				  let elapsed = now - last_tick;
				  // The scheduler still wakes cheaply at 16 ms so camera glides
				  // and replay pacing remain responsive. That is not a repaint:
				  // each stateful clock below has its own visible-delta test.
				  let transport = app.transport();
				  let has_animated_edges = app.flow.edges().iter().any(|edge| edge.animated);
				  let before_viewport = app.flow.viewport;
				  let before_cursor = app.timeline.cursor;
				  let before_folded = app.timeline.folded;
				  let mut timeline_changed = false;

				  if has_animated_edges {
						animation_elapsed = animation_elapsed.saturating_add(elapsed);
				  }
				  let phase_changed = has_animated_edges && animation_elapsed >= ANIMATION_PHASE;
				  if phase_changed {
						app.flow.tick_animation(animation_elapsed);
						animation_elapsed = animation_elapsed.saturating_sub(ANIMATION_PHASE);
				  }
				  if matches!(transport, Transport::Live | Transport::Playing) {
						// This also advances/ages the timeline's ephemeral chips,
						// but returns true only when their cell-level image changes.
						timeline_changed = app.tick_timeline(elapsed);
				  }
				  if app.camera_glide.is_some() {
						let _ = app.flow.tick_auto_pan(elapsed);
						app.tick_camera(elapsed);
				  }
				  let mut pilot_changed = false;
				  if let Some(value) = pilot.as_mut() {
						for event in value.tick(elapsed) {
							 handler::handle_event(&event, &mut app);
							 pilot_changed = true;
						}
				  }
				  let viewport_changed = before_viewport != app.flow.viewport;
				  let cursor_changed = before_cursor != app.timeline.cursor;
				  let fold_changed = before_folded != app.timeline.folded;
				  next_dirty = if pilot_changed
						|| timeline_changed
						|| cursor_changed
						|| fold_changed
						|| viewport_changed
				  {
						Dirty::Full
				  } else if phase_changed {
						Dirty::Animation
				  } else {
						Dirty::None
				  };
				  if pilot
						.as_ref()
						.is_some_and(crate::autopilot::Autopilot::finished)
				  {
						pilot = None;
						if std::env::var_os("PEREGRINE_SESSION_PERF_EXIT").is_some() {
							 app.should_quit = true;
						}
				  }
				  last_tick = now;
				  if now - last_status_tick >= STATUS_TICK {
						app.status_tick();
						last_status_tick = now;
						next_dirty = Dirty::Full;
				  }
			 }
			 Some(event) = ui_rx.recv() => {
				  app.handle_ui_event(event);
				  next_dirty = Dirty::Full;
			 }
			 Some(event) = event_rx.recv() => {
				  if route(&event, &mut app, &mut pilot, demo) {
						break;
				  }
				  next_dirty = Dirty::Full;
			 }
			 else => break,
		}

		while let Ok(event) = event_rx.try_recv() {
			if route(&event, &mut app, &mut pilot, demo) {
				app.should_quit = true;
				break;
			}
			next_dirty = Dirty::Full;
		}
		while let Ok(event) = ui_rx.try_recv() {
			app.handle_ui_event(event);
			next_dirty = Dirty::Full;
		}
		if app.should_quit {
			break;
		}
		dirty = next_dirty;
	}

	if std::env::var_os("PEREGRINE_SESSION_PERF").is_some() {
		let elapsed = started.elapsed().as_secs_f64();
		eprintln!(
			"zoetrope perf: draws={draw_calls} elapsed_s={elapsed:.3} draws_per_sec={:.1}",
			draw_calls as f64 / elapsed.max(f64::EPSILON)
		);
	}

	Ok(())
}

/// Run the TUI to completion.
///
/// Owns the terminal, spawns the crossterm `EventStream` reader into an
/// unbounded channel, ticks at 16 ms, and routes UI events / input each
/// iteration. Returns when the user quits.
pub async fn run(
	mut app: App,
	// Held for the run only to keep the request channel open: the tailer treats a
	// closed channel as "exit", so dropping this sender would kill tailing. No
	// input path sends on it (auto-switch is internal to the tailer).
	_tail_tx: mpsc::Sender<TailRequest>,
	mut ui_rx: mpsc::Receiver<UiEvent>,
) -> anyhow::Result<()> {
	let mut terminal = ratatui::init();
	execute!(stdout(), EnableMouseCapture)?;
	install_panic_hook();

	// Crossterm event reader → unbounded channel (input must never block the
	// tailer's bounded channel, and bursts of mouse motion must not be dropped).
	let (event_tx, mut event_rx) = mpsc::unbounded_channel();
	tokio::spawn(async move {
		use futures::StreamExt;
		let mut reader = crossterm::event::EventStream::new();
		while let Some(Ok(event)) = reader.next().await {
			if event_tx.send(event).is_err() {
				break;
			}
		}
	});

	let mut tick = tokio::time::interval(TICK);
	let mut last_tick = Instant::now();
	let mut last_status_tick = Instant::now();

	// Recording-only scripted pointer (see crate::autopilot). Off unless
	// PEREGRINE_SESSION_DEMO=1, so this is inert for every real user. Armed at
	// startup but only fired by the trigger key, so the tape picks the moment —
	// the waypoints are read off the laid-out graph at that instant.
	let demo = crate::autopilot::requested();
	let mut pilot: Option<crate::autopilot::Autopilot> = None;
	let mut draw_calls = 0u64;
	let started = Instant::now();

	let result = loop {
		// Advance animation/auto-pan EVERY iteration before drawing — otherwise
		// marching-ant edges freeze (the tick_auto_pan return is ignored).
		let now = Instant::now();
		let elapsed = now - last_tick;
		let _ = app.flow.tick_auto_pan(elapsed);
		app.flow.tick_animation(elapsed);
		app.tick_camera(elapsed);
		// Advance the replay playhead (paces replay; no-op while following a
		// live edge, where folding happens as Batches arrive).
		app.tick_timeline(elapsed);
		last_tick = now;

		// Drive the scripted pointer through the REAL event path, so hit
		// testing, the drag threshold, and the scrubber intercept all run.
		if let Some(p) = pilot.as_mut() {
			for ev in p.tick(elapsed) {
				handler::handle_event(&ev, &mut app);
			}
		}
		if pilot
			.as_ref()
			.is_some_and(crate::autopilot::Autopilot::finished)
		{
			pilot = None;
			if std::env::var_os("PEREGRINE_SESSION_PERF_EXIT").is_some() {
				app.should_quit = true;
			}
		}

		// Interactive liveness (main/forks) is time-derived: a quiet session
		// produces no batches, so running→idle transitions need their own
		// clock. ~1s granularity is plenty for a minutes-scale idle window.
		if now - last_status_tick >= STATUS_TICK {
			app.status_tick();
			last_status_tick = now;
		}

		// Draw at the top of the loop, every iteration, so animation is smooth
		// and state changes from the previous iteration are reflected.
		let cursor = pilot.as_ref().map(|p| p.cell());
		draw_calls += 1;
		if let Err(e) = terminal.draw(|frame| {
			ui::draw(frame, &mut app);
			// Painted after the UI so the pointer sits above what it points at.
			if let (Some(p), Some(_)) = (pilot.as_ref(), cursor) {
				p.draw(frame.buffer_mut());
			}
		}) {
			break Err(e.into());
		}

		tokio::select! {
			 _ = tick.tick() => {}
			 Some(ev) = ui_rx.recv() => app.handle_ui_event(ev),
			 Some(ev) = event_rx.recv() => {
				  if route(&ev, &mut app, &mut pilot, demo) {
						break Ok(());
				  }
			 }
		}

		// Drain both channels after the select so neither input nor tailer
		// batches lag behind a single per-frame wakeup.
		let mut quit = false;
		while let Ok(ev) = event_rx.try_recv() {
			if route(&ev, &mut app, &mut pilot, demo) {
				quit = true;
				break;
			}
		}
		while let Ok(ev) = ui_rx.try_recv() {
			app.handle_ui_event(ev);
		}

		if quit || app.should_quit {
			break Ok(());
		}
	};

	// Clean restore regardless of how the loop ended.
	let _ = execute!(stdout(), DisableMouseCapture);
	ratatui::restore();
	if std::env::var_os("PEREGRINE_SESSION_PERF").is_some() {
		let elapsed = started.elapsed().as_secs_f64();
		eprintln!(
			"zoetrope perf: draws={draw_calls} elapsed_s={elapsed:.3} draws_per_sec={:.1}",
			draw_calls as f64 / elapsed.max(f64::EPSILON)
		);
	}
	result
}

/// Install a panic hook that disables mouse capture before delegating to
/// ratatui's screen-restoring hook, so a panic leaves the terminal usable.
///
/// Called after [`fn@ratatui::init`] (which installs the screen-restore hook),
/// so our layer wraps it: we disable mouse capture first, then chain to the
/// prior hook which leaves raw mode / the alternate screen.
pub fn install_panic_hook() {
	let prev = std::panic::take_hook();
	std::panic::set_hook(Box::new(move |info| {
		let _ = execute!(stdout(), DisableMouseCapture);
		prev(info);
	}));
}

/// Route one input event, returning whether the app should quit.
///
/// Both the `select!` arm and the post-select drain go through here so the
/// demo trigger cannot depend on which path an event arrives by.
fn route(
	event: &crossterm::event::Event,
	app: &mut App,
	pilot: &mut Option<crate::autopilot::Autopilot>,
	demo: bool,
) -> bool {
	// Arm the scripted pointer. Waypoints are read off the CURRENT layout, so
	// the script adapts to whatever the graph settled into.
	if demo && pilot.is_none() && crate::autopilot::is_trigger(event) {
		let start = app
			.scrubber_area
			.map_or((40, 10), |b| (b.x + b.width / 2, b.y.saturating_sub(6)));
		*pilot = Some(crate::autopilot::Autopilot::new(start, crate::autopilot::tour(app)));
		return false;
	}
	// While the pilot drives, a stray keypress in the recording terminal must
	// not desync the script. Its own synthesized keys bypass this — they go
	// straight to the handler from the tick loop.
	if pilot.is_some() && crate::autopilot::is_key_press(event) {
		return false;
	}
	handler::handle_event(event, app)
}
