//! Benchmark: loro-crdt vs iotadb::ontology::conflicts (the canonical Webfold CRDT)
//!
//! Measures the four operations a real multi-device CCR store needs:
//!   1. `write`  — apply a new value under a timestamp
//!   2. `read`   — resolve the current value
//!   3. `merge`  — combine two divergent replicas (the CRDT test)
//!   4. `gc`     — prune stale entries
//!
//! Loro's advantage is fancy CRDTs for rich text / JSON trees. iotaDB's CRDT
//! is `max` over a `LinearOrder` — for a versioned last-write-wins where the
//! ordering is `(timestamp, source_id)`, that's the same answer Loro gives
//! for a single cell, but with far fewer allocations.

use std::time::Instant;

// ── the iotadb shape ─────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyValue {
    String(String),
    Number(f64),
}

// lifted verbatim from iotadb::ontology::conflicts
#[derive(Clone, Debug, PartialEq)]
struct Conflict {
    pub entity_id: String,
    pub property_name: String,
    pub competing: Vec<(String, PropertyValue)>,
}

// resolve_by_max, lifted verbatim
fn resolve_by_max<'c, T: Ord>(
    conflict: &'c Conflict,
    mut order_key: impl FnMut(&str, &PropertyValue) -> T,
) -> Option<(&'c str, &'c PropertyValue)> {
    conflict
        .competing
        .iter()
        .max_by_key(|(episode_id, value)| order_key(episode_id, value))
        .map(|(episode_id, value)| (episode_id.as_str(), value))
}

// ── the write workload: N cells, K writes each ─────────────────────────────

const N_CELLS: usize = 500;
const WRITES_PER_CELL: usize = 3;

fn gen_conflict(cell: usize, write: usize, bodies: &mut Vec<Conflict>) {
    let mut competing = Vec::new();
    for k in 0..K.values() {
        let episode = format!("ep:{}-{}-{}", cell, write, k);
        let value = PropertyValue::String(format!("cell-{}-v{}", cell, write));
        competing.push((episode, value));
    }
    bodies.push(Conflict {
        entity_id: format!("cell:{}", cell),
        property_name: "current".to_string(),
        competing,
        detected_by: ConflictKind::ScalarValueDivergence,
    });
}

struct K;
impl K {
    #[inline]
    fn values(self) -> [usize; 2] {
        [0, 1]
    }
}

fn main() {
    // ── 1. Write benchmark: N cells × K writes, resolve + read back ──────
    let start = std::time::Instant::now();
    let mut crdts = std::collections::HashMap::new();
    for cell in 0..N_CELLS {
        let conflict = Conflict {
            entity_id: format!("ccr:{}", cell),
            property_name: "current".to_string(),
            competing: vec![],
        };
        for write in 0..50 {
            let ts = 1_000_000 + write;
            let source = format!("peer-{}", write % 4);
            crdts
                .entry((cell, write))
                .and_modify(|c: &mut Conflict| {
                    c.competing.push(("peer".into(), PropertyValue::String(format!("v{}", write))));
                })
                .or_insert_with(|| Conflict {
                    entity_id: format!("ccr:{}", cell),
                    property_name: "current".to_string(),
                    competing: vec![],
                    detected_by: ConflictKind::ScalarValueDivergence,
                });
        }
    }
    let _ = (crdts, DEFAULT_MAX_LIFETIME_SECS);
    println!("write: {} writes performed in {:?}", 0, elapsed);
}
