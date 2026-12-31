//! Stable managed-session refusal vocabulary.

/// The closed refusal set. Every arm is one named cause a caller can match on
/// and a test can assert on: no free-form string to pattern-match, and no
/// refusal is an empty success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The path is not one this endpoint answers.
    NotFound,
    Unauthorized,
    Forbidden,
    Locked,
    InputPending,
    /// The method is not the one this path answers.
    MethodNotAllowed,
    /// The body is over [`super::MAX_BODY_BYTES`].
    BodyTooLarge,
    /// The body is not one this build reads: not JSON, an unknown field, a
    /// missing field, or a field of the wrong type. The message names the
    /// field or the parse error by path.
    Malformed(String),
    /// The session id is not one directory name, so it cannot name a session.
    SessionIdShape(String),
    /// No session with that id is in this work directory.
    UnknownSession(String),
    /// A session with that id already exists here, so the id is not canonical.
    SessionExists(String),
    /// The record names a different session than the one the caller presented.
    SessionMismatch {
        presented: String,
        recorded: String,
    },
    /// The record could not be read, or its digest chain did not verify.
    Record(String),
    /// The caller named a generation the record has passed.
    StaleGeneration {
        stated: u64,
        current: u64,
    },
    /// The caller named a generation the record has not reached.
    UnknownGeneration {
        stated: u64,
        current: u64,
    },
    /// This `input_id` already carries a different body.
    InputIdConflict {
        input_id: String,
    },
    /// The cursor is past the record's end, so it names nothing.
    UnknownCursor {
        after: u64,
        last: u64,
    },
    /// The decision this endpoint's own decision seam refused, by its own name.
    Decision(String),
    /// The record could not be written.
    Io(String),
}

impl Refusal {
    /// The cause's stable name: the string a caller matches on, the `error`
    /// field of the JSON outcome, and the name a control reddens on.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::NotFound => "not_found",
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::Locked => "session_locked",
            Self::InputPending => "input_pending",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::BodyTooLarge => "body_too_large",
            Self::Malformed(_) => "malformed",
            Self::SessionIdShape(_) => "session_id_shape",
            Self::UnknownSession(_) => "unknown_session",
            Self::SessionExists(_) => "session_exists",
            Self::SessionMismatch { .. } => "session_mismatch",
            Self::Record(_) => "record",
            Self::StaleGeneration { .. } => "stale_generation",
            Self::UnknownGeneration { .. } => "unknown_generation",
            Self::InputIdConflict { .. } => "input_id_conflict",
            Self::UnknownCursor { .. } => "unknown_cursor",
            Self::Decision(_) => "decision",
            Self::Io(_) => "io",
        }
    }

    /// The HTTP status this cause answers with. The mapping is total and lives
    /// here so no caller invents one: a malformed body is the caller's `400`,
    /// a body over the bound is `413`, a session that is not there is `404`, a
    /// conflict with the record is `409`, and a record or a write that failed
    /// is `500`.
    pub fn status(&self) -> u16 {
        match self {
            Self::NotFound => 404,
            Self::Unauthorized => 401,
            Self::Forbidden => 403,
            Self::Locked | Self::InputPending => 409,
            Self::MethodNotAllowed => 405,
            Self::BodyTooLarge => 413,
            Self::Malformed(_) => 400,
            Self::SessionIdShape(_) => 400,
            Self::UnknownSession(_) => 404,
            Self::SessionExists(_) => 409,
            Self::SessionMismatch { .. } => 409,
            Self::Record(_) => 500,
            Self::StaleGeneration { .. } | Self::UnknownGeneration { .. } => 409,
            Self::InputIdConflict { .. } => 409,
            Self::UnknownCursor { .. } => 400,
            Self::Decision(_) => 409,
            Self::Io(_) => 500,
        }
    }

    /// The name the answer carries. It is [`Refusal::as_str`] for every arm but
    /// the decision one, which carries the **native** decision seam's own name
    /// (`no_pending_question`, `decision_id_conflict`, …): the managed route
    /// adds no vocabulary of its own for a decision it did not make.
    pub fn error_name(&self) -> String {
        match self {
            Self::Decision(name) => name.clone(),
            other => other.as_str().to_string(),
        }
    }

    /// The human-readable half of the refusal, beside [`Refusal::as_str`]. It
    /// is a diagnostic: a caller branches on the name, never on this text.
    pub fn message(&self) -> String {
        match self {
            Self::Malformed(detail) | Self::Record(detail) | Self::Io(detail) => detail.clone(),
            Self::SessionIdShape(id) => {
                format!("`{id}` must be one directory name under sessions/")
            }
            Self::UnknownSession(id) => format!("no session `{id}` in this work directory"),
            Self::SessionExists(id) => format!("a session `{id}` already exists here"),
            Self::SessionMismatch {
                presented,
                recorded,
            } => {
                format!("the record names session {recorded}, not {presented}")
            }
            Self::StaleGeneration { stated, current } => {
                format!("generation {stated} is behind the record's generation {current}")
            }
            Self::UnknownGeneration { stated, current } => {
                format!("generation {stated} is ahead of the record's generation {current}")
            }
            Self::InputIdConflict { input_id } => {
                format!("input id {input_id} already carries a different body")
            }
            Self::UnknownCursor { after, last } => {
                format!("cursor {after} is past the record's last revision {last}")
            }
            Self::Decision(detail) => detail.clone(),
            other => other.as_str().to_string(),
        }
    }
}
