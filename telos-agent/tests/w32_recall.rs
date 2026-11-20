//! W32 T6 — companion recall: `memory_use` names the memories used and the
//! recall is priced through the same rate-registry break path a model switch
//! prices (`docs/waves/w32-knowledge.md` T6, K7; `docs/DIAGNOSTICS.md` §2.5).
//!
//! The named falsifier for the wave's control script:
//! `w32_t6_recall_names_memories_and_prices_the_break`. Seeding a recall that
//! does not name its memories (an emptied `memory_ids`) reddens it; restoring
//! the tree passes it again.
//!
//! The store is a fixture; the recall runs through the production
//! [`SessionHost::execute`] boundary, where the session model and the live
//! memory block are known, so the price is attached on the path the loop uses.

use std::path::{Path, PathBuf};

use telos_agent::types::{ApprovalMode, EventKind, ToolCall, Toolset};
use telos_agent::{HostBoundary, SessionHost};
use telos_core::memory::store::effective;
use telos_core::memory::MemoryStore;
use telos_core::stats::rates::{cost_read, cost_write, RateTable};

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn workdir(label: &str) -> Dir {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!("intent-w32-recall-{label}-{n}"));
    std::fs::create_dir_all(&p).expect("work dir");
    Dir(p)
}

/// `INTENT_RATES_DIR` is process state; restore it on every exit path.
struct RatesEnv(Option<std::ffi::OsString>);
impl RatesEnv {
    fn set(dir: &Path) -> Self {
        let previous = std::env::var_os("INTENT_RATES_DIR");
        std::env::set_var("INTENT_RATES_DIR", dir);
        Self(previous)
    }
}
impl Drop for RatesEnv {
    fn drop(&mut self) {
        match &self.0 {
            Some(value) => std::env::set_var("INTENT_RATES_DIR", value),
            None => std::env::remove_var("INTENT_RATES_DIR"),
        }
    }
}

/// One rate table in the `rates/<provider>/<model>.json` layout
/// `RateRegistry::load_dir` reads: $0.14/1M cache write, $0.014/1M read.
fn write_rate_table(root: &Path, provider: &str, model: &str, version: &str) {
    let dir = root.join(provider);
    std::fs::create_dir_all(&dir).expect("rates dir");
    let table = serde_json::json!({
        "version": version,
        "currency": "USD",
        "input": 140_000,
        "output": 280_000,
        "reasoning": 280_000,
        "cache_read": 14_000,
        "cache_write": 140_000,
        "tiers": [],
        "effective_from": "2026-09-01"
    });
    std::fs::write(
        dir.join(format!("{model}.json")),
        serde_json::to_string_pretty(&table).expect("serialize table"),
    )
    .expect("write table");
}

fn fixture_table(version: &str) -> RateTable {
    RateTable {
        version: version.into(),
        currency: "USD".into(),
        input: 140_000,
        output: 280_000,
        reasoning: 280_000,
        cache_read: 14_000,
        cache_write: 140_000,
        tiers: vec![],
        effective_from: "2026-09-01".into(),
    }
}

fn call(name: &str, args: serde_json::Value) -> ToolCall {
    ToolCall {
        call_id: format!("call_{name}"),
        name: name.into(),
        args,
    }
}

fn last_recall(host: &SessionHost) -> &telos_agent::memory::events::MemoryUseEvent {
    host.events()
        .iter()
        .rev()
        .find_map(|event| match &event.kind {
            EventKind::MemoryUse(payload) => Some(payload.as_ref()),
            _ => None,
        })
        .expect("the recall MUST emit memory_use")
}

/// T6/K7: a recall names the memories it used, and it is priced through the
/// same rate-registry break path as a model switch: write − read at the
/// model's table, recomputable from the event's own fields. A model with no
/// table stays unpriced (`None`), never zero.
#[test]
fn w32_t6_recall_names_memories_and_prices_the_break() {
    let dir = workdir("store");
    let rates = workdir("rates");
    write_rate_table(&rates.0, "deepseek", "deepseek-chat", "ds-2026-09-01");
    let _env = RatesEnv::set(&rates.0);

    // One memory written through the real tool (the write path), one session.
    let mut host = SessionHost::open(
        &dir.0.join("events.jsonl"),
        &dir.0,
        "deepseek/deepseek-chat",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "ses_recall",
        None,
    )
    .expect("open host");
    let added = host.execute(&call(
        "memory",
        serde_json::json!({
            "op": "add", "session": "ses_recall", "receipt_id": "rcpt_1",
            "kind": "fact", "scope": "global", "body": "the build uses cargo"
        }),
    ));
    assert!(added.ok, "{:?}", added.error);
    let memory_id = host
        .events()
        .iter()
        .rev()
        .find_map(|event| match &event.kind {
            EventKind::Memory(m) => m.memory_id.clone(),
            _ => None,
        })
        .expect("the add MUST record the memory id");

    // A different session recalls it from the same store.
    let recalled = host.execute(&call(
        "memory",
        serde_json::json!({"op": "search", "session": "ses_other", "query": "cargo"}),
    ));
    assert!(recalled.ok, "{:?}", recalled.error);

    let recall = last_recall(&host);
    assert_eq!(
        recall.memory_ids,
        vec![memory_id.clone()],
        "the recall MUST name the memories it used"
    );
    assert!(
        recall.price.is_some(),
        "a recall with a rate table MUST be priced"
    );

    // The block on the event is the canonical live block the `prompt_block`
    // path emits — not the matched subset.
    let store = MemoryStore::project(&dir.0);
    let records = store.load().expect("load store");
    let live: Vec<_> = effective(&records)
        .into_iter()
        .filter(|entry| entry.is_live())
        .map(|entry| entry.record)
        .collect();
    assert_eq!(live.len(), 1, "fixture: exactly one live memory");
    assert_eq!(live[0].memory_id, memory_id);
    let block = telos_agent::memory::memory_block_bytes(&records);
    assert_eq!(
        recall.block_id.as_deref(),
        Some(telos_core::cache::block_id(telos_core::cache::BlockKind::Memory, &block).as_str()),
        "the recall's block id is the memory prefix block id"
    );
    assert_eq!(
        recall.tokens,
        telos_agent::emission::tokenizer::count_bytes(&block),
        "the recall's token count is the prefix block's count"
    );

    // The price recomputes from the event's own fields at the table's rates:
    // the same `cost_write - cost_read` counterfactual a model switch stores.
    let price = recall.price.clone().expect("priced recall");
    let table = fixture_table("ds-2026-09-01");
    let tokens = i64::try_from(recall.tokens.expect("the block has tokens")).expect("tokens fit");
    assert_eq!(price.suffix_tokens, recall.tokens.unwrap());
    assert_eq!(price.rate_version, table.version);
    assert_eq!(price.write_micro_usd, cost_write(&table, tokens).unwrap());
    assert_eq!(price.read_micro_usd, cost_read(&table, tokens).unwrap());
    assert_eq!(
        price.micro_usd(),
        price.write_micro_usd - price.read_micro_usd
    );
    assert!(price.micro_usd() > 0, "a write premium is positive");

    // Unknown ≠ zero: the same recall under a model with no table is unpriced,
    // and it still names the memories it used.
    let mut unpriced_host = SessionHost::open(
        &dir.0.join("events-unpriced.jsonl"),
        &dir.0,
        "nosuchvendor/nosuchmodel",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "ses_unpriced",
        None,
    )
    .expect("open unpriced host");
    let recalled = unpriced_host.execute(&call(
        "memory",
        serde_json::json!({"op": "search", "session": "ses_other", "query": "cargo"}),
    ));
    assert!(recalled.ok, "{:?}", recalled.error);
    let recall = last_recall(&unpriced_host);
    assert_eq!(
        recall.memory_ids,
        vec![memory_id],
        "the recall still names the memories it used"
    );
    assert_eq!(
        recall.price, None,
        "an unknown model MUST stay unpriced, never zero"
    );
}
