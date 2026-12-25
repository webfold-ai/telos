//! What the canvas draws for a session: its identity in the fleet list, and
//! the activity a panel shows once the session is opened.

use serde::{Deserialize, Serialize};

/// First-paint identity for a session in the fleet list. Transcript bodies
/// are intentionally absent; the full [`ActivitySession`] is read for a
/// session the user opens.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WorkspaceSessionMeta {
	pub id:          String,
	pub provider:    String,
	pub title:       String,
	pub directory:   String,
	pub source_path: String,
	/// When the store last wrote the session, if it will say.
	pub updated_at:  Option<String>,
	/// `live` or `replay`.
	pub status:      String,
}

/// One opened session: its transcript as the panel shows it.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActivitySession {
	pub id:                String,
	pub provider:          String,
	pub title:             String,
	pub directory:         String,
	pub source_path:       String,
	pub updated_at:        Option<String>,
	/// `live` or `replay`.
	pub status:            String,
	pub live:              bool,
	pub agents:            Vec<ActivityAgent>,
	pub timeline:          Vec<ActivityEvent>,
	pub replay_item_count: usize,
	/// Whether the view follows the session's live edge: the same as `live`.
	pub following:         bool,
	/// Sessions linked to this one. Nothing states a link yet, so this is empty.
	pub linked_sessions:   Vec<ActivityLink>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ActivityLink {
	pub session:  String,
	pub relation: String,
}

/// One agent of a session. A transcript is one conversation, so a session
/// has the one main agent; the fields a graph of several agents would fill
/// (`kind`, `glyph`, `agent_type`, `parent`) are kept for that shape.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActivityAgent {
	pub id:            String,
	/// `main` for the session's own agent.
	pub kind:          String,
	/// `active` while the session is live, else `idle`.
	pub status:        String,
	pub glyph:         String,
	/// The provider the session came from.
	pub agent_type:    Option<String>,
	pub description:   Option<String>,
	pub parent:        Option<String>,
	/// The last model the transcript names.
	pub model:         Option<String>,
	pub tool_calls:    usize,
	/// The output tokens of every model response in the transcript, summed.
	pub output_tokens: u64,
	pub first_at:      Option<String>,
	pub last_at:       Option<String>,
	pub tools:         Vec<ActivityTool>,
}

/// One tool call, paired with its result.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActivityTool {
	pub id:          String,
	pub name:        String,
	/// The call's arguments on one line, cut short.
	pub summary:     Option<String>,
	/// `pending` until the result arrives, then `ok`.
	pub state:       String,
	pub started_at:  Option<String>,
	pub ended_at:    Option<String>,
	pub duration_ms: Option<i64>,
}

/// One line of a session's timeline.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ActivityEvent {
	pub sequence:  usize,
	pub timestamp: Option<String>,
	pub actor:     String,
	/// `<provider>:<kind>`, as `codex:tool`.
	pub kind:      String,
	pub label:     String,
	/// The record's words on one line, cut short. Absent where there are none.
	pub detail:    Option<String>,
}
