//! W20b T3 — build the ordered prompt projection the `prompt_block` rows are
//! emitted from: block identity, the frozen prefix hash (W05 semantics), the
//! ordered `request_hash`, and the pinned-tokenizer counts.
//!
//! Timestamps and other volatile markers never enter this projection: the ids
//! are content-addressed (`sha256(kind || 0x1f || canonical_bytes)`), so a
//! later tail append cannot move an earlier `prefix_hash(i)`
//! (`docs/DIAGNOSTICS.md` §2.5, the W24 marker control).
//!
//! The instructions block is content-addressed like every other, and carries
//! its provenance beside that identity: which file it came from, at which
//! scope, and the hash it was derived from
//! ([`InstructionsProvenance`]). The provenance is a label on the block, never
//! an input to the block id, so the same bytes give the same id at either
//! scope.

use std::path::PathBuf;

use telos_core::cache::{
    block_id as cache_block_id, frozen_prefix_hash, prefix_hash, BlockKind as CacheKind, ShapeBlock,
};
use telos_core::stats::prefix::{BlockKind, CacheStatus};
use serde_json::Value;

use crate::emission::tokenizer;
use crate::prompt::instructions::{InstructionScope, InstructionSource};
use crate::prompt::StablePrefix;
use crate::providers::WireMessage;

/// One projected block with its identity and pinned-tokenizer count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltBlock {
    pub kind: BlockKind,
    pub block_id: String,
    pub bytes: u64,
    /// The pinned-tokenizer count; absent when there is nothing to count.
    pub tokens: Option<u64>,
}

impl BuiltBlock {
    /// The tokenizer version tag, present exactly when a count exists.
    pub fn tokenizer_tag(&self) -> Option<String> {
        self.tokens.map(|_| tokenizer::version_tag())
    }
}

/// Where the instructions block came from. Present exactly when the caller
/// projected a discovered [`InstructionSource`] rather than loose bytes, so an
/// absent value means "the caller did not say", never "project/home".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstructionsProvenance {
    /// The instruction file that declared the imports, not an import.
    pub path: PathBuf,
    pub scope: InstructionScope,
    /// `sha256_hex` of the block's bytes, which is what the block id hashes.
    pub sha256: String,
}

/// The ordered projection of one request's prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projection {
    pub blocks: Vec<BuiltBlock>,
    /// The ordered block ids (the `request_hash` input).
    pub ids: Vec<String>,
    /// `prefix_hash(ids)` over every ordered block id.
    pub request_hash: String,
    /// The W05 frozen prefix hash: the tail-invariant hash over the stable-first
    /// blocks (`system`/`tools`/`instructions`/`memory`/`skill`/`summary`).
    /// A history/tool-result append leaves it bit-identical.
    pub frozen_prefix_hash: String,
    /// `prefix_hash(i)` for each block, in order.
    pub prefix_hashes: Vec<String>,
    /// The request total: the sum of the block counts, present only when every
    /// block was counted (a missing count makes it unknown, never zero).
    pub prompt_tokens: Option<u64>,
    /// The instructions block's provenance, beside its content-addressed id.
    pub instructions: Option<InstructionsProvenance>,
}

fn cache_kind(kind: BlockKind) -> Option<CacheKind> {
    Some(match kind {
        BlockKind::System => CacheKind::System,
        BlockKind::Tools => CacheKind::Tools,
        BlockKind::Instructions => CacheKind::Instructions,
        BlockKind::Memory => CacheKind::Memory,
        BlockKind::Skill => CacheKind::Skill,
        BlockKind::History => CacheKind::History,
        BlockKind::ToolResult => CacheKind::ToolResult,
        BlockKind::Summary => CacheKind::Summary,
        // `Other` is a read-side forward-compat arm; the emitter never projects it.
        BlockKind::Other => return None,
    })
}

fn canonical_bytes(value: &Value) -> Vec<u8> {
    telos_core::store::canonical_json(value).into_bytes()
}

/// Project one request: the frozen snapshot's `[system, tools]` head followed
/// by the conversation tail (`history` / `tool_result`), in wire order. A
/// leading `system` message is represented by the frozen system block and is
/// not duplicated.
pub fn project(stable: &StablePrefix, messages: &[WireMessage]) -> Projection {
    project_with_memory(stable, messages, None)
}

/// [`project`] with the live memory block inserted after the tool schemas (the
/// stable-first order), so a memory write changes the frozen prefix and is
/// priced through the existing `prompt_block`/cache-break path (W10 T3).
pub fn project_with_memory(
    stable: &StablePrefix,
    messages: &[WireMessage],
    memory: Option<&[u8]>,
) -> Projection {
    project_with_instructions_and_memory(stable, messages, None, memory)
}

/// [`project`] with the live instructions and memory blocks inserted after the tool
/// schemas (the stable-first order), so an instructions or memory write changes the
/// frozen prefix and is priced through the existing `prompt_block`/cache-break path
/// (W10 T3, W03b T6).
///
/// The instructions are loose bytes, so the projection records no provenance for
/// them; [`project_with_instruction_source`] is the entry point that carries it.
pub fn project_with_instructions_and_memory(
    stable: &StablePrefix,
    messages: &[WireMessage],
    instructions: Option<&[u8]>,
    memory: Option<&[u8]>,
) -> Projection {
    assemble(stable, messages, instructions, memory, None)
}

/// [`project_with_instructions_and_memory`] with the instructions taken from a
/// discovered [`InstructionSource`], so the projection names the file the block
/// came from and the scope it was found in beside the block id. The block id is
/// unchanged: it is a function of the bytes alone, and the bytes already carry
/// every resolved import.
pub fn project_with_instruction_source(
    stable: &StablePrefix,
    messages: &[WireMessage],
    source: Option<&InstructionSource>,
    memory: Option<&[u8]>,
) -> Projection {
    assemble(
        stable,
        messages,
        source.map(|s| s.bytes.as_slice()),
        memory,
        source.map(|s| InstructionsProvenance {
            path: s.path.clone(),
            scope: s.scope,
            sha256: s.sha256.clone(),
        }),
    )
}

/// The one projection path; `provenance` labels the instructions block and never
/// enters its identity.
fn assemble(
    stable: &StablePrefix,
    messages: &[WireMessage],
    instructions: Option<&[u8]>,
    memory: Option<&[u8]>,
    provenance: Option<InstructionsProvenance>,
) -> Projection {
    let mut blocks: Vec<BuiltBlock> = Vec::new();

    // The frozen head: system prompt + tool schemas (W05 `StablePrefix`).
    let system = stable.system_prompt();
    blocks.push(BuiltBlock {
        kind: BlockKind::System,
        block_id: stable.system_block_id().to_string(),
        bytes: system.len() as u64,
        tokens: tokenizer::count(system),
    });
    let tools_bytes = stable.tools_canonical_bytes();
    blocks.push(BuiltBlock {
        kind: BlockKind::Tools,
        block_id: stable.tools_block_id().to_string(),
        bytes: tools_bytes.len() as u64,
        tokens: tokenizer::count_bytes(tools_bytes),
    });

    // The instructions block (W03b T6): stable-first, content-addressed.
    if let Some(instructions) = instructions {
        blocks.push(BuiltBlock {
            kind: BlockKind::Instructions,
            block_id: cache_block_id(CacheKind::Instructions, instructions),
            bytes: instructions.len() as u64,
            tokens: tokenizer::count_bytes(instructions),
        });
    }

    // The live memory block (W10): stable-first, content-addressed.
    if let Some(memory) = memory {
        blocks.push(BuiltBlock {
            kind: BlockKind::Memory,
            block_id: cache_block_id(CacheKind::Memory, memory),
            bytes: memory.len() as u64,
            tokens: tokenizer::count_bytes(memory),
        });
    }

    // The append-only tail, in wire order.
    for message in messages {
        if message.role == "system" {
            continue;
        }
        let kind = if message.role == "tool" {
            BlockKind::ToolResult
        } else {
            BlockKind::History
        };
        let value = serde_json::to_value(message).unwrap_or(Value::Null);
        let canonical = canonical_bytes(&value);
        let id = cache_kind(kind)
            .map(|k| cache_block_id(k, &canonical))
            .unwrap_or_default();
        // Count the human-visible content; fall back to the canonical envelope
        // only when the message carried no text (e.g. a pure tool-call turn).
        let text = if message.content.is_empty() {
            String::from_utf8_lossy(&canonical).into_owned()
        } else {
            message.content.clone()
        };
        blocks.push(BuiltBlock {
            kind,
            block_id: id,
            bytes: canonical.len() as u64,
            tokens: tokenizer::count(&text),
        });
    }

    let ids: Vec<String> = blocks.iter().map(|b| b.block_id.clone()).collect();
    let prefix_hashes: Vec<String> = (0..ids.len()).map(|i| prefix_hash(&ids[..=i])).collect();
    let request_hash = prefix_hash(
        &blocks
            .iter()
            .map(|b| b.block_id.clone())
            .collect::<Vec<_>>(),
    );
    let shape_blocks: Vec<ShapeBlock> = blocks
        .iter()
        .filter_map(|b| {
            cache_kind(b.kind).map(|kind| ShapeBlock {
                kind,
                id: b.block_id.clone(),
            })
        })
        .collect();
    let prompt_tokens = if blocks.iter().all(|b| b.tokens.is_some()) {
        Some(blocks.iter().filter_map(|b| b.tokens).sum::<u64>())
    } else {
        None
    };
    Projection {
        blocks,
        ids,
        request_hash,
        frozen_prefix_hash: frozen_prefix_hash(&shape_blocks),
        prefix_hashes,
        prompt_tokens,
        instructions: provenance,
    }
}

impl Projection {
    /// The cache-stability shape of this projection, for deriving a break cause
    /// (`docs/DIAGNOSTICS.md` §2.5). `rewrite_version` is the compaction
    /// rewrite counter.
    pub fn shape(
        &self,
        model_hash: &str,
        context_digest: &str,
        rewrite_version: u64,
    ) -> telos_core::cache::PrefixShape {
        let blocks: Vec<ShapeBlock> = self
            .blocks
            .iter()
            .filter_map(|b| {
                cache_kind(b.kind).map(|kind| ShapeBlock {
                    kind,
                    id: b.block_id.clone(),
                })
            })
            .collect();
        telos_core::cache::PrefixShape::new(model_hash, context_digest, rewrite_version, blocks)
    }
}

/// Per-block cache status (`docs/DIAGNOSTICS.md` §2.5): first sight is a
/// `write`; a shared prefix block is `read` only when the provider reported
/// cache-read tokens for the response, otherwise `miss` (a break shows as a
/// `write`/`miss` where a `read` was expected); a new tail block is a `write`.
pub fn cache_statuses(
    ids: &[String],
    previous: &[String],
    provider_cache_read: bool,
) -> Vec<CacheStatus> {
    if previous.is_empty() {
        return vec![CacheStatus::Write; ids.len()];
    }
    let shared = telos_core::cache::shared_prefix_len(previous, ids);
    ids.iter()
        .enumerate()
        .map(|(i, _)| {
            if i < shared {
                if provider_cache_read {
                    CacheStatus::Read
                } else {
                    CacheStatus::Miss
                }
            } else {
                CacheStatus::Write
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ToolSpec, Toolset};

    fn spec(name: &str) -> ToolSpec {
        ToolSpec {
            name: name.into(),
            description: format!("{name} tool"),
            params: serde_json::json!({"type": "object"}),
            toolset: Toolset::Coding,
        }
    }

    fn msg(role: &str, content: &str) -> WireMessage {
        WireMessage {
            role: role.into(),
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: (role == "tool").then(|| "call_1".to_string()),
        }
    }

    #[test]
    fn projection_is_deterministic_and_ordered() {
        let stable = StablePrefix::new("sys", &[spec("read")]);
        let messages = vec![msg("system", "sys"), msg("user", "hi")];
        let a = project(&stable, &messages);
        let b = project(&stable, &messages);
        assert_eq!(a, b);
        assert_eq!(a.blocks.len(), 3, "system + tools + history");
        assert_eq!(a.blocks[0].kind, BlockKind::System);
        assert_eq!(a.blocks[1].kind, BlockKind::Tools);
        assert_eq!(a.blocks[2].kind, BlockKind::History);
        assert_eq!(a.prefix_hashes.len(), 3);
        assert_eq!(a.prefix_hashes[2], a.request_hash);
    }

    #[test]
    fn prompt_total_is_the_partition_sum_and_unknown_when_any_block_unknown() {
        let stable = StablePrefix::new("sys", &[spec("read")]);
        let p = project(&stable, &[msg("user", "hi")]);
        let sum: u64 = p.blocks.iter().filter_map(|b| b.tokens).sum();
        assert_eq!(p.prompt_tokens, Some(sum));
        assert!(sum > 0);
        // A block with no count makes the total unknown, never zero.
        let mut broken = p.clone();
        broken.blocks[0].tokens = None;
        let total: Option<u64> = if broken.blocks.iter().all(|b| b.tokens.is_some()) {
            Some(broken.blocks.iter().filter_map(|b| b.tokens).sum())
        } else {
            None
        };
        assert_eq!(total, None);
    }

    #[test]
    fn frozen_prefix_hash_is_tail_invariant_but_history_is_a_block() {
        let stable = StablePrefix::new("sys", &[spec("read")]);
        let head = project(&stable, &[msg("user", "hi")]);
        let grown = project(
            &stable,
            &[
                msg("user", "hi"),
                msg("assistant", "there"),
                msg("tool", "out"),
            ],
        );
        assert_eq!(
            head.frozen_prefix_hash, grown.frozen_prefix_hash,
            "a tail append MUST NOT enter the frozen prefix"
        );
        assert_ne!(
            head.request_hash, grown.request_hash,
            "the full ordered hash tracks the append-only tail"
        );
        // The already-sent per-index prefixes are immutable under the append.
        assert_eq!(head.prefix_hashes[0], grown.prefix_hashes[0]);
        assert_eq!(head.prefix_hashes[1], grown.prefix_hashes[1]);
    }

    #[test]
    fn cache_status_first_sight_is_write_then_read_or_miss() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let prev = ids(&["a", "b"]);
        let same = ids(&["a", "b", "c"]);
        assert_eq!(
            cache_statuses(&same, &prev, true),
            vec![CacheStatus::Read, CacheStatus::Read, CacheStatus::Write]
        );
        assert_eq!(
            cache_statuses(&same, &prev, false),
            vec![CacheStatus::Miss, CacheStatus::Miss, CacheStatus::Write]
        );
        assert_eq!(
            cache_statuses(&same, &[], false),
            vec![CacheStatus::Write; 3],
            "first sight is a write, not a fabricated read"
        );
    }
}
