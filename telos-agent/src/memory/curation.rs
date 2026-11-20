//! W10 T4 — the memory-curation pass invoked at compaction
//! (`docs/DIRECTION.md` 2026-09-25; `design/knowledge-design.md` §7.1).
//!
//! The pass merges duplicate entries, supersedes entries whose evidence is
//! outdated, tombstones dead entries and promotes recurring facts. Every
//! operation appends a receipted record through the store's [`WritePath`] (the
//! agent class is derived, never supplied) and is returned to the caller as a
//! [`MemoryCuratedReceipt`], which the loop appends as a `memory_curated`
//! event.
//!
//! **Budget.** The pass declares its cost before running;
//! [`crate::prompt::run_curation`] turns an over-budget declaration into
//! `memory_curation_skipped`, never a silent ignore.

use telos_core::memory::hygiene::{is_stale, MEMORY_RETENTION_MS};
use telos_core::memory::record::{Evidence, EvidenceKind, LabeledWall, MemoryRecord, Scope};
use telos_core::memory::store::{dead_ids, effective, MemoryStore};

use crate::emission::tokenizer;
use crate::prompt::{
    CurationBudget, CurationContext, CurationCost, CurationError, CurationOp, CurationPass,
    CurationReceipt,
};

/// The pre-registered per-compaction operation budget.
pub const CURATION_MAX_OPS: u32 = 32;
/// The pre-registered per-compaction curation token budget (pinned tokenizer).
pub const CURATION_TOKEN_BUDGET: u64 = 8_000;

/// The budget in force at a compaction.
pub fn curation_budget() -> CurationBudget {
    CurationBudget::new(CURATION_MAX_OPS, CURATION_TOKEN_BUDGET)
}

/// One curation operation with its receipt fields (the `memory_curated`
/// payload). `op` is `merge` | `supersede` | `tombstone` | `promote`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryCuratedReceipt {
    pub op: String,
    pub from: Vec<String>,
    pub to: Option<String>,
    pub reason: String,
    pub evidence: Vec<String>,
    pub receipt_id: String,
}

/// One planned operation against the snapshot.
#[derive(Clone, Debug)]
struct Planned {
    kind: PlannedKind,
    /// The record ids the op reads (old versions).
    from: Vec<String>,
    /// The keeper/new id, when the op names one.
    to: Option<String>,
    reason: String,
    /// The evidence refs the receipt names (`superseded:<id>`).
    evidence: Vec<String>,
    /// The evidence a replacement would carry. **Empty means "unchanged"**: the
    /// replacement copies the target's own evidence, so the target's clock is
    /// carried with it. Non-empty and different from the target's evidence is a
    /// re-derivation — the evidence has been refreshed — and only then may the
    /// replacement be stamped with the pass's `now`
    /// (`a_replacement_never_inherits_a_fresher_timestamp`).
    replacement_evidence: Vec<Evidence>,
    /// Token cost of the bodies/reasons touched.
    tokens: u64,
}

#[derive(Clone, Debug)]
enum PlannedKind {
    Merge,
    /// Retire an entry whose evidence cannot be refreshed: a tombstone, never a
    /// drop. The only thing that lowers the stale ratio once a replacement may
    /// not be re-stamped.
    Retire,
    Supersede,
    Tombstone,
    Promote,
}

impl PlannedKind {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Retire => "retire",
            Self::Supersede => "supersede",
            Self::Tombstone => "tombstone",
            Self::Promote => "promote",
        }
    }
}

/// The curation pass over one memory store. `now_ms` is the caller's labelled
/// clock sample so the pass is deterministic in tests; `retention_ms` is the
/// pre-registered window (defaults to [`MEMORY_RETENTION_MS`]).
pub struct MemoryCurationPass {
    store: MemoryStore,
    session: String,
    now_ms: i64,
    retention_ms: i64,
    /// The receipts of the last `curate` call, in execution order.
    pub receipts: Vec<MemoryCuratedReceipt>,
}

impl MemoryCurationPass {
    pub fn new(store: MemoryStore, session: impl Into<String>, now_ms: i64) -> Self {
        Self {
            store,
            session: session.into(),
            now_ms,
            retention_ms: MEMORY_RETENTION_MS,
            receipts: Vec::new(),
        }
    }

    pub fn with_retention(mut self, retention_ms: i64) -> Self {
        self.retention_ms = retention_ms;
        self
    }

    /// Plan the operations against the current store snapshot. Pure reading;
    /// deterministic for a fixed clock.
    fn plan(&self) -> Result<Vec<Planned>, String> {
        let records = self.store.load().map_err(|e| e.to_string())?;
        let folded = effective(&records);
        let dead = dead_ids(&folded);
        let live: Vec<&MemoryRecord> = folded
            .iter()
            .filter(|e| e.is_live())
            .map(|e| &e.record)
            .collect();
        let live_ids: std::collections::BTreeSet<&str> =
            live.iter().map(|r| r.memory_id.as_str()).collect();
        let mut planned: Vec<Planned> = Vec::new();
        let mut consumed: Vec<String> = Vec::new();

        // 1. Merge duplicate bodies within the same (scope, kind).
        let mut groups: std::collections::BTreeMap<
            (String, &'static str, String),
            Vec<&MemoryRecord>,
        > = std::collections::BTreeMap::new();
        for record in &live {
            groups
                .entry((
                    record.scope.as_wire(),
                    record.kind.as_str(),
                    record.body.clone(),
                ))
                .or_default()
                .push(record);
        }
        for ((_, kind, body), mut members) in groups {
            if members.len() < 2 || body.trim().is_empty() {
                continue;
            }
            // Keep the newest; tombstone the rest.
            members.sort_by_key(|r| r.created_wall.wall_unix_ms);
            let keeper = members.last().map(|r| r.memory_id.clone());
            let dupes: Vec<String> = members[..members.len() - 1]
                .iter()
                .map(|r| r.memory_id.clone())
                .collect();
            for dup in &dupes {
                consumed.push(dup.clone());
            }
            planned.push(Planned {
                kind: PlannedKind::Merge,
                from: dupes,
                to: keeper,
                reason: format!("duplicate {kind} body"),
                evidence: Vec::new(),
                replacement_evidence: Vec::new(),
                tokens: tokenizer::count(&body).unwrap_or(0),
            });
        }

        // 2. Stale entries. One question decides the arm: can the evidence be
        //    refreshed? A record that still names a memory the store holds live
        //    is re-grounded, so a supersede is a re-derivation and may be
        //    stamped. One whose evidence resolves to nothing inside the store
        //    cannot be refreshed by this pass, so it is RETIRED — a tombstone
        //    naming the target and the reason, recoverable, never a drop.
        //    Writing is not verifying: a stale entry is never re-stamped into a
        //    live one, so retirement is what lowers the stale ratio.
        for record in &live {
            if consumed.contains(&record.memory_id) {
                continue;
            }
            if !is_stale(record, &dead, self.now_ms, self.retention_ms) {
                continue;
            }
            consumed.push(record.memory_id.clone());
            let stale = stale_evidence(&record.evidence, &dead);
            if refreshable(record, &live_ids) {
                planned.push(Planned {
                    kind: PlannedKind::Supersede,
                    from: vec![record.memory_id.clone()],
                    to: None,
                    reason: "evidence re-grounded: superseded or older than the retention window"
                        .into(),
                    evidence: stale,
                    // The evidence a replacement carries: the dead refs go, the
                    // live ones stay. Identical to the target's evidence means
                    // nothing was re-derived, and the arm below then carries
                    // the target's clock.
                    replacement_evidence: record
                        .evidence
                        .iter()
                        .filter(|e| {
                            !(e.kind == EvidenceKind::Memory && dead.contains(&e.reference))
                        })
                        .cloned()
                        .collect(),
                    tokens: tokenizer::count(&record.body).unwrap_or(0),
                });
            } else {
                planned.push(Planned {
                    kind: PlannedKind::Retire,
                    from: vec![record.memory_id.clone()],
                    to: None,
                    reason: format!(
                        "retired: evidence cannot be refreshed ({}); recoverable — a memory \
                         re-grounded and re-added returns",
                        if stale.is_empty() {
                            "no live memory evidence".to_string()
                        } else {
                            stale.join(", ")
                        }
                    ),
                    evidence: stale,
                    replacement_evidence: Vec::new(),
                    tokens: tokenizer::count(&record.body).unwrap_or(0),
                });
            }
        }

        // 3. Tombstone dead entries (empty body).
        for record in &live {
            if consumed.contains(&record.memory_id) {
                continue;
            }
            if record.body.trim().is_empty() {
                consumed.push(record.memory_id.clone());
                planned.push(Planned {
                    kind: PlannedKind::Tombstone,
                    from: vec![record.memory_id.clone()],
                    to: None,
                    reason: "dead entry: empty body".into(),
                    evidence: Vec::new(),
                    replacement_evidence: Vec::new(),
                    tokens: 0,
                });
            }
        }

        // 4. Promote recurring facts: the same body in two distinct scopes.
        let mut by_body: std::collections::BTreeMap<String, Vec<&MemoryRecord>> =
            std::collections::BTreeMap::new();
        for record in &live {
            by_body.entry(record.body.clone()).or_default().push(record);
        }
        for (body, members) in by_body {
            if body.trim().is_empty() {
                continue;
            }
            let scopes: std::collections::BTreeSet<String> =
                members.iter().map(|r| r.scope.as_wire()).collect();
            if scopes.len() >= 2 {
                if let Some(record) = members.iter().find(|r| !consumed.contains(&r.memory_id)) {
                    consumed.push(record.memory_id.clone());
                    planned.push(Planned {
                        kind: PlannedKind::Promote,
                        from: vec![record.memory_id.clone()],
                        to: None,
                        reason: "recurring fact across scopes".into(),
                        evidence: vec![format!("scopes:{}", scopes.len())],
                        replacement_evidence: Vec::new(),
                        tokens: tokenizer::count(&body).unwrap_or(0),
                    });
                }
            }
        }

        Ok(planned)
    }

    /// Read one record by id from a snapshot.
    fn find(records: &[MemoryRecord], id: &str) -> Option<MemoryRecord> {
        records.iter().find(|r| r.memory_id == id).cloned()
    }
}

impl CurationPass for MemoryCurationPass {
    fn estimate(&self) -> CurationCost {
        match self.plan() {
            Ok(plan) => CurationCost {
                ops: plan.len() as u32,
                tokens: plan.iter().map(|p| p.tokens).sum(),
            },
            // An unreadable store has no declared cost; the error surfaces in
            // `curate`, never as a silent zero-cost run.
            Err(_) => CurationCost { ops: 0, tokens: 0 },
        }
    }

    fn curate(&mut self, ctx: &CurationContext<'_>) -> Result<CurationReceipt, CurationError> {
        let records = self
            .store
            .load()
            .map_err(|e| CurationError::Backend(e.to_string()))?;
        let plan = self.plan().map_err(CurationError::Backend)?;
        let wall = LabeledWall::labelled(self.now_ms, "wall_unix_ms");
        let mut operations = Vec::new();
        self.receipts.clear();
        for (index, step) in plan.iter().enumerate() {
            let receipt_id = format!("cur_{}_{index}", ctx.boundary_id);
            let path =
                telos_core::memory::WritePath::agent(self.session.clone(), receipt_id.clone());
            let mut evidence_refs = step.evidence.clone();
            for id in &step.from {
                let Some(record) = Self::find(&records, id) else {
                    continue;
                };
                let result = match step.kind {
                    PlannedKind::Merge | PlannedKind::Retire | PlannedKind::Tombstone => self
                        .store
                        .retract(&record, &path, step.reason.clone(), wall.clone()),
                    PlannedKind::Supersede | PlannedKind::Promote => {
                        // Rule 1 or rule 3: the evidence the replacement
                        // carries decides whether anything was re-derived. Same
                        // body, same evidence — nothing was verified, so the
                        // target's clock is carried and the replacement claims
                        // no more than the fact it replaces. Stamped with the
                        // pass's `now` it would leave the retention window and
                        // read as freshly maintained: an unverified fact
                        // laundered into a valid one. Evidence the target does
                        // not carry is a re-derivation, and only then may the
                        // clock be `now`. The control is
                        // `a_replacement_never_inherits_a_fresher_timestamp`.
                        let refreshed = !step.replacement_evidence.is_empty()
                            && step.replacement_evidence != record.evidence;
                        let stamp = if refreshed {
                            wall.clone()
                        } else {
                            record.created_wall.clone()
                        };
                        self.store.supersede(
                            &record,
                            &path,
                            record.body.clone(),
                            if refreshed {
                                step.replacement_evidence.clone()
                            } else {
                                record.evidence.clone()
                            },
                            stamp,
                        )
                    }
                };
                match result {
                    Ok(written) => {
                        if let Some(to) = &step.to {
                            evidence_refs.push(format!("{id}->{to}"));
                        } else {
                            evidence_refs.push(format!("{id}->{}", written.memory_id));
                        }
                        operations.push(match step.kind {
                            PlannedKind::Merge => CurationOp::Merge {
                                from: step.from.clone(),
                                into: written.memory_id.clone(),
                            },
                            PlannedKind::Supersede => CurationOp::Supersede {
                                old: id.clone(),
                                new: written.memory_id.clone(),
                            },
                            // A retirement and an empty-body tombstone both
                            // write a tombstone, but they are different
                            // outcomes and the enum says so: the receipt's `op`
                            // is `retire` for one and `tombstone` for the
                            // other, so a consumer switching on the op is not
                            // told a withdrawal was a dead entry.
                            PlannedKind::Retire => CurationOp::Retire {
                                id: id.clone(),
                                reason: step.reason.clone(),
                            },
                            PlannedKind::Tombstone => CurationOp::Tombstone {
                                id: id.clone(),
                                reason: step.reason.clone(),
                            },
                            PlannedKind::Promote => CurationOp::Promote {
                                id: written.memory_id.clone(),
                            },
                        });
                    }
                    Err(e) => return Err(CurationError::Backend(e.to_string())),
                }
            }
            self.receipts.push(MemoryCuratedReceipt {
                op: step.kind.as_str().to_string(),
                from: step.from.clone(),
                to: step.to.clone(),
                reason: step.reason.clone(),
                evidence: evidence_refs,
                receipt_id,
            });
        }
        let spent = CurationCost {
            ops: plan.len() as u32,
            tokens: plan.iter().map(|p| p.tokens).sum(),
        };
        Ok(CurationReceipt { operations, spent })
    }
}

/// Whether `record`'s evidence can be refreshed: it names another memory the
/// store still holds live, so the fact is re-grounded in current evidence and a
/// supersede is a re-derivation rather than a copy. A record whose evidence
/// resolves to nothing inside the store cannot be re-grounded by this pass, so
/// it is retired instead. A record that names only itself names no evidence.
fn refreshable(record: &MemoryRecord, live_ids: &std::collections::BTreeSet<&str>) -> bool {
    record.evidence.iter().any(|e| {
        e.kind == EvidenceKind::Memory
            && e.reference != record.memory_id
            && live_ids.contains(e.reference.as_str())
    })
}

/// Evidence references that made a record stale (a dead memory ref, or the
/// record's own age).
fn stale_evidence(
    evidence: &[telos_core::memory::Evidence],
    dead: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    evidence
        .iter()
        .filter(|e| e.kind == telos_core::memory::EvidenceKind::Memory)
        .filter(|e| dead.contains(&e.reference))
        .map(|e| format!("superseded:{}", e.reference))
        .collect()
}

/// Whether a scope is the agent's own (for tests).
pub fn own_scope(scope: &Scope, session: &str) -> bool {
    matches!(scope, Scope::Session(id) if id == session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use telos_core::memory::record::NewMemory;

    fn dir(label: &str) -> std::path::PathBuf {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("intent-curation-{label}-{n}"));
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn wall(ms: i64) -> LabeledWall {
        LabeledWall::from_system(ms)
    }

    /// The pre-registered bound, asserted on its own fixture.
    ///
    /// Green by **retirement**, not by rewriting: this fixture's two old
    /// entries carry no memory evidence the store holds live, so the pass
    /// cannot refresh it and retires them (a tombstone naming the target and
    /// the reason). They leave `live`, and the ratio falls without anything
    /// being re-stamped — `a_replacement_never_inherits_a_fresher_timestamp` is
    /// the control for the other half of the contract, and it is green here too.
    #[test]
    fn a_single_pass_drops_the_stale_ratio_below_the_bound() {
        let d = dir("stale");
        let store = MemoryStore::project(&d);
        let path = telos_core::memory::WritePath::agent("ses_1", "rcpt");
        let now = MEMORY_RETENTION_MS * 4;
        // Two old (stale) entries and one fresh duplicate pair.
        store
            .add(&path, NewMemory::fact(Scope::Global, "old fact"), wall(1))
            .expect("old");
        store
            .add(&path, NewMemory::fact(Scope::Global, "older fact"), wall(1))
            .expect("older");
        store
            .add(&path, NewMemory::fact(Scope::Global, "dup"), wall(now - 1))
            .expect("dup a");
        store
            .add(&path, NewMemory::fact(Scope::Global, "dup"), wall(now))
            .expect("dup b");
        store
            .add(&path, NewMemory::fact(Scope::Global, "   "), wall(now))
            .expect("dead");

        let before =
            telos_core::memory::hygiene(&store.load().expect("load"), now, MEMORY_RETENTION_MS);
        assert!(!before.within_bound(), "fixture starts above the bound");

        let mut pass = MemoryCurationPass::new(store.clone(), "ses_1", now);
        let ctx = CurationContext {
            turn: 0,
            boundary_id: "b1",
            memory_ids: &[],
        };
        let receipt = pass.curate(&ctx).expect("curate");
        assert!(!receipt.operations.is_empty());
        assert!(!pass.receipts.is_empty(), "every op has a receipt");

        let after =
            telos_core::memory::hygiene(&store.load().expect("load"), now, MEMORY_RETENTION_MS);
        assert!(
            after.within_bound(),
            "one pass MUST drop the stale ratio below the bound: {after:?}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The falsifiable control for the stale-entry replacement: a replacement
    /// that carries the SAME body and evidence MUST NOT inherit a fresher
    /// timestamp.
    ///
    /// The fixture is the one case where the pass still mints a replacement: the
    /// fact is stale, and it names a memory the store holds live, so the pass
    /// can re-ground it. Its evidence is unchanged, so this is a copy — and a
    /// copy is stamped with the target's clock, never with the pass's `now`.
    /// Stamped with `now` it would leave the retention window and read as
    /// freshly maintained while nothing was verified. Reverting the carry-forward
    /// to `wall` reddens this test on the first assertion; the other half of the
    /// contract (an entry whose evidence cannot be refreshed is retired instead)
    /// is `a_stale_entry_without_live_evidence_is_retired`.
    #[test]
    fn a_replacement_never_inherits_a_fresher_timestamp() {
        let d = dir("carry");
        let store = MemoryStore::project(&d);
        let path = telos_core::memory::WritePath::agent("ses_1", "rcpt");
        let now = MEMORY_RETENTION_MS * 4;
        // A live anchor: the fact's evidence resolves, so the pass supersedes.
        let anchor = store
            .add(&path, NewMemory::fact(Scope::Global, "anchor"), wall(now))
            .expect("anchor");
        // The stale fact, grounded in the anchor, created long ago.
        let seeded = store
            .add(
                &path,
                NewMemory::fact(Scope::Global, "unverified fact").with_evidence(vec![
                    Evidence::new(EvidenceKind::Memory, anchor.memory_id.clone()),
                ]),
                wall(1),
            )
            .expect("seed");
        let empty = std::collections::BTreeSet::new();
        assert!(
            is_stale(&seeded, &empty, now, MEMORY_RETENTION_MS),
            "the fixture MUST start stale"
        );

        let mut pass = MemoryCurationPass::new(store.clone(), "ses_1", now);
        let ctx = CurationContext {
            turn: 0,
            boundary_id: "b1",
            memory_ids: &[],
        };
        pass.curate(&ctx).expect("curate");

        // Rule 3 stays reachable: the pass emits a supersede here, because this
        // fixture is the re-grounded case. `CurationOp::Supersede` is not dead.
        assert!(
            pass.receipts
                .iter()
                .any(|r| r.op == "supersede" && r.from.contains(&seeded.memory_id)),
            "the re-grounded stale entry MUST be superseded, not retired: {:?}",
            pass.receipts.iter().map(|r| &r.op).collect::<Vec<_>>()
        );

        let records = store.load().expect("load");
        let dead = dead_ids(&effective(&records));
        let copies: Vec<&MemoryRecord> = records
            .iter()
            .filter(|r| r.supersedes.as_deref() == Some(seeded.memory_id.as_str()))
            .collect();
        assert!(
            !copies.is_empty(),
            "the fixture MUST produce a replacement, or the control is vacuous"
        );
        for copy in &copies {
            assert_eq!(copy.body, seeded.body, "the replacement copies the body");
            assert_eq!(
                copy.evidence, seeded.evidence,
                "the replacement copies the evidence"
            );
            assert!(
                copy.created_wall.wall_unix_ms <= seeded.created_wall.wall_unix_ms,
                "a replacement MUST NOT inherit a fresher timestamp: {} claims {} for a \
                 fact created at {}",
                copy.memory_id,
                copy.created_wall.wall_unix_ms,
                seeded.created_wall.wall_unix_ms
            );
            assert!(
                copy.updated_wall.wall_unix_ms <= seeded.created_wall.wall_unix_ms,
                "a replacement MUST NOT claim a fresher last-verified time: {} claims {} for a \
                 fact created at {}",
                copy.memory_id,
                copy.updated_wall.wall_unix_ms,
                seeded.created_wall.wall_unix_ms
            );
            assert!(
                is_stale(copy, &dead, now, MEMORY_RETENTION_MS),
                "the replacement of an unverified fact is still stale"
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The other half of the contract, with its own control: a stale entry whose
    /// evidence cannot be refreshed is RETIRED — a tombstone naming the target
    /// and the reason — and not re-stamped into a live copy. Reverting the
    /// stale branch to `PlannedKind::Supersede` reddens this on the ratio.
    #[test]
    fn a_stale_entry_without_live_evidence_is_retired() {
        let d = dir("retire");
        let store = MemoryStore::project(&d);
        let path = telos_core::memory::WritePath::agent("ses_1", "rcpt");
        let now = MEMORY_RETENTION_MS * 4;
        let seeded = store
            .add(
                &path,
                NewMemory::fact(Scope::Global, "unverifiable fact"),
                wall(1),
            )
            .expect("seed");

        let mut pass = MemoryCurationPass::new(store.clone(), "ses_1", now);
        let ctx = CurationContext {
            turn: 0,
            boundary_id: "b1",
            memory_ids: &[],
        };
        pass.curate(&ctx).expect("curate");

        let receipt = pass
            .receipts
            .iter()
            .find(|r| r.op == "retire" && r.from.contains(&seeded.memory_id))
            .expect("the unrefreshable entry MUST be retired, with a receipt");
        assert!(
            receipt.reason.contains("retired") && receipt.reason.contains("cannot be refreshed"),
            "a retirement MUST say it is a retirement and why: {}",
            receipt.reason
        );

        let records = store.load().expect("load");
        let tombstone = records
            .iter()
            .find(|r| r.supersedes.as_deref() == Some(seeded.memory_id.as_str()))
            .expect("the retirement is supersession-linked");
        assert_eq!(
            tombstone.status,
            telos_core::memory::record::MemoryStatus::Retracted,
            "a retirement is a tombstone: status retracted, bytes kept, recoverable"
        );
        assert!(
            !tombstone.body.trim().is_empty(),
            "a retirement MUST say it was retired"
        );
        // The retired fact is not live and no live copy of it claims a clock.
        let folded = effective(&records);
        let entry = folded
            .iter()
            .find(|e| e.record.memory_id == seeded.memory_id)
            .expect("the target is still in the store");
        assert!(!entry.is_live(), "a retired entry leaves live");
        assert!(
            folded
                .iter()
                .filter(|e| e.is_live() && e.record.body == seeded.body)
                .count()
                == 0,
            "no live copy of the unverified fact survives"
        );
        let after = telos_core::memory::hygiene(&records, now, MEMORY_RETENTION_MS);
        assert!(
            after.within_bound(),
            "retirement, not a re-stamp, lowers the ratio: {after:?}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The op enum MUST distinguish a retirement from a dead-entry tombstone.
    ///
    /// Both write a tombstone, so nothing about the store tells them apart — only
    /// the op does. Reporting a retirement as `Tombstone` tells a consumer
    /// switching on the enum that a withdrawal was a dead entry, and the reader
    /// who trusts the enum stops looking. The control: emitting `Tombstone` from
    /// the retire arm reddens the first assertion.
    #[test]
    fn a_retirement_is_not_reported_as_a_dead_entry_tombstone() {
        let d = dir("ops");
        let store = MemoryStore::project(&d);
        let path = telos_core::memory::WritePath::agent("ses_1", "rcpt");
        let now = MEMORY_RETENTION_MS * 4;
        // Stale, and nothing re-grounds it: the retire arm.
        let stale = store
            .add(
                &path,
                NewMemory::fact(Scope::Global, "unverifiable fact"),
                wall(1),
            )
            .expect("stale");
        // Empty body, created now: not stale, so the dead-entry tombstone arm.
        let dead_entry = store
            .add(&path, NewMemory::fact(Scope::Global, "   "), wall(now))
            .expect("dead");

        let mut pass = MemoryCurationPass::new(store.clone(), "ses_1", now);
        let ctx = CurationContext {
            turn: 0,
            boundary_id: "b1",
            memory_ids: &[],
        };
        let receipt = pass.curate(&ctx).expect("curate");

        let ops = &receipt.operations;
        assert!(
            ops.iter()
                .any(|o| matches!(o, CurationOp::Retire { id, .. } if id == &stale.memory_id)),
            "a retirement MUST be reported as Retire, not Tombstone: {ops:?}"
        );
        assert!(
            !ops.iter()
                .any(|o| matches!(o, CurationOp::Tombstone { id, .. } if id == &stale.memory_id)),
            "the retirement MUST NOT also be reported as a tombstone: {ops:?}"
        );
        assert!(
            ops.iter().any(
                |o| matches!(o, CurationOp::Tombstone { id, .. } if id == &dead_entry.memory_id)
            ),
            "an empty body is still a dead-entry tombstone: {ops:?}"
        );
        // The op string the Log carries agrees with the enum, for both arms.
        for (op, id) in [
            ("retire", &stale.memory_id),
            ("tombstone", &dead_entry.memory_id),
        ] {
            assert!(
                pass.receipts
                    .iter()
                    .any(|r| r.op == op && r.from.contains(id)),
                "the receipt MUST say {op} for {id}: {:?}",
                pass.receipts.iter().map(|r| &r.op).collect::<Vec<_>>()
            );
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn estimate_tracks_the_plan() {
        let d = dir("estimate");
        let store = MemoryStore::project(&d);
        let path = telos_core::memory::WritePath::agent("ses_1", "rcpt");
        store
            .add(&path, NewMemory::fact(Scope::Global, "a"), wall(1))
            .expect("a");
        store
            .add(&path, NewMemory::fact(Scope::Global, "a"), wall(2))
            .expect("b");
        let pass = MemoryCurationPass::new(store, "ses_1", 10);
        let cost = pass.estimate();
        assert_eq!(cost.ops, 1, "one merge op");
        assert!(cost.tokens > 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}
