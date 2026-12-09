//! The W10 memory/skill record shape (`design/knowledge-design.md` §3) and the
//! provenance law.
//!
//! A record is immutable on disk: edits, supersessions and retractions are new
//! records naming their target (append-only, no hard deletes). `class` and
//! `origin` are **derived from the write path** ([`WritePath`]), never supplied
//! by a writer: an agent cannot claim `human`, and an import cannot claim
//! `agent-authored`. A record missing provenance is still *readable* (it is
//! evidence that something was written) but [`MemoryRecord::has_provenance`] is
//! false, so the renderers refuse it (`docs/DIAGNOSTICS.md` §0.3 applied to
//! memory).
//!
//! `body_hash` is the W02 revision-hash function (lowercase hex SHA-256 over
//! the body bytes, [`crate::store::sha256_hex`]); the W10 controls pin it equal
//! to `telos_agent::tools::hash::content_hash` on shared vectors.

use serde::{Deserialize, Serialize};

/// The on-disk record schema version. Additive fields reset nothing.
pub const MEMORY_SCHEMA_VERSION: u32 = 1;

/// The one content hash: lowercase hex SHA-256 over the raw bytes (W02
/// revision-hash function; the store's verified instrument).
pub fn content_hash(bytes: &[u8]) -> String {
    crate::store::sha256_hex(bytes)
}

/// True when `s` is a well-formed [`content_hash`] (64 lowercase hex chars).
pub fn is_content_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// The body hash of a memory body: the W02 revision-hash function over the
/// body bytes.
pub fn body_hash(body: &str) -> String {
    content_hash(body.as_bytes())
}

/// A ULID-shaped id. Delegates to the store's one ULID minter (the W31 note
/// id), so ids share one encoding and need no OS RNG.
pub fn new_memory_id(wall_unix_ms: i64, entropy: &[u8]) -> String {
    crate::notes::record::new_note_id(wall_unix_ms, entropy)
}

/// A wall-clock stamp with its clock named. Re-exported from the W31 note
/// record so every append-only store labels wall time the same way.
pub type LabeledWall = crate::notes::LabeledWall;

/// What a memory is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Fact,
    Preference,
    Procedure,
    Skill,
}

impl MemoryKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fact => "fact",
            Self::Preference => "preference",
            Self::Procedure => "procedure",
            Self::Skill => "skill",
        }
    }

    /// A skill carries a file path and a verified content hash (§T6).
    pub const fn is_skill(self) -> bool {
        matches!(self, Self::Skill)
    }
}

/// The immutable provenance class. Set at write time by the write path and
/// never rewritten; promotion records an endorser, not a new class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryClass {
    Human,
    /// The agent authored it in its own scope.
    AgentAuthored,
    /// The agent proposed it for a wider scope or a skill baseline.
    AgentProposed,
    /// Imported from an incumbent store.
    Imported,
}

impl MemoryClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::AgentAuthored => "agent-authored",
            Self::AgentProposed => "agent-proposed",
            Self::Imported => "imported",
        }
    }

    pub const fn is_agent(self) -> bool {
        matches!(self, Self::AgentAuthored | Self::AgentProposed)
    }
}

/// A memory's derived curation state on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryStatus {
    Active,
    Superseded,
    Retracted,
}

/// Where a memory applies (`global | project:<path> | session:<id>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Project(String),
    Session(String),
}

impl Scope {
    /// The wire spelling: `global`, `project:<path>` or `session:<id>`.
    pub fn as_wire(&self) -> String {
        match self {
            Self::Global => "global".to_string(),
            Self::Project(path) => format!("project:{path}"),
            Self::Session(id) => format!("session:{id}"),
        }
    }

    /// Parse the wire spelling. Anything else is not a scope.
    ///
    /// Total over [`Self::as_wire`]: a `project:` or `session:` with an empty
    /// payload parses, because [`Self::as_wire`] emits it and
    /// [`MemoryStore::load`](crate::memory::MemoryStore::load) is fail-closed on
    /// one unreadable line. The empty-payload scope is inert where scope is
    /// compared — it names no project and no session — and it round-trips
    /// through the store, so an existing line stays loadable.
    pub fn parse(s: &str) -> Option<Self> {
        if s == "global" {
            return Some(Self::Global);
        }
        s.strip_prefix("project:")
            .map(|p| Self::Project(p.to_string()))
            .or_else(|| {
                s.strip_prefix("session:")
                    .map(|p| Self::Session(p.to_string()))
            })
    }

    /// The agent may author in its own session/project scope; a wider scope is
    /// a proposal (`design/knowledge-design.md` §7).
    pub fn is_wider_than(&self, other: &Scope) -> bool {
        fn rank(s: &Scope) -> u8 {
            match s {
                Scope::Global => 2,
                Scope::Project(_) => 1,
                Scope::Session(_) => 0,
            }
        }
        rank(self) > rank(other)
    }
}

impl Serialize for Scope {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.as_wire())
    }
}

impl<'de> Deserialize<'de> for Scope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Scope::parse(&s).ok_or_else(|| {
            serde::de::Error::custom(format!(
                "scope must be `global`, `project:<path>` or `session:<id>`, got {s:?}"
            ))
        })
    }
}

/// Where a memory came from: the session, turn, log position and model that
/// produced it. `session` is required; the rest are absent when unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_seq: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The kind of evidence a memory names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    ToolResult,
    File,
    UserMessage,
    Receipt,
    /// The evidence is another memory (whose supersession makes this one stale).
    Memory,
}

/// One evidence link. `digest` is the content hash when the evidence is a file
/// or an import receipt; absent when no digest was recorded (unknown).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub kind: EvidenceKind,
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

impl Evidence {
    pub fn new(kind: EvidenceKind, reference: impl Into<String>) -> Self {
        Self {
            kind,
            reference: reference.into(),
            digest: None,
        }
    }

    pub fn with_digest(mut self, digest: impl Into<String>) -> Self {
        self.digest = Some(digest.into());
        self
    }
}

/// One append-only memory (or skill) record. Field spelling is the design's
/// §3 shape; a new field is a schema revision, never a silent rewrite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryRecord {
    pub memory_id: String,
    pub kind: MemoryKind,
    pub scope: Scope,
    pub body: String,
    /// The immutable class, derived from the write path.
    pub class: MemoryClass,
    /// `operator` or `agent:<session>`.
    pub author: String,
    pub origin: Origin,
    pub evidence: Vec<Evidence>,
    pub created_wall: LabeledWall,
    /// The wall clock of the latest supersede in the chain.
    pub updated_wall: LabeledWall,
    /// The record this one replaces (chain, oldest → newest).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    pub status: MemoryStatus,
    /// `operator` when an operator promoted the record; `None` otherwise. A
    /// promotion never changes `class`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promoted_by: Option<String>,
    /// Required for any agent write or promotion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt_id: Option<String>,
    pub body_hash: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Skills carry the file path of the hash-verified baseline (T6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    /// Skills carry the content hash of the baseline (T6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

impl MemoryRecord {
    /// The provenance law: class + author + session + time, and a receipt when
    /// an agent wrote it. A record that fails this MUST NOT render.
    pub fn has_provenance(&self) -> bool {
        let author_ok = match self.class {
            MemoryClass::Human | MemoryClass::Imported => !self.author.is_empty(),
            MemoryClass::AgentAuthored | MemoryClass::AgentProposed => {
                agent_session(&self.author).is_some()
                    && self.receipt_id.as_deref().is_some_and(|r| !r.is_empty())
            }
        };
        author_ok
            && !self.origin.session.is_empty()
            && !self.created_wall.label.is_empty()
            && !self.body_hash.is_empty()
    }

    /// Validate before append, so a malformed record never reaches the store.
    pub fn validate(&self) -> Result<(), String> {
        if self.memory_id.is_empty() {
            return Err("memory_id is empty".into());
        }
        if self.origin.session.is_empty() {
            return Err("origin.session is required".into());
        }
        if self.created_wall.label.is_empty() {
            return Err("created_wall.label is required".into());
        }
        if body_hash(&self.body) != self.body_hash {
            return Err("body_hash does not hash the body".into());
        }
        if !is_content_hash(&self.body_hash) {
            return Err("body_hash is not a content hash".into());
        }
        match self.class {
            MemoryClass::AgentAuthored | MemoryClass::AgentProposed => {
                if agent_session(&self.author).is_none() {
                    return Err(format!(
                        "class {} requires an `agent:<session>` author",
                        self.class.as_str()
                    ));
                }
                if self.receipt_id.as_deref().unwrap_or("").is_empty() {
                    return Err("an agent record requires receipt_id".into());
                }
            }
            MemoryClass::Human => {
                if self.author != "operator" {
                    return Err("class human requires author `operator`".into());
                }
            }
            MemoryClass::Imported => {
                if self.receipt_id.as_deref().unwrap_or("").is_empty() {
                    return Err("an imported record requires its import receipt".into());
                }
            }
        }
        if self.kind.is_skill() {
            if self.file_path.as_deref().unwrap_or("").is_empty() {
                return Err("a skill record requires file_path".into());
            }
            match self.content_hash.as_deref() {
                Some(h) if is_content_hash(h) => {}
                _ => return Err("a skill record requires a content hash".into()),
            }
        }
        if self.promoted_by.is_some() && self.receipt_id.as_deref().unwrap_or("").is_empty() {
            return Err("a promotion requires receipt_id".into());
        }
        Ok(())
    }
}

/// The session id inside an `agent:<session>` author token, if present.
pub fn agent_session(author: &str) -> Option<&str> {
    author
        .strip_prefix("agent:")
        .filter(|session| !session.is_empty())
}

/// What a writer asks to add: no class, no origin, no author — those are
/// derived from the [`WritePath`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewMemory {
    pub kind: MemoryKind,
    pub scope: Scope,
    pub body: String,
    pub evidence: Vec<Evidence>,
    pub tags: Vec<String>,
    pub file_path: Option<String>,
    pub content_hash: Option<String>,
}

impl NewMemory {
    pub fn fact(scope: Scope, body: impl Into<String>) -> Self {
        Self {
            kind: MemoryKind::Fact,
            scope,
            body: body.into(),
            evidence: Vec::new(),
            tags: Vec::new(),
            file_path: None,
            content_hash: None,
        }
    }

    pub fn with_evidence(mut self, evidence: Vec<Evidence>) -> Self {
        self.evidence = evidence;
        self
    }

    pub fn with_tags(mut self, tags: Vec<String>) -> Self {
        self.tags = tags;
        self
    }
}

/// The write path. `class`, `author` and `origin` are a *function of this
/// value*; a caller cannot pass them. This is the structural version of "an
/// agent cannot claim human".
#[derive(Clone, Debug)]
pub enum WritePath {
    Operator {
        session: String,
        turn: Option<u64>,
        event_seq: Option<u64>,
        provider: Option<String>,
        model: Option<String>,
    },
    Agent {
        session: String,
        turn: Option<u64>,
        event_seq: Option<u64>,
        provider: Option<String>,
        model: Option<String>,
        receipt_id: String,
        /// A wider-scope proposal is `agent-proposed`; an own-scope author is
        /// `agent-authored`.
        proposed: bool,
    },
    Import {
        receipt_id: String,
        path: String,
        digest: String,
        version: String,
    },
}

impl WritePath {
    pub fn operator(session: impl Into<String>) -> Self {
        Self::Operator {
            session: session.into(),
            turn: None,
            event_seq: None,
            provider: None,
            model: None,
        }
    }

    pub fn agent(session: impl Into<String>, receipt_id: impl Into<String>) -> Self {
        Self::Agent {
            session: session.into(),
            turn: None,
            event_seq: None,
            provider: None,
            model: None,
            receipt_id: receipt_id.into(),
            proposed: false,
        }
    }

    pub fn proposed(mut self) -> Self {
        if let Self::Agent { proposed, .. } = &mut self {
            *proposed = true;
        }
        self
    }

    pub fn class(&self) -> MemoryClass {
        match self {
            Self::Operator { .. } => MemoryClass::Human,
            Self::Agent { proposed, .. } => {
                if *proposed {
                    MemoryClass::AgentProposed
                } else {
                    MemoryClass::AgentAuthored
                }
            }
            Self::Import { .. } => MemoryClass::Imported,
        }
    }

    pub fn author(&self) -> String {
        match self {
            Self::Operator { .. } => "operator".to_string(),
            Self::Agent { session, .. } => format!("agent:{session}"),
            Self::Import { .. } => "operator".to_string(),
        }
    }

    pub fn origin(&self) -> Origin {
        match self {
            Self::Operator {
                session,
                turn,
                event_seq,
                provider,
                model,
            }
            | Self::Agent {
                session,
                turn,
                event_seq,
                provider,
                model,
                ..
            } => Origin {
                session: session.clone(),
                turn: *turn,
                event_seq: *event_seq,
                provider: provider.clone(),
                model: model.clone(),
            },
            Self::Import {
                receipt_id,
                version,
                ..
            } => Origin {
                session: "import".to_string(),
                turn: None,
                event_seq: None,
                provider: Some("import".to_string()),
                model: Some(version.clone()),
            }
            .tap_receipt(receipt_id),
        }
    }

    pub fn receipt_id(&self) -> Option<String> {
        match self {
            Self::Operator { .. } => None,
            Self::Agent { receipt_id, .. } | Self::Import { receipt_id, .. } => {
                Some(receipt_id.clone())
            }
        }
    }

    /// Extra evidence the path itself proves (an import names its receipt).
    pub fn path_evidence(&self) -> Vec<Evidence> {
        match self {
            Self::Import {
                receipt_id,
                path,
                digest,
                version,
            } => vec![Evidence {
                kind: EvidenceKind::Receipt,
                reference: format!("{path}@{version} (receipt {receipt_id})"),
                digest: Some(digest.clone()),
            }],
            _ => Vec::new(),
        }
    }
}

impl Origin {
    /// Attach the import receipt id into the origin session (imports have no
    /// source session; the receipt is the origin).
    fn tap_receipt(mut self, receipt_id: &str) -> Self {
        if self.session == "import" && !receipt_id.is_empty() {
            self.session = format!("import:{receipt_id}");
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(ms: i64) -> LabeledWall {
        LabeledWall::from_system(ms)
    }

    fn operator_record() -> MemoryRecord {
        let path = WritePath::operator("ses_op");
        let body = "the build uses cargo";
        MemoryRecord {
            memory_id: new_memory_id(1, b"a"),
            kind: MemoryKind::Fact,
            scope: Scope::Project("/p".into()),
            body: body.to_string(),
            class: path.class(),
            author: path.author(),
            origin: path.origin(),
            evidence: vec![],
            created_wall: wall(1),
            updated_wall: wall(1),
            supersedes: None,
            status: MemoryStatus::Active,
            promoted_by: None,
            receipt_id: None,
            body_hash: body_hash(body),
            tags: vec![],
            file_path: None,
            content_hash: None,
        }
    }

    #[test]
    fn write_path_derives_an_immutable_class() {
        assert_eq!(WritePath::operator("s").class(), MemoryClass::Human);
        assert_eq!(
            WritePath::agent("s", "r").class(),
            MemoryClass::AgentAuthored
        );
        assert_eq!(
            WritePath::agent("s", "r").proposed().class(),
            MemoryClass::AgentProposed
        );
        let import = WritePath::Import {
            receipt_id: "rcpt_1".into(),
            path: "mem.md".into(),
            digest: content_hash(b"x"),
            version: "v1".into(),
        };
        assert_eq!(import.class(), MemoryClass::Imported);
        assert_eq!(import.author(), "operator");
    }

    #[test]
    fn class_is_not_a_writer_argument() {
        // `WritePath` is the only constructor of class/author/origin; the
        // record's `validate` refuses an inconsistent pair.
        let mut rec = operator_record();
        rec.class = MemoryClass::AgentAuthored;
        assert!(rec.validate().is_err(), "agent class needs an agent author");
        rec.author = "agent:ses_9".into();
        assert!(rec.validate().is_err(), "agent record needs a receipt");
        rec.receipt_id = Some("rcpt_1".into());
        rec.validate().expect("a receipted agent record");
    }

    #[test]
    fn body_hash_is_the_w02_revision_hash() {
        assert_eq!(
            body_hash(""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert!(is_content_hash(&body_hash("abc")));
        let mut rec = operator_record();
        rec.body = "tampered".into();
        assert!(rec.validate().is_err(), "a body hash mismatch is refused");
    }

    #[test]
    fn scope_round_trips_and_orders_by_width() {
        for scope in [
            Scope::Global,
            Scope::Project("/p".into()),
            Scope::Session("ses_1".into()),
        ] {
            let wire = scope.as_wire();
            assert_eq!(Scope::parse(&wire), Some(scope));
        }
        assert!(Scope::Global.is_wider_than(&Scope::Project("/p".into())));
        assert!(Scope::Project("/p".into()).is_wider_than(&Scope::Session("s".into())));
        assert_eq!(Scope::parse("bogus"), None);
    }

    #[test]
    fn skill_records_require_a_file_path_and_hash() {
        let path = WritePath::agent("s", "r");
        let body = "skill: run the tests";
        let mut rec = operator_record();
        rec.kind = MemoryKind::Skill;
        rec.body = body.into();
        rec.body_hash = body_hash(body);
        assert!(rec.validate().is_err(), "skill without a baseline");
        rec.file_path = Some("skills/run.md".into());
        assert!(rec.validate().is_err(), "skill without a content hash");
        rec.content_hash = Some(content_hash(body.as_bytes()));
        rec.validate().expect("a hash-verified skill baseline");
        let _ = path;
    }

    #[test]
    fn a_scope_round_trips_through_its_wire_spelling() {
        // `as_wire` is total over `Scope`, so `parse` MUST accept every spelling
        // it emits. The empty project path is the case that was unreadable: the
        // writer emitted `project:` and the reader refused it, so a line the
        // store could hold was a line it could not load.
        for scope in [
            Scope::Global,
            Scope::Project("/p".into()),
            Scope::Session("ses_1".into()),
            Scope::Project(String::new()),
            Scope::Session(String::new()),
        ] {
            let wire = scope.as_wire();
            assert_eq!(
                Scope::parse(&wire),
                Some(scope.clone()),
                "`{wire}` is a scope the writer emits"
            );
            let json = serde_json::to_string(&scope).expect("serialize scope");
            let back: Scope = serde_json::from_str(&json).expect("deserialize scope");
            assert_eq!(back, scope, "the scope survives a JSON round trip");
        }
        // The reader is widened to the writer's image and no further: a scope
        // with a prefix and a payload the writer cannot emit stays refused.
        for not_a_scope in [
            "",
            "bogus",
            "project",
            "session",
            "projectx:/p",
            ":",
            "project :",
        ] {
            assert_eq!(
                Scope::parse(not_a_scope),
                None,
                "`{not_a_scope}` is not a scope the writer emits"
            );
        }
        let mut rec = operator_record();
        rec.scope = Scope::Project(String::new());
        rec.validate()
            .expect("an empty project path is a scope the reader accepts");
        let line = serde_json::to_string(&rec).expect("serialize record");
        let back: MemoryRecord = serde_json::from_str(&line).expect("deserialize record");
        assert_eq!(back.scope, Scope::Project(String::new()));
    }

    /// The store's contract: a line it can write is a line it can load. The
    /// empty project path is the case that broke it, because `load` is
    /// fail-closed on one unparseable line.
    #[test]
    fn a_stored_empty_project_scope_loads_back() {
        let d = std::env::temp_dir().join(format!(
            "intent-scope-load-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&d).expect("dir");
        let store = crate::memory::store::MemoryStore::project(&d);
        let agent = WritePath::agent("ses_1", "rcpt_1");
        let written = store
            .add(
                &agent,
                NewMemory::fact(Scope::Project(String::new()), "the build uses cargo"),
                LabeledWall::from_system(1),
            )
            .expect("an empty project path is writable");
        let loaded = store.load().expect("the store loads every line it wrote");
        assert_eq!(loaded.len(), 1, "the record is not dropped");
        assert_eq!(loaded[0].memory_id, written.memory_id);
        assert_eq!(loaded[0].scope, Scope::Project(String::new()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn provenance_requires_receipt_for_agents() {
        let mut rec = operator_record();
        assert!(rec.has_provenance());
        rec.class = MemoryClass::AgentAuthored;
        rec.author = "agent:ses_1".into();
        assert!(!rec.has_provenance(), "agent record without a receipt");
        rec.receipt_id = Some("rcpt_1".into());
        assert!(rec.has_provenance());
        rec.origin.session.clear();
        assert!(!rec.has_provenance(), "session is required");
    }
}
