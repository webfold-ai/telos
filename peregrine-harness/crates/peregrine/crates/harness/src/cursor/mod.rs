// Stub — Cursor was removed with the niche adapters; Peregrine surfaces its
// presence only via the still-supported `/*NICHE*/HarnessId::Pi` enum variant
// (no Peregrine-blessed installer, no Peregrine-owned driver).
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use futures::stream::BoxStream;
use peregrine_proto::{
	AgentEvent, HarnessId, Model, ReasoningLevel, RunRequest, SlashCommand, SteeringMode,
};

use crate::{Harness, HarnessError, ModelCatalog, ModelContext, RunControls};

pub struct CursorHarness {
	executable: Option<PathBuf>,
}

impl CursorHarness {
	pub fn new() -> Self {
		Self { executable: None }
	}

	pub fn with_executable(mut self, p: PathBuf) -> Self {
		self.executable = Some(p);
		self
	}

	pub fn sdk_version() -> &'static str {
		"0.0.0-stub"
	}
}

impl Default for CursorHarness {
	fn default() -> Self {
		Self::new()
	}
}

#[async_trait]
impl Harness for CursorHarness {
	fn id(&self) -> HarnessId {
		/* NICHE */
		HarnessId::Pi
	}

	fn display_name(&self) -> &str {
		"Cursor (stub)"
	}

	fn supports_steering(&self) -> bool {
		false
	}

	fn steering_mode(&self) -> SteeringMode {
		SteeringMode::TurnBoundary
	}

	fn reasoning_levels(&self) -> &[ReasoningLevel] {
		&[]
	}

	fn installed(&self) -> bool {
		false
	}

	fn executable_path(&self) -> Option<PathBuf> {
		self.executable.clone()
	}

	fn deterministic_turn_end(&self) -> bool {
		false
	}

	async fn models(&self) -> Result<Vec<Model>, HarnessError> {
		Ok(Vec::new())
	}

	fn model_context(&self) -> Result<Option<ModelContext>, HarnessError> {
		Ok(None)
	}

	fn fallback_models(&self) -> Vec<Model> {
		Vec::new()
	}

	async fn model_catalog(&self, _force: bool) -> Result<ModelCatalog, HarnessError> {
		Ok(ModelCatalog { models: Vec::new(), source: "stub" })
	}

	async fn commands(&self) -> Result<Vec<SlashCommand>, HarnessError> {
		Ok(Vec::new())
	}

	async fn run(
		&self,
		_request: RunRequest,
		_controls: RunControls,
	) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
		Err(HarnessError::NotInstalled("Cursor adapter retired".into()))
	}
}

pub async fn login_command(_auth_path: &Path) -> Result<crate::process::Command, std::io::Error> {
	Ok(crate::process::Command::new("true"))
}
