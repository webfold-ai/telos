use super::*;
use crate::stats::rates::RateTable;
use crate::stats::shape::BreakCause;

fn events() -> Vec<RawEvent> {
    crate::stats::raw::parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"s1","model":"deepseek/deepseek-chat","provider":"deepseek"}
{"v":1,"seq":1,"type":"request","session":"s1","turn":1,"attempt":1,"request_hash":"h1","ttft_ms":10,"stream_ms":100}
{"v":1,"seq":2,"type":"prompt_block","session":"s1","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"read","block_id":"sys"}
{"v":1,"seq":3,"type":"prompt_block","session":"s1","turn":1,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"write","block_id":"tool1"}
{"v":1,"seq":4,"type":"prompt_block","session":"s1","turn":1,"attempt":1,"index":2,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist1"}
{"v":1,"seq":5,"type":"response","session":"s1","turn":1,"attempt":1,"in_tokens":300,"out_tokens":50,"reasoning_tokens":0,"cache_read_tokens":100,"cache_write_tokens":600,"rate_version":"ds-v1"}
{"v":1,"seq":6,"type":"request","session":"s1","turn":2,"attempt":1,"request_hash":"h2"}
{"v":1,"seq":7,"type":"prompt_block","session":"s1","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"read","block_id":"sys"}
{"v":1,"seq":8,"type":"prompt_block","session":"s1","turn":2,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"write","block_id":"tool2"}
{"v":1,"seq":9,"type":"prompt_block","session":"s1","turn":2,"attempt":1,"index":2,"kind":"history","tokens":900,"bytes":90,"cache_status":"write","block_id":"hist2"}
{"v":1,"seq":10,"type":"response","session":"s1","turn":2,"attempt":1,"in_tokens":200,"out_tokens":40,"reasoning_tokens":0,"cache_read_tokens":100,"cache_write_tokens":900,"rate_version":"ds-v1"}
"#,
        )
        .unwrap()
}

fn registry() -> RateRegistry {
    let mut reg = RateRegistry::new();
    reg.insert(
        "deepseek",
        "deepseek-chat",
        RateTable {
            version: "ds-v1".into(),
            currency: "USD".into(),
            input: 140_000,
            output: 280_000,
            reasoning: 280_000,
            cache_read: 14_000,
            cache_write: 140_000,
            tiers: vec![],
            effective_from: "2026-09-01".into(),
        },
    )
    .expect("the fixture table carries no negative price");
    reg
}

#[test]
fn rebuild_populates_typed_tables_and_derives_a_priced_break() {
    let store = StatsStore::open_in_memory().unwrap();
    let report = rebuild(&store, &events(), &registry()).unwrap();
    assert_eq!(report.sessions, 1);
    assert_eq!(report.requests, 2);
    assert_eq!(report.blocks, 6);
    assert_eq!(report.responses, 2);
    // Turn 2 changes the tools block: a derived tools_changed break.
    assert_eq!(report.breaks, 1);
    let breaks = derive_breaks(&events());
    assert_eq!(breaks[0].cause, BreakCause::ToolsChanged);
    assert_eq!(breaks[0].shared_prefix_len, 1);
    // The suffix rewritten is the changed tools + history tail.
    assert_eq!(breaks[0].changed_suffix_tokens, Some(1100));
}

#[test]
fn rebuild_is_byte_identical_across_input_orders() {
    let mut shuffled = events();
    shuffled.reverse();
    let a = StatsStore::open_in_memory().unwrap();
    let b = StatsStore::open_in_memory().unwrap();
    rebuild(&a, &events(), &registry()).unwrap();
    rebuild(&b, &shuffled, &registry()).unwrap();
    assert_eq!(
        a.canonical_dump().unwrap(),
        b.canonical_dump().unwrap(),
        "a rebuild MUST NOT depend on input order, wall clock or map order"
    );
}

#[test]
fn response_without_rate_version_is_refused_not_approximated() {
    let mut evs = events();
    for e in evs.iter_mut() {
        if e.kind == "response" {
            e.value.as_object_mut().unwrap().remove("rate_version");
            e.value.as_object_mut().unwrap().remove("cost_micro_usd");
        }
    }
    let store = StatsStore::open_in_memory().unwrap();
    let report = rebuild(&store, &evs, &registry()).unwrap();
    assert_eq!(report.cost_refused, 2);
    let null_costs = store
        .rows("responses")
        .unwrap()
        .iter()
        .filter(|r| r.get("cost_micro_usd").is_null())
        .count();
    assert_eq!(null_costs, 2usize, "refused, never 0");
}

/// The review's mid-session switch fixture: the session opens on
/// `deepseek-chat`, a `model_switch` event names `deepseek-reasoner`, and
/// the second request carries the new model on its own events.
fn switch_events() -> Vec<RawEvent> {
    crate::stats::raw::parse_jsonl(
            r#"{"v":1,"seq":0,"type":"session_started","session":"s2","model":"deepseek-chat","provider":"deepseek"}
{"v":1,"seq":1,"type":"request","session":"s2","turn":1,"attempt":1}
{"v":1,"seq":2,"type":"prompt_block","session":"s2","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":3,"type":"prompt_block","session":"s2","turn":1,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"write","block_id":"tools1"}
{"v":1,"seq":4,"type":"prompt_block","session":"s2","turn":1,"attempt":1,"index":2,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist1"}
{"v":1,"seq":5,"type":"response","session":"s2","turn":1,"attempt":1,"in_tokens":300,"out_tokens":50,"cache_read_tokens":0,"cache_write_tokens":1000,"rate_version":"ds-v1"}
{"v":1,"seq":6,"type":"model_switch","session":"s2","turn":2,"new":"deepseek-reasoner"}
{"v":1,"seq":7,"type":"request","session":"s2","turn":2,"attempt":1}
{"v":1,"seq":8,"type":"prompt_block","session":"s2","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"read","block_id":"sys1","model":"deepseek-reasoner"}
{"v":1,"seq":9,"type":"prompt_block","session":"s2","turn":2,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"read","block_id":"tools1","model":"deepseek-reasoner"}
{"v":1,"seq":10,"type":"prompt_block","session":"s2","turn":2,"attempt":1,"index":2,"kind":"history","tokens":700,"bytes":70,"cache_status":"read","block_id":"hist1","model":"deepseek-reasoner"}
{"v":1,"seq":11,"type":"response","session":"s2","turn":2,"attempt":1,"in_tokens":300,"out_tokens":50,"cache_read_tokens":1000,"cache_write_tokens":0,"rate_version":"ds-v1","model":"deepseek-reasoner"}
"#,
        )
        .unwrap()
}

#[test]
fn model_switch_is_derived_once_and_each_response_keeps_its_model() {
    let breaks = derive_breaks(&switch_events());
    assert_eq!(
        breaks.len(),
        1,
        "exactly one break for the switch: {breaks:?}"
    );
    assert_eq!(breaks[0].cause, BreakCause::ModelSwitch);
    assert_eq!(breaks[0].model.as_deref(), Some("deepseek-chat"));

    let models = request_models(&switch_events());
    let at = |turn: u64| models.get(&("s2".to_string(), turn, 1)).cloned();
    assert_eq!(at(1).as_deref(), Some("deepseek-chat"));
    assert_eq!(at(2).as_deref(), Some("deepseek-reasoner"));

    // The response before the switch costs at the old model; the one after
    // is refused because the new model has no pinned rate table — it is not
    // silently relabelled a missing rate version.
    let store = StatsStore::open_in_memory().unwrap();
    let report = rebuild(&store, &switch_events(), &registry()).unwrap();
    assert_eq!(report.cost_refused, 1);
    let before = response_cost(&store, "s2", 1);
    assert_eq!(before, Some(196), "turn 1 prices at deepseek-chat");
    let after = response_cost(&store, "s2", 2);
    assert_eq!(after, None, "turn 2 has no reasoner table: refused");
}

fn blocks_fixture(lines: &str) -> Vec<RawEvent> {
    crate::stats::raw::parse_jsonl(lines).unwrap()
}

#[test]
fn tail_append_is_content_appended_not_a_break() {
    let evs = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"a","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":2,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"write","block_id":"tools1"}
{"v":1,"seq":3,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":2,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist1"}
{"v":1,"seq":4,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"read","block_id":"sys1"}
{"v":1,"seq":5,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"read","block_id":"tools1"}
{"v":1,"seq":6,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":2,"kind":"history","tokens":700,"bytes":70,"cache_status":"read","block_id":"hist1"}
{"v":1,"seq":7,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":3,"kind":"history","tokens":50,"bytes":5,"cache_status":"write","block_id":"hist2"}
"#,
    );
    assert!(
        derive_breaks(&evs).is_empty(),
        "a pure tail append is not a break"
    );
    let rows: Vec<PromptBlockRow> = evs.iter().filter_map(PromptBlockRow::from_event).collect();
    let comps = compositions_from_rows(&rows);
    let cause = classify_change(
        &shape_of(&comps[0]),
        &shape_of(&comps[1]),
        "m",
        "m",
        Some(BlockKind::History),
    );
    assert_eq!(cause, BreakCause::ContentAppended);
    assert!(!cause.is_break());
    assert!(!cause.is_intent_side(), "an append is not avoidable");
}

#[test]
fn tail_swap_is_a_rewrite_not_a_free_append() {
    let evs = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"a","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":2,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":1,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist1"}
{"v":1,"seq":3,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":4,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":1,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist2"}
"#,
    );
    let breaks = derive_breaks(&evs);
    assert_eq!(breaks.len(), 1);
    assert_eq!(breaks[0].cause, BreakCause::RewriteVersionChanged);
    assert!(breaks[0].cause.is_intent_side());
}

#[test]
fn compaction_and_system_changes_keep_their_named_causes() {
    let compaction = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"a","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":2,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":1,"kind":"history","tokens":700,"bytes":70,"cache_status":"write","block_id":"hist1"}
{"v":1,"seq":3,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":4,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":1,"kind":"summary","tokens":200,"bytes":20,"cache_status":"write","block_id":"sum1"}
"#,
    );
    assert_eq!(derive_breaks(&compaction)[0].cause, BreakCause::Compaction);

    let system = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"a","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"prompt_block","session":"a","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":2,"type":"prompt_block","session":"a","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys2"}
"#,
    );
    assert_eq!(derive_breaks(&system)[0].cause, BreakCause::SystemChanged);
}

#[test]
fn recomputed_cost_is_estimated_not_provider_reported() {
    let store = StatsStore::open_in_memory().unwrap();
    rebuild(&store, &events(), &registry()).unwrap();
    let source = response_row(&store, "s1", 1).get("source").as_text().unwrap().to_string();
    assert_eq!(
        source, "estimated",
        "a cost this rebuild computed is estimated, never provider_reported"
    );
}

#[test]
fn declared_estimated_block_source_is_preserved() {
    let evs = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"s","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"prompt_block","session":"s","turn":1,"attempt":1,"index":0,"kind":"history","tokens":500,"source":"estimated","bytes":50,"cache_status":"write","block_id":"h1"}
"#,
    );
    let store = StatsStore::open_in_memory().unwrap();
    rebuild(&store, &evs, &registry()).unwrap();
    let source = store
        .rows("blocks")
        .unwrap()
        .iter()
        .find(|r| r.get("session").as_text() == Some("s") && r.get("idx").as_i64() == Some(0))
        .unwrap()
        .get("source")
        .as_text()
        .unwrap()
        .to_string();
    assert_eq!(
        source, "estimated",
        "an event-declared `estimated` MUST NOT be laundered to provider_reported"
    );
}

#[test]
fn unknown_suffix_tokens_refuse_pricing_not_zero() {
    let evs = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"s","model":"deepseek-chat","provider":"deepseek"}
{"v":1,"seq":1,"type":"prompt_block","session":"s","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":2,"type":"prompt_block","session":"s","turn":1,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"write","block_id":"tools1"}
{"v":1,"seq":3,"type":"response","session":"s","turn":1,"attempt":1,"in_tokens":100,"out_tokens":10,"cache_read_tokens":0,"cache_write_tokens":300,"rate_version":"ds-v1"}
{"v":1,"seq":4,"type":"prompt_block","session":"s","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"read","block_id":"sys1"}
{"v":1,"seq":5,"type":"prompt_block","session":"s","turn":2,"attempt":1,"index":1,"kind":"tools","tokens":300,"bytes":30,"cache_status":"write","block_id":"tools2"}
{"v":1,"seq":6,"type":"prompt_block","session":"s","turn":2,"attempt":1,"index":2,"kind":"history","bytes":9,"cache_status":"write","block_id":"hist9"}
"#,
    );
    let breaks = derive_breaks(&evs);
    assert_eq!(breaks.len(), 1);
    assert_eq!(breaks[0].cause, BreakCause::ToolsChanged);
    assert_eq!(
        breaks[0].changed_suffix_tokens, None,
        "an unknown suffix block makes the whole suffix unknown"
    );

    let store = StatsStore::open_in_memory().unwrap();
    let report = rebuild(&store, &evs, &registry()).unwrap();
    assert_eq!(report.breaks_refused, 1);
    let break_rows = store.rows("breaks").unwrap();
    assert_eq!(break_rows.len(), 1);
    let tokens = break_rows[0].get("changed_suffix_tokens").as_i64();
    let cost = break_rows[0].get("cost_micro_usd").as_i64();
    assert_eq!(tokens, None);
    assert_eq!(cost, None, "unknown MUST NOT price as 0.000000 USD");
}

#[test]
fn schema_cost_usd_is_read_and_validated_against_the_recomputation() {
    let evs = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"s","model":"deepseek-chat","provider":"deepseek"}
{"v":1,"seq":1,"type":"response","session":"s","turn":1,"attempt":1,"in_tokens":1000000,"out_tokens":1000000,"cost":{"usd":0.42,"rate_version":"ds-v1"}}
{"v":1,"seq":2,"type":"response","session":"s","turn":2,"attempt":1,"in_tokens":1000000,"out_tokens":1000000,"cost":{"usd":0.99,"rate_version":"ds-v1"}}
"#,
    );
    let store = StatsStore::open_in_memory().unwrap();
    let report = rebuild(&store, &evs, &registry()).unwrap();
    assert_eq!(report.responses, 2);
    assert_eq!(report.cost_disagreements, 1);
    let r1 = response_row(&store, "s", 1);
    let agreed = (
        r1.get("cost_micro_usd").as_i64().unwrap(),
        r1.get("cost_disagrees").as_i64().unwrap(),
        r1.get("source").as_text().unwrap().to_string(),
    );
    assert_eq!(agreed, (420_000, 0, "provider_reported".into()));
    let r2 = response_row(&store, "s", 2);
    let disagreed = (
        r2.get("cost_micro_usd").as_i64().unwrap(),
        r2.get("cost_disagrees").as_i64().unwrap(),
    );
    assert_eq!(
        disagreed,
        (990_000, 1),
        "the schema cost is read and its disagreement with the recomputation labelled"
    );
}

#[test]
fn non_schema_cost_micro_usd_is_not_displayed_over_the_recomputation() {
    let evs = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"s","model":"deepseek-chat","provider":"deepseek"}
{"v":1,"seq":1,"type":"response","session":"s","turn":1,"attempt":1,"in_tokens":300,"out_tokens":50,"cache_read_tokens":0,"cache_write_tokens":1000,"rate_version":"ds-v1","cost_micro_usd":999999}
"#,
    );
    let store = StatsStore::open_in_memory().unwrap();
    let report = rebuild(&store, &evs, &registry()).unwrap();
    assert_eq!(report.unverified_cost_ignored, 1);
    let only = store.rows("responses").unwrap();
    assert_eq!(only.len(), 1);
    let cost = only[0].get("cost_micro_usd").as_i64().unwrap();
    let source = only[0].get("source").as_text().unwrap().to_string();
    assert_eq!(cost, 196, "the recomputable value wins, never 999999");
    assert_eq!(source, "estimated");
}

/// The review's `noblockid.jsonl` probe: tools grows 200 → 5000 with no
/// emitted `block_id`. A kind-only fallback collapsed both to one identity
/// and derived zero breaks.
#[test]
fn an_omitted_block_id_does_not_hide_a_real_break() {
    let evs = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"sn","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"prompt_block","session":"sn","turn":1,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"write"}
{"v":1,"seq":2,"type":"prompt_block","session":"sn","turn":1,"attempt":1,"index":1,"kind":"tools","tokens":200,"bytes":20,"cache_status":"write"}
{"v":1,"seq":3,"type":"prompt_block","session":"sn","turn":1,"attempt":1,"index":2,"kind":"history","tokens":700,"bytes":70,"cache_status":"write"}
{"v":1,"seq":4,"type":"prompt_block","session":"sn","turn":2,"attempt":1,"index":0,"kind":"system","tokens":100,"bytes":10,"cache_status":"read"}
{"v":1,"seq":5,"type":"prompt_block","session":"sn","turn":2,"attempt":1,"index":1,"kind":"tools","tokens":5000,"bytes":99,"cache_status":"write"}
{"v":1,"seq":6,"type":"prompt_block","session":"sn","turn":2,"attempt":1,"index":2,"kind":"history","tokens":700,"bytes":70,"cache_status":"write"}
"#,
    );
    let breaks = derive_breaks(&evs);
    assert_eq!(breaks.len(), 1, "the tools growth must derive a break");
    assert_eq!(breaks[0].cause, BreakCause::ToolsChanged);
    assert_eq!(
        breaks[0].shared_prefix_len, 0,
        "an unknown block cannot be claimed shared"
    );
}

#[test]
fn rebuild_refuses_a_composition_sum_drift() {
    let drifted = blocks_fixture(
        r#"{"v":1,"seq":0,"type":"session_started","session":"s","model":"m","provider":"p"}
{"v":1,"seq":1,"type":"request","session":"s","turn":1,"attempt":1,"prompt_tokens":1000}
{"v":1,"seq":2,"type":"prompt_block","session":"s","turn":1,"attempt":1,"index":0,"kind":"system","tokens":500,"bytes":10,"cache_status":"write","block_id":"sys1"}
{"v":1,"seq":3,"type":"prompt_block","session":"s","turn":1,"attempt":1,"index":1,"kind":"history","tokens":400,"bytes":10,"cache_status":"write","block_id":"hist1"}
"#,
    );
    let store = StatsStore::open_in_memory().unwrap();
    let err = rebuild(&store, &drifted, &RateRegistry::new()).unwrap_err();
    assert!(
        matches!(err, StatsError::CompositionSum { .. }),
        "the live rebuild MUST run the composition-sum check: {err}"
    );

    // A declared total that matches sum still passes.
    let mut ok = drifted.clone();
    ok[1].value["prompt_tokens"] = serde_json::json!(900);
    let store = StatsStore::open_in_memory().unwrap();
    assert!(rebuild(&store, &ok, &RateRegistry::new()).is_ok());

    // An unknown block means the total is estimated: the check cannot fire.
    let mut estimated = drifted.clone();
    estimated[3].value.as_object_mut().unwrap().remove("tokens");
    let store = StatsStore::open_in_memory().unwrap();
    assert!(rebuild(&store, &estimated, &RateRegistry::new()).is_ok());
}

fn response_row(store: &StatsStore, session: &str, turn: i64) -> StoredRow {
    store
        .rows("responses")
        .unwrap()
        .into_iter()
        .find(|r| {
            r.get("session").as_text() == Some(session) && r.get("turn").as_i64() == Some(turn)
        })
        .expect("the response row exists")
}

fn response_cost(store: &StatsStore, session: &str, turn: i64) -> Option<i64> {
    response_row(store, session, turn)
        .get("cost_micro_usd")
        .as_i64()
}

fn scratch(label: &str) -> std::path::PathBuf {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("telos-stats-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_file_store_replays_to_the_same_canonical_dump() {
    let dir = scratch("replay");
    let path = dir.join("stats.log");
    let live = StatsStore::open(&path).unwrap();
    rebuild(&live, &events(), &registry()).unwrap();
    let dump = live.canonical_dump().unwrap();
    drop(live);
    let reopened = StatsStore::open(&path).unwrap();
    assert_eq!(reopened.canonical_dump().unwrap(), dump);
    let memory = StatsStore::open_in_memory().unwrap();
    rebuild(&memory, &events(), &registry()).unwrap();
    assert_eq!(
        memory.canonical_dump().unwrap(),
        dump,
        "the file store and the memory store dump the same bytes"
    );
    let ro = StatsStore::open_read_only(&path).unwrap();
    assert_eq!(ro.canonical_dump().unwrap(), dump);
    assert!(
        ro.delete_sessions(&["s1".to_string()]).is_err(),
        "a read-only store refuses writes itself"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_leftover_sqlite_file_is_replaced_not_read() {
    let dir = scratch("legacy");
    let path = dir.join("stats.db");
    let mut legacy = b"SQLite format 3\0".to_vec();
    legacy.extend_from_slice(&[0u8; 200]);
    std::fs::write(&path, &legacy).unwrap();
    assert!(
        StatsStore::open_read_only(&path).is_err(),
        "a read-only open names the legacy file and does not touch it"
    );
    assert_eq!(std::fs::read(&path).unwrap(), legacy);
    let store = StatsStore::open(&path).unwrap();
    rebuild(&store, &events(), &registry()).unwrap();
    assert_eq!(store.sessions().unwrap(), vec!["s1".to_string()]);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn delete_makes_bytes_dead_and_reclaim_returns_them_only_when_idle() {
    use super::retain::{reclaim_idle, CeilingRefusal};
    let dir = scratch("reclaim");
    let path = dir.join("stats.log");
    let store = StatsStore::open(&path).unwrap();
    rebuild(&store, &events(), &registry()).unwrap();
    assert_eq!(
        store.store_bytes().unwrap().reclaimable_bytes(),
        0,
        "a fresh rebuild has no dead bytes"
    );
    let measured = store.session_payload_bytes("s1").unwrap();
    assert!(measured > 0);
    let removed = store.delete_sessions(&["s1".to_string()]).unwrap();
    assert!(removed["blocks"] == 6 && removed["sessions"] == 1);
    assert!(store.sessions().unwrap().is_empty());
    assert_eq!(store.session_payload_bytes("s1").unwrap(), 0);
    let after_delete = store.store_bytes().unwrap();
    assert!(after_delete.reclaimable_bytes() > 0);
    // The store is open (shared lock held): the reclaim is refused by measurement.
    match reclaim_idle(&path) {
        Err(CeilingRefusal::NotIdle { .. }) => {}
        other => panic!("an open store must refuse the reclaim, got {other:?}"),
    }
    drop(store);
    let reclaim = reclaim_idle(&path).expect("an idle store reclaims");
    assert!(reclaim.reclaimed_bytes > 0, "{reclaim:?}");
    assert_eq!(reclaim.after.reclaimable_bytes(), 0);
    assert!(matches!(
        reclaim_idle(&path),
        Err(CeilingRefusal::NothingToReclaim { .. })
    ));
    let reopened = StatsStore::open(&path).unwrap();
    assert!(reopened.sessions().unwrap().is_empty());
    assert_eq!(reopened.store_bytes().unwrap().reclaimable_bytes(), 0);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_session_scan_is_a_key_range_and_never_reads_another_sessions_rows() {
    let store = StatsStore::open_in_memory().unwrap();
    let mut evs = events();
    evs.extend(
        crate::stats::raw::parse_jsonl(
            r#"{"v":1,"seq":50,"type":"session_started","session":"s10","model":"m","provider":"p"}
{"v":1,"seq":51,"type":"request","session":"s10","turn":1,"attempt":1,"request_hash":"zzzz"}
"#,
        )
        .unwrap(),
    );
    rebuild(&store, &evs, &registry()).unwrap();
    // `s1` is a string prefix of `s10`: the scan must not bleed across them.
    let s1 = store.session_payload_by_table("s1").unwrap();
    let s10 = store.session_payload_by_table("s10").unwrap();
    assert_eq!(s10["requests"], 4, "only s10's own request hash `zzzz`");
    assert_eq!(s1["requests"], 4, "s1 holds `h1` and `h2` only");
    assert!(store.session_payload_plan("s1").unwrap()[0].starts_with("RANGE"));
}

#[test]
fn a_bad_batch_appends_nothing() {
    let store = StatsStore::open_in_memory().unwrap();
    let mut tx = store.begin();
    tx.put("sessions", stats_row!["a", "m", "p"]);
    tx.put("sessions", stats_row!["only-one-column"]);
    assert!(tx.commit().is_err());
    assert!(store.sessions().unwrap().is_empty());
}
