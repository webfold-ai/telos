//! T1 — [`StablePrefix`]: the frozen runtime snapshot that owns the system
//! prompt and the tool schemas, plus the append-only assembly built on top of
//! it (`docs/ARCHITECTURE.md` §12).
//!
//! One snapshot is one [`CacheHash`]. Two snapshots are cache-interchangeable
//! iff their hashes match. The prefix is append-only: [`AppendOnlyLog`] only
//! ever pushes blocks, so `prefix_hash_at(i)` for an already-sent index never
//! changes when volatile state is appended after it.
//!
//! Tool order is the **registration order** and is significant: shuffling the
//! wire tool array changes the tools block id and therefore the prefix hash
//! (W05 control 1; W20's cache guard). Object-key order *inside* one schema is
//! canonicalized away ([`telos_core::store::canonical_bytes`] sorts keys), so
//! a map-order shuffle cannot leak into the hash.

use std::collections::HashSet;

use telos_core::cache::{block_id, prefix_hash, BlockKind, CacheHash, PrefixShape, ShapeBlock};
use telos_core::store::hash::sha256_hex;

use crate::tools::canonical_name;
use crate::types::ToolSpec;

/// One block of the assembled prompt. The id is content-addressed
/// (`block_id = sha256(kind || 0x1f || bytes)`); `tokens` is `None` when no
/// pinned tokenizer has counted the block (unknown ≠ zero,
/// `docs/DIAGNOSTICS.md` §0.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrefixBlock {
    kind: BlockKind,
    id: String,
    bytes: Vec<u8>,
    tokens: Option<u64>,
}

impl PrefixBlock {
    /// Build a block and compute its content-addressed id.
    pub fn new(kind: BlockKind, bytes: impl Into<Vec<u8>>) -> Self {
        let bytes = bytes.into();
        let id = block_id(kind, &bytes);
        Self {
            kind,
            id,
            bytes,
            tokens: None,
        }
    }

    /// Attach a pinned-tokenizer token count (never a fabricated zero).
    pub fn with_tokens(mut self, tokens: u64) -> Self {
        self.tokens = Some(tokens);
        self
    }

    pub fn kind(&self) -> BlockKind {
        self.kind
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn tokens(&self) -> Option<u64> {
        self.tokens
    }

    fn shape(&self) -> ShapeBlock {
        ShapeBlock {
            kind: self.kind,
            id: self.id.clone(),
        }
    }
}

/// The canonical wire bytes of a tool array: registry-only aliases are dropped
/// and duplicate names keep their first occurrence; the registration order is
/// preserved. `toolset` is not part of the wire schema, so it cannot leak a
/// mode into the cache hash.
pub fn canonical_tools_bytes(tools: &[ToolSpec]) -> Vec<u8> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut array = Vec::new();
    for spec in tools {
        // Alias names (`bash`) are registry-only and MUST NOT enter the wire
        // array (`docs/ARCHITECTURE.md` §12).
        if canonical_name(&spec.name) != spec.name {
            continue;
        }
        if !seen.insert(spec.name.as_str()) {
            continue;
        }
        array.push(serde_json::json!({
            "name": spec.name,
            "description": spec.description,
            "params": spec.params,
        }));
    }
    telos_core::store::canonical_bytes(&serde_json::Value::Array(array))
}

/// The snapshot hash of a model reference (`model_switch` cause input).
pub fn model_hash(model: &str) -> String {
    sha256_hex(format!("model\u{0}{model}").as_bytes())
}

/// The session-context digest. It deliberately excludes message counts,
/// timestamps and projection hashes (the `lineage_key` rule,
/// `docs/DIAGNOSTICS.md` §2.5).
pub fn context_digest(session: &str, parent: Option<&str>) -> String {
    let mut buf = String::from("context\u{0}");
    buf.push_str(session);
    buf.push('\u{0}');
    if let Some(parent) = parent {
        buf.push_str(parent);
    }
    sha256_hex(buf.as_bytes())
}

/// A record of a retained tool definition (T2): the mid-turn live registry
/// differed, but the already-sent definition was kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolRetention {
    pub retained_hash: String,
    pub live_hash: String,
    pub retained_tools: Vec<String>,
}

/// The frozen runtime snapshot (T1). Construct once per turn; the tool set is
/// bound at construction and retained for the turn's lifetime.
#[derive(Clone, Debug)]
pub struct StablePrefix {
    system: String,
    tools: Vec<ToolSpec>,
    system_id: String,
    tools_bytes: Vec<u8>,
    tools_id: String,
    cache_hash: CacheHash,
    retention_recorded: bool,
}

impl StablePrefix {
    /// Bind the system prompt and the live tool registry into one snapshot.
    pub fn new(system_prompt: impl Into<String>, tools: &[ToolSpec]) -> Self {
        let system = system_prompt.into();
        let tools_bytes = canonical_tools_bytes(tools);
        let system_id = block_id(BlockKind::System, system.as_bytes());
        let tools_id = block_id(BlockKind::Tools, &tools_bytes);
        let cache_hash = CacheHash::of_snapshot(&system_id, &tools_id);
        Self {
            system,
            tools: tools.to_vec(),
            system_id,
            tools_bytes,
            tools_id,
            cache_hash,
            retention_recorded: false,
        }
    }

    pub fn system_prompt(&self) -> &str {
        &self.system
    }

    /// The retained tool definitions, in the order sent for this turn.
    pub fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub fn cache_hash(&self) -> &CacheHash {
        &self.cache_hash
    }

    pub fn system_block_id(&self) -> &str {
        &self.system_id
    }

    pub fn tools_block_id(&self) -> &str {
        &self.tools_id
    }

    pub fn tools_canonical_bytes(&self) -> &[u8] {
        &self.tools_bytes
    }

    /// The two frozen blocks, in prefix order: `[system, tools]`.
    pub fn blocks(&self) -> Vec<PrefixBlock> {
        vec![
            PrefixBlock::new(BlockKind::System, self.system.clone()),
            PrefixBlock::new(BlockKind::Tools, self.tools_bytes.clone()),
        ]
    }

    /// Observe the live registry at the next step boundary. Returns the
    /// retention record the **first** time the live set differs from the bound
    /// one; the bound definitions stay in force either way (T2).
    pub fn observe_tools(&mut self, live: &[ToolSpec]) -> Option<ToolRetention> {
        let live_bytes = canonical_tools_bytes(live);
        let live_hash = block_id(BlockKind::Tools, &live_bytes);
        if live_hash == self.tools_id || self.retention_recorded {
            return None;
        }
        self.retention_recorded = true;
        Some(ToolRetention {
            retained_hash: self.tools_id.clone(),
            live_hash,
            retained_tools: self.tools.iter().map(|t| t.name.clone()).collect(),
        })
    }
}

/// The append-only prompt assembly (T1/T2). Volatile runtime state is pushed
/// after the frozen head and is never rewritten in place; per-section digests
/// are appended once (the stable-first envelope).
#[derive(Clone, Debug, Default)]
pub struct AppendOnlyLog {
    blocks: Vec<PrefixBlock>,
}

impl AppendOnlyLog {
    pub fn new() -> Self {
        Self { blocks: Vec::new() }
    }

    /// Seed the log with the frozen snapshot's blocks.
    pub fn from_stable(prefix: &StablePrefix) -> Self {
        Self {
            blocks: prefix.blocks(),
        }
    }

    pub fn blocks(&self) -> &[PrefixBlock] {
        &self.blocks
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Append one block; returns its id. There is deliberately no in-place
    /// mutation of an existing block.
    pub fn append(&mut self, block: PrefixBlock) -> &str {
        self.blocks.push(block);
        &self.blocks[self.blocks.len() - 1].id
    }

    /// The ordered block ids.
    pub fn ids(&self) -> Vec<String> {
        self.blocks.iter().map(|b| b.id.clone()).collect()
    }

    /// The full prefix hash over every block.
    pub fn prefix_hash(&self) -> String {
        prefix_hash(&self.ids())
    }

    /// `prefix_hash(i)` over `blocks[0..=i]`; `None` when `i` is out of range.
    /// Values for an index are immutable under later appends.
    pub fn prefix_hash_at(&self, i: usize) -> Option<String> {
        if i >= self.blocks.len() {
            return None;
        }
        Some(prefix_hash(&self.ids()[..=i]))
    }

    /// The shared prefix length with another assembly.
    pub fn shared_prefix_len_with(&self, other: &AppendOnlyLog) -> usize {
        telos_core::cache::shared_prefix_len(&self.ids(), &other.ids())
    }

    /// The request projection shape (T5) for this assembly. `model` is the
    /// provider/model reference; `context_digest` is
    /// [`context_digest`](crate::prompt::context_digest).
    pub fn shape(&self, model: &str, context_digest: &str, rewrite_version: u64) -> PrefixShape {
        PrefixShape::new(
            model_hash(model),
            context_digest,
            rewrite_version,
            self.blocks.iter().map(PrefixBlock::shape).collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Toolset;

    fn spec(name: &str, description: &str) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            description: description.into(),
            params: serde_json::json!({
                "type": "object",
                "properties": {"paths": {"type": "array"}},
                "required": ["paths"],
            }),
            toolset: Toolset::Coding,
        }
    }

    #[test]
    fn snapshot_hash_is_content_addressed_and_mode_free() {
        let mut a = spec("read", "Read files.");
        let b = spec("read", "Read files.");
        // `toolset` is not a wire field: changing it must not change the hash.
        a.toolset = Toolset::Companion;
        let ha = StablePrefix::new("sys", &[a]);
        let hb = StablePrefix::new("sys", &[b]);
        assert_eq!(ha.cache_hash(), hb.cache_hash());
        assert_eq!(ha.tools_block_id(), hb.tools_block_id());
    }

    #[test]
    fn registry_only_alias_is_not_in_the_wire_array() {
        let mut alias = spec("bash", "Alias of shell.");
        alias.params = serde_json::json!({"type": "object"});
        let with_alias = StablePrefix::new("sys", &[spec("read", "Read."), alias]);
        let without = StablePrefix::new("sys", &[spec("read", "Read.")]);
        assert_eq!(
            with_alias.tools_block_id(),
            without.tools_block_id(),
            "registry-only aliases MUST NOT enter the wire array"
        );
    }

    #[test]
    fn identical_inputs_rebuild_identical_bytes_and_hash() {
        let tools = vec![spec("read", "Read."), spec("write", "Write.")];
        let a = StablePrefix::new("you are intent", &tools);
        let b = StablePrefix::new("you are intent", &tools);
        assert_eq!(a.cache_hash(), b.cache_hash());
        assert_eq!(a.blocks(), b.blocks());
        assert_eq!(
            a.blocks()
                .iter()
                .map(|b| b.bytes().to_vec())
                .collect::<Vec<_>>(),
            b.blocks()
                .iter()
                .map(|b| b.bytes().to_vec())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn prefix_hash_at_is_immutable_under_tail_appends() {
        let mut log = AppendOnlyLog::from_stable(&StablePrefix::new("sys", &[spec("read", "R")]));
        let before = log.prefix_hash_at(1).expect("tools block exists");
        log.append(PrefixBlock::new(BlockKind::Instructions, b"AGENTS.md"));
        log.append(PrefixBlock::new(BlockKind::History, b"turn:0"));
        assert_eq!(
            log.prefix_hash_at(1),
            Some(before),
            "appending markers MUST NOT change an already-sent prefix hash"
        );
        assert_eq!(log.len(), 4);
    }

    /// T2: a mid-turn tool-set change is retained, not re-sent; the first
    /// observation records the retention and later ones are idempotent.
    #[test]
    fn tool_change_is_retained_and_recorded_once() {
        let bound = vec![spec("read", "Read.")];
        let mut prefix = StablePrefix::new("sys", &bound);
        assert!(
            prefix.observe_tools(&bound).is_none(),
            "no change, no event"
        );
        let changed = vec![spec("read", "Read."), spec("write", "Write.")];
        let record = prefix
            .observe_tools(&changed)
            .expect("first change records");
        assert_eq!(record.retained_tools, vec!["read".to_string()]);
        assert_ne!(record.retained_hash, record.live_hash);
        assert_eq!(prefix.tools().len(), 1, "the retained set stays bound");
        assert!(
            prefix.observe_tools(&changed).is_none(),
            "retention is recorded once per turn"
        );
    }

    #[test]
    fn shape_carries_named_cause_inputs() {
        let mut log = AppendOnlyLog::from_stable(&StablePrefix::new("sys", &[spec("read", "R")]));
        log.append(PrefixBlock::new(BlockKind::Instructions, b"AGENTS.md"));
        let shape = log.shape("deepseek/deepseek-chat", &context_digest("s", None), 0);
        assert_eq!(shape.blocks.len(), 3);
        assert_eq!(shape.system_hash, log.blocks()[0].id());
        assert_eq!(shape.tools_hash, log.blocks()[1].id());
        assert_eq!(
            shape.instructions_hash.as_deref(),
            Some(log.blocks()[2].id())
        );
        assert_eq!(shape.prefix_hash, log.prefix_hash());
        assert!(!shape.compacted);
    }
}
