//! Output-binding notebook codec: the source file stays output-free, and a
//! snapshot file binds each block's outputs to the sha256 of the code that
//! produced it.
//!
//! This is the second codec beside [`crate::notebook`], not a replacement for
//! it: the editable projection still round-trips a notebook through text, and
//! this one round-trips its *outputs* through a separate file.
//!
//! # The two files
//!
//! ```text
//! analysis.ipynb                              the source file: code + markdown, no outputs
//! snapshots/analysis.latest.snapshot.ipynb     the outputs, bound to the code that made them
//! ```
//!
//! The source file is the notebook with every recorded code block's `outputs`
//! emptied and `execution_count` nulled. The snapshot is JSON:
//!
//! ```json
//! {
//!  "format": "pi-edit.notebook-outputs/1",
//!  "blocks": [
//!   { "cell_index": 0, "content_hash": "<sha256 of cell 0's source>",
//!     "execution_count": 7, "outputs": [ { "output_type": "stream", ... } ] }
//!  ]
//! }
//! ```
//!
//! A block's outputs are re-attached only when the cell it was recorded from is
//! still a code cell whose source hashes to the recorded `content_hash`. Edit
//! the code and its stale outputs are dropped, not shown as if they came from
//! the new code; edit nothing and the round trip is exact.
//!
//! # Ambiguity is refused, not guessed
//!
//! Two code cells can hold identical source, and then the content hash cannot
//! tell them apart: delete the first and the second shifts onto the first's
//! index, where an index-and-hash binding would hand it the deleted cell's
//! outputs. Whenever a `content_hash` is carried by more than one code cell -
//! in the snapshot or in the target notebook - the binding is ambiguous, and
//! this codec attaches nothing unless a stable `cell.id` present in both the
//! recorded block and the target cell resolves it. An ambiguous block keeps an
//! empty `outputs` array rather than another cell's result.
//!
//! The `content_hash` is taken over the canonical JSON of the `source` value,
//! never over a lossy text projection, so a malformed source (a non-string
//! element inside the array, or a value that is neither a string nor an array)
//! can never hash the same as a different one.
//!
//! Format mechanism taken from Deepnote's open file format (Apache-2.0): a
//! per-block `contentHash` (SHA-256 of the block's content) and a snapshot file
//! kept separate from the source so outputs never dirty the source diff. The
//! idea only - no Deepnote code.

use std::{
	collections::{HashMap, HashSet},
	path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::notebook::{NotebookError, stringify_indent1, validate_notebook};

/// The snapshot format tag. A snapshot written under another format is refused,
/// never guessed.
pub const SNAPSHOT_FORMAT: &str = "pi-edit.notebook-outputs/1";
/// The directory snapshots live in, beside the source notebook.
pub const SNAPSHOT_DIR: &str = "snapshots";
/// The suffix of the `latest` snapshot file (`analysis.ipynb` ->
/// `analysis.latest.snapshot.ipynb`).
pub const SNAPSHOT_SUFFIX: &str = ".latest.snapshot.ipynb";

/// One code block's outputs, bound to the content hash of the code that
/// produced them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputBlock {
	/// The cell's position in the source notebook.
	pub cell_index:      usize,
	/// sha256 hex of the cell's source at the time the outputs were recorded.
	pub content_hash:    String,
	/// The cell's stable Jupyter `id`, when it had one. It is what
	/// disambiguates two code cells with identical source.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub cell_id:         Option<String>,
	/// The cell's `execution_count`, kept exactly as it was (including an
	/// explicit null).
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub execution_count: Option<Value>,
	/// The cell's `outputs` array.
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub outputs:         Option<Vec<Value>>,
}

/// The outputs of every recorded block, in cell order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutputSnapshot {
	/// The snapshot format tag ([`SNAPSHOT_FORMAT`]).
	pub format: String,
	/// One entry per block that had outputs or an execution count.
	#[serde(default)]
	pub blocks: Vec<OutputBlock>,
}

impl OutputSnapshot {
	/// A snapshot carrying `blocks` under the current format tag.
	#[must_use]
	pub fn new(blocks: Vec<OutputBlock>) -> Self {
		Self { format: SNAPSHOT_FORMAT.to_string(), blocks }
	}
}

/// The canonical JSON of a cell's `source` value, which is what the content
/// hash is taken over.
///
/// An absent `source` is a distinct sentinel that no JSON serialization can
/// produce, so "no source key" never hashes like a real value.
fn canonical_source_json(source: Option<&Value>) -> String {
	match source {
		None => "<absent-source>".to_string(),
		Some(value) => {
			serde_json::to_string(value).unwrap_or_else(|_| "<unserializable-source>".to_string())
		},
	}
}

/// sha256 hex of a cell's canonical `source` JSON - the content hash an output
/// block is bound to.
///
/// The canonical JSON is hashed rather than the text projection: a projection
/// that drops a non-string array element (or every element of a non-array
/// source) would make two different cells hash identically, and a stale output
/// would then survive an edit.
#[must_use]
pub fn cell_content_hash(cell: &Value) -> String {
	let canonical = canonical_source_json(cell.get("source"));
	format!("{:x}", Sha256::digest(canonical.as_bytes()))
}

/// The stable Jupyter `id` of a cell, when it carries a string one.
fn cell_id(cell: &Value) -> Option<String> {
	cell.get("id").and_then(Value::as_str).map(str::to_owned)
}

/// Where a notebook's snapshot file lives:
/// `snapshots/<stem>.latest.snapshot.ipynb` beside it.
#[must_use]
pub fn snapshot_path(notebook: &Path) -> PathBuf {
	let stem = notebook
		.file_stem()
		.map_or_else(|| "notebook".to_string(), |stem| stem.to_string_lossy().into_owned());
	notebook
		.parent()
		.unwrap_or_else(|| Path::new("."))
		.join(SNAPSHOT_DIR)
		.join(format!("{stem}{SNAPSHOT_SUFFIX}"))
}

/// Strip every code block's outputs into a snapshot, leaving the source
/// notebook output-free.
///
/// Only blocks with a non-empty `outputs` array or a non-null `execution_count`
/// are recorded; every other cell is returned untouched, which is what makes
/// [`attach_outputs`] an exact inverse for them.
#[must_use]
pub fn extract_outputs(notebook: &Value) -> (Value, OutputSnapshot) {
	let mut source = notebook.clone();
	let mut blocks = Vec::new();
	if let Some(cells) = source.get_mut("cells").and_then(Value::as_array_mut) {
		for (cell_index, cell) in cells.iter_mut().enumerate() {
			if cell.get("cell_type").and_then(Value::as_str) != Some("code") {
				continue;
			}
			let content_hash = cell_content_hash(cell);
			let cell_id = cell_id(cell);
			let Some(object) = cell.as_object_mut() else {
				continue;
			};
			let outputs = object.get("outputs").and_then(Value::as_array).cloned();
			let execution_count = object.get("execution_count").cloned();
			let has_outputs = outputs.as_ref().is_some_and(|outputs| !outputs.is_empty());
			let has_count = execution_count
				.as_ref()
				.is_some_and(|count| !count.is_null());
			if !has_outputs && !has_count {
				continue;
			}
			blocks.push(OutputBlock { cell_index, content_hash, cell_id, execution_count, outputs });
			if let Some(outputs) = object.get_mut("outputs") {
				*outputs = Value::Array(Vec::new());
			}
			if let Some(execution_count) = object.get_mut("execution_count") {
				*execution_count = Value::Null;
			}
		}
	}
	(source, OutputSnapshot::new(blocks))
}

/// Re-attach a snapshot's outputs to the blocks whose code still hashes to what
/// produced them.
///
/// A block whose source changed, whose cell is no longer code, or whose cell is
/// gone keeps no outputs: a stale output shown beside new code is a lie about
/// what ran. A block whose code is not unique is ambiguous and keeps no outputs
/// either, unless its recorded `cell.id` still names exactly one target cell.
#[must_use]
pub fn attach_outputs(notebook: &Value, snapshot: &OutputSnapshot) -> Value {
	let mut joined = notebook.clone();
	let Some(cells) = joined.get_mut("cells").and_then(Value::as_array_mut) else {
		return joined;
	};

	// How many target code cells carry each content hash, and which index each
	// unambiguous cell id names.
	let mut target_hashes: HashMap<String, usize> = HashMap::new();
	let mut id_to_index: HashMap<String, Option<usize>> = HashMap::new();
	for (index, cell) in cells.iter().enumerate() {
		if cell.get("cell_type").and_then(Value::as_str) != Some("code") {
			continue;
		}
		*target_hashes.entry(cell_content_hash(cell)).or_default() += 1;
		if let Some(id) = cell_id(cell) {
			id_to_index
				.entry(id)
				.and_modify(|slot| *slot = None)
				.or_insert(Some(index));
		}
	}
	let mut block_hashes: HashMap<&str, usize> = HashMap::new();
	for block in &snapshot.blocks {
		*block_hashes.entry(block.content_hash.as_str()).or_default() += 1;
	}

	for block in &snapshot.blocks {
		// A recorded cell id is authoritative: the cell it named either still
		// exists, exactly once, or the block is gone and its outputs are gone
		// with it. Never fall back to the index when an id was recorded.
		let (index, id_bound) = match block.cell_id.as_deref() {
			Some(id) => match id_to_index.get(id) {
				Some(Some(index)) => (*index, true),
				_ => continue,
			},
			None => (block.cell_index, false),
		};
		let Some(cell) = cells.get_mut(index) else {
			continue;
		};
		if cell.get("cell_type").and_then(Value::as_str) != Some("code") {
			continue;
		}
		if cell_content_hash(cell) != block.content_hash {
			continue;
		}
		let ambiguous = target_hashes.get(&block.content_hash).copied().unwrap_or(0) > 1
			|| block_hashes
				.get(block.content_hash.as_str())
				.copied()
				.unwrap_or(0)
				> 1;
		if ambiguous && !id_bound {
			continue;
		}
		let Some(object) = cell.as_object_mut() else {
			continue;
		};
		if let Some(outputs) = &block.outputs {
			object.insert("outputs".to_string(), Value::Array(outputs.clone()));
		}
		if let Some(execution_count) = &block.execution_count {
			object.insert("execution_count".to_string(), execution_count.clone());
		}
	}
	joined
}

/// Serialize a snapshot as indented JSON (the same writer as the notebook
/// codec).
#[must_use]
pub fn snapshot_json(snapshot: &OutputSnapshot) -> String {
	stringify_indent1(&serde_json::to_value(snapshot).expect("a snapshot is JSON"))
}

/// Parse a snapshot file, refusing a format tag this codec does not implement
/// and refusing two blocks recorded for one cell index.
pub fn parse_snapshot(json: &str, display: &str) -> Result<OutputSnapshot, NotebookError> {
	let snapshot: OutputSnapshot = serde_json::from_str(json).map_err(|error| {
		NotebookError::InvalidSnapshot { display: display.to_string(), detail: error.to_string() }
	})?;
	if snapshot.format != SNAPSHOT_FORMAT {
		return Err(NotebookError::InvalidSnapshot {
			display: display.to_string(),
			detail:  format!(
				"unsupported format {:?} (expected {SNAPSHOT_FORMAT:?})",
				snapshot.format
			),
		});
	}
	let mut seen = HashSet::new();
	for block in &snapshot.blocks {
		if !seen.insert(block.cell_index) {
			return Err(NotebookError::InvalidSnapshot {
				display: display.to_string(),
				detail:  format!("duplicate cell_index {}", block.cell_index),
			});
		}
	}
	Ok(snapshot)
}

/// Split a notebook's JSON into (source file, snapshot file), both as indented
/// JSON.
pub fn split_notebook_json(json: &str, display: &str) -> Result<(String, String), NotebookError> {
	let json = json.strip_prefix('\u{feff}').unwrap_or(json);
	let notebook: Value = serde_json::from_str(json)
		.map_err(|_| NotebookError::InvalidJson { display: display.to_string() })?;
	validate_notebook(&notebook, display)?;
	let (source, snapshot) = extract_outputs(&notebook);
	Ok((stringify_indent1(&source), snapshot_json(&snapshot)))
}

/// Join a source file and its snapshot back into one notebook JSON, attaching
/// only the blocks whose code is unchanged.
pub fn join_notebook_json(
	source_json: &str,
	snapshot_json: &str,
	display: &str,
) -> Result<String, NotebookError> {
	let source_json = source_json.strip_prefix('\u{feff}').unwrap_or(source_json);
	let notebook: Value = serde_json::from_str(source_json)
		.map_err(|_| NotebookError::InvalidJson { display: display.to_string() })?;
	validate_notebook(&notebook, display)?;
	let snapshot = parse_snapshot(snapshot_json, display)?;
	Ok(stringify_indent1(&attach_outputs(&notebook, &snapshot)))
}

#[cfg(test)]
mod tests {
	use super::*;

	const OUTPUTS_FIXTURE: &str = include_str!("../tests/fixtures/notebooks/outputs.ipynb");

	fn fixture() -> Value {
		serde_json::from_str(OUTPUTS_FIXTURE).expect("the fixture is JSON")
	}

	/// Two code cells with identical source and different outputs - the shape
	/// the content hash alone cannot tell apart.
	fn duplicate_cells(with_ids: bool) -> Value {
		let mut first = serde_json::json!({
			"cell_type": "code", "execution_count": 1,
			"outputs": [{"output_type": "stream", "name": "stdout", "text": ["one\n"]}],
			"source": ["x = 1\n"]
		});
		let mut second = serde_json::json!({
			"cell_type": "code", "execution_count": 2,
			"outputs": [{"output_type": "stream", "name": "stdout", "text": ["two\n"]}],
			"source": ["x = 1\n"]
		});
		if with_ids {
			first["id"] = serde_json::json!("cell-a");
			second["id"] = serde_json::json!("cell-b");
		}
		serde_json::json!({
			"cells": [first, second],
			"metadata": {}, "nbformat": 4, "nbformat_minor": 5
		})
	}

	#[test]
	fn the_fixture_round_trips_exactly() {
		let notebook = fixture();
		let (source, snapshot) = extract_outputs(&notebook);
		assert_eq!(
			attach_outputs(&source, &snapshot),
			notebook,
			"extract then attach is the identity"
		);

		let (source_json, snapshot_json) =
			split_notebook_json(OUTPUTS_FIXTURE, "outputs.ipynb").unwrap();
		let joined = join_notebook_json(&source_json, &snapshot_json, "outputs.ipynb").unwrap();
		assert_eq!(serde_json::from_str::<Value>(&joined).unwrap(), notebook);
	}

	#[test]
	fn the_source_file_holds_no_outputs_and_the_snapshot_holds_them() {
		let notebook = fixture();
		let (source, snapshot) = extract_outputs(&notebook);
		for cell in source["cells"].as_array().unwrap() {
			if cell["cell_type"] == "code" {
				assert_eq!(cell["outputs"], serde_json::json!([]), "the source file stays output-free");
				assert!(cell["execution_count"].is_null(), "and count-free");
			}
		}
		assert_eq!(snapshot.blocks.len(), 2, "two code blocks carried outputs or a count");
		assert_eq!(snapshot.blocks[0].cell_index, 0);
		assert_eq!(snapshot.blocks[0].content_hash, cell_content_hash(&notebook["cells"][0]));
		assert!(!snapshot.blocks[0].outputs.as_ref().unwrap().is_empty());
	}

	#[test]
	fn an_edited_block_loses_its_outputs_and_the_others_keep_theirs() {
		let notebook = fixture();
		let (mut source, snapshot) = extract_outputs(&notebook);
		source["cells"][0]["source"] = serde_json::json!(["print(\"edited\")\n"]);

		let joined = attach_outputs(&source, &snapshot);
		assert_eq!(joined["cells"][0]["outputs"], serde_json::json!([]), "stale outputs are dropped");
		assert!(joined["cells"][0]["execution_count"].is_null());
		assert_eq!(
			joined["cells"][2]["outputs"], notebook["cells"][2]["outputs"],
			"an untouched block keeps its outputs"
		);
	}

	#[test]
	fn a_block_bound_to_another_hash_is_not_attached() {
		let notebook = fixture();
		let (source, mut snapshot) = extract_outputs(&notebook);
		snapshot.blocks[1].content_hash = "0".repeat(64);

		let joined = attach_outputs(&source, &snapshot);
		assert_eq!(joined["cells"][2]["outputs"], serde_json::json!([]));
		assert_eq!(joined["cells"][0]["outputs"], notebook["cells"][0]["outputs"]);
	}

	#[test]
	fn identical_code_blocks_without_ids_keep_no_outputs() {
		let notebook = duplicate_cells(false);
		let (source, snapshot) = extract_outputs(&notebook);
		assert_eq!(
			snapshot.blocks[0].content_hash, snapshot.blocks[1].content_hash,
			"same code, same hash"
		);
		let joined = attach_outputs(&source, &snapshot);
		for index in 0..2 {
			assert_eq!(
				joined["cells"][index]["outputs"],
				serde_json::json!([]),
				"an ambiguous block is refused, not guessed"
			);
			assert!(joined["cells"][index]["execution_count"].is_null());
		}
	}

	#[test]
	fn identical_code_blocks_bound_by_cell_id_keep_their_own_outputs() {
		let notebook = duplicate_cells(true);
		let (source, snapshot) = extract_outputs(&notebook);
		assert_eq!(snapshot.blocks[0].cell_id.as_deref(), Some("cell-a"));
		assert_eq!(snapshot.blocks[1].cell_id.as_deref(), Some("cell-b"));
		assert_eq!(attach_outputs(&source, &snapshot), notebook, "the ids keep them apart");
	}

	#[test]
	fn a_shifted_duplicate_block_is_not_attached_to_the_survivor() {
		// The reviewer's probe: two identical code cells, delete cell 0, attach.
		let notebook = duplicate_cells(false);
		let (mut source, snapshot) = extract_outputs(&notebook);
		let cells = source["cells"].as_array_mut().unwrap();
		cells.remove(0);

		let joined = attach_outputs(&source, &snapshot);
		assert_eq!(joined["cells"].as_array().unwrap().len(), 1, "the survivor");
		assert_eq!(
			joined["cells"][0]["outputs"],
			serde_json::json!([]),
			"the survivor must not receive the deleted cell's outputs"
		);
		assert!(joined["cells"][0]["execution_count"].is_null(), "nor its execution count");
	}

	#[test]
	fn a_shifted_duplicate_block_with_cell_ids_lands_on_its_own_cell() {
		let notebook = duplicate_cells(true);
		let (mut source, snapshot) = extract_outputs(&notebook);
		let cells = source["cells"].as_array_mut().unwrap();
		cells.remove(0);

		let joined = attach_outputs(&source, &snapshot);
		assert_eq!(joined["cells"][0]["id"], serde_json::json!("cell-b"));
		assert_eq!(
			joined["cells"][0]["outputs"],
			serde_json::json!([{"output_type": "stream", "name": "stdout", "text": ["two\n"]}]),
			"the id names the survivor, so its own outputs come back"
		);
		assert_eq!(joined["cells"][0]["execution_count"], serde_json::json!(2));
	}

	#[test]
	fn a_non_string_element_inside_the_source_array_is_not_invisible() {
		let notebook = serde_json::json!({
			"cells": [{
				"cell_type": "code", "execution_count": 1,
				"outputs": [{"output_type": "stream", "name": "stdout", "text": ["v1\n"]}],
				"source": ["print(1)\n", 42, "print(2)\n"]
			}],
			"metadata": {}, "nbformat": 4, "nbformat_minor": 5
		});
		let (mut source, snapshot) = extract_outputs(&notebook);
		source["cells"][0]["source"] = serde_json::json!(["print(1)\n", 999, "print(2)\n"]);
		assert_ne!(
			cell_content_hash(&source["cells"][0]),
			snapshot.blocks[0].content_hash,
			"the two malformed sources must not hash alike"
		);

		let joined = attach_outputs(&source, &snapshot);
		assert_eq!(joined["cells"][0]["outputs"], serde_json::json!([]), "the stale v1 is dropped");
		assert!(joined["cells"][0]["execution_count"].is_null());
	}

	#[test]
	fn a_non_string_source_value_is_not_invisible() {
		let notebook = serde_json::json!({
			"cells": [{
				"cell_type": "code", "execution_count": 1,
				"outputs": [{"output_type": "stream", "name": "stdout", "text": ["v1\n"]}],
				"source": 5
			}],
			"metadata": {}, "nbformat": 4, "nbformat_minor": 5
		});
		let (mut source, snapshot) = extract_outputs(&notebook);
		source["cells"][0]["source"] = serde_json::json!(7);
		assert_ne!(
			cell_content_hash(&source["cells"][0]),
			snapshot.blocks[0].content_hash,
			"5 and 7 must not hash alike"
		);

		let joined = attach_outputs(&source, &snapshot);
		assert_eq!(joined["cells"][0]["outputs"], serde_json::json!([]), "the stale v1 is dropped");
		assert!(joined["cells"][0]["execution_count"].is_null());
	}

	#[test]
	fn a_malformed_source_is_refused_at_the_file_entry_points() {
		for bad in [serde_json::json!(["print(1)\n", 42]), serde_json::json!(5)] {
			let notebook = serde_json::json!({
				"cells": [{"cell_type": "code", "execution_count": 1, "outputs": [], "source": bad}],
				"metadata": {}, "nbformat": 4, "nbformat_minor": 5
			});
			let json = serde_json::to_string(&notebook).unwrap();
			let error = split_notebook_json(&json, "bad.ipynb").unwrap_err();
			assert!(
				error.to_string().contains("source"),
				"the file entry point refuses a malformed source: {error}"
			);
		}
	}

	#[test]
	fn the_snapshot_json_round_trips_and_refuses_another_format() {
		let (_, snapshot) = extract_outputs(&fixture());
		let json = snapshot_json(&snapshot);
		assert_eq!(parse_snapshot(&json, "outputs.ipynb").unwrap(), snapshot);

		let foreign = json.replace(SNAPSHOT_FORMAT, "someone-else.notebook-outputs/9");
		assert!(parse_snapshot(&foreign, "outputs.ipynb").is_err());
		assert!(parse_snapshot("not json", "outputs.ipynb").is_err());
	}

	#[test]
	fn a_snapshot_with_two_blocks_for_one_cell_is_refused() {
		let (_, snapshot) = extract_outputs(&fixture());
		let mut doubled = snapshot.clone();
		doubled.blocks[1].cell_index = doubled.blocks[0].cell_index;
		let json = snapshot_json(&doubled);
		let error = parse_snapshot(&json, "outputs.ipynb").unwrap_err();
		assert!(
			error.to_string().contains("duplicate cell_index"),
			"two blocks for one cell index are refused, not last-wins: {error}"
		);
	}

	#[test]
	fn the_snapshot_sits_beside_the_notebook() {
		assert_eq!(
			snapshot_path(Path::new("project/analysis.ipynb")),
			PathBuf::from("project/snapshots/analysis.latest.snapshot.ipynb")
		);
		assert_eq!(
			snapshot_path(Path::new("analysis.ipynb")),
			PathBuf::from("snapshots/analysis.latest.snapshot.ipynb")
		);
	}
}
