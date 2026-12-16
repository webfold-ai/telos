//! E1 - the fleet cost ledger: each settled dispatch's usage folded into iotadb's
//! count face, keyed by (dispatch, lane, id), priced by telos-core's RateTable.
//!
//! The shape is fixed by the pre-registered experiment (webfold-research
//! `docs/TAKEINS-2026-12-15-SIX-UPSTREAMS.md` section 4, E1):
//!
//! * the subset is the 200 most recent settled dispatches, fixed before the run;
//! * the method is an IMPORT of the workers' sessions (`telos-session import
//!   --from pi`, the canonical `telos.session.v1` stream), a dispatch-session
//!   JOIN, a fold into `iotadb`'s count face and a price through `RateTable` -
//!   never a transcript scrape;
//! * the rollup is a count face, not a float accumulator: every cell is the
//!   B/U monoid value `CountStat { sum, sum_sq, n }` on `iotadb::Lorelake`;
//! * an id absent from the rate registry is RECORDED as priced-zero with the
//!   named reason, never priced at a guessed rate.
//!
//! The dispatch map is the join's input and is built outside this tool (the
//! fleet ledger's `taken(task, generation, session)` row, or Orca's
//! `endpointIncarnation` = `structured:<orcaSessionId>`): this module never
//! reads a session transcript from the filesystem itself - it folds a canonical
//! stream that `telos-session` already produced.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use telos_core::stats::rates::{cost, RateRegistry, RateTable, TokenCounts};

/// Count-face dimensions. One dimension per token bucket so no cell mixes
/// units: a price needs input and output apart, and the cache buckets have
/// their own rates.
pub mod dims {
    pub const DISPATCH_MODEL_INPUT: &str = "dispatch_model_input";
    pub const DISPATCH_MODEL_OUTPUT: &str = "dispatch_model_output";
    pub const DISPATCH_MODEL_CACHE_READ: &str = "dispatch_model_cache_read";
    pub const DISPATCH_MODEL_CACHE_WRITE: &str = "dispatch_model_cache_write";
    pub const DISPATCH_MODEL_REASONING: &str = "dispatch_model_reasoning";
    pub const MODEL_INPUT: &str = "model_input";
    pub const MODEL_OUTPUT: &str = "model_output";
}

/// One response's counters, as `telos.session.v1` carries them on a
/// `meta` record whose text is `usage` (the importer's `usage_of`).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Usage {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
    #[serde(default)]
    pub reasoning: u64,
}

/// The fields of a canonical record this fold reads. Everything else in the
/// record is ignored, so a newer importer's extra fields do not break the fold.
#[derive(Debug, Deserialize)]
pub struct CanonicalRecord {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub session: String,
    #[serde(default, rename = "model")]
    pub mdl: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub usage: Option<Usage>,
}

/// One dispatch's entry in the join map, keyed by the canonical session id
/// (`{source}:{session}`).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct DispatchRef {
    pub dispatch: String,
    #[serde(default)]
    pub lane: String,
    #[serde(default)]
    pub item: String,
    /// The id the pool routed this lane to, when the dispatch record names one.
    /// The canonical usage record's own id wins when present.
    #[serde(default, rename = "model")]
    pub mdl: String,
    /// The runtime that ran the lane (`pi`, `opencode`, ...). It is the name the
    /// red record groups missing usage by.
    #[serde(default)]
    pub runtime: String,
    /// The pricing provider key (`zai`, `opencode-go`, ...).
    #[serde(default)]
    pub provider: String,
}

/// The (dispatch, lane, id) coordinate every count cell is keyed by.
pub type CellKey = (String, String, String);

/// Token counts for one cell. Integers: the count face stores them as `f64`,
/// which is exact for every token total below 2^53.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CellUsage {
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub reasoning: i64,
    /// Responses folded into this cell (the count face's `n`).
    pub responses: i64,
}

impl CellUsage {
    fn add(&mut self, u: Usage) -> Result<(), String> {
        let n = |v: u64| i64::try_from(v).map_err(|_| format!("token count {v} exceeds i64"));
        self.input = self
            .input
            .checked_add(n(u.input)?)
            .ok_or("input overflow")?;
        self.output = self
            .output
            .checked_add(n(u.output)?)
            .ok_or("output overflow")?;
        self.cache_read = self
            .cache_read
            .checked_add(n(u.cache_read)?)
            .ok_or("cache_read overflow")?;
        self.cache_write = self
            .cache_write
            .checked_add(n(u.cache_write)?)
            .ok_or("cache_write overflow")?;
        self.reasoning = self
            .reasoning
            .checked_add(n(u.reasoning)?)
            .ok_or("reasoning overflow")?;
        self.responses += 1;
        Ok(())
    }

    /// A usage line with BOTH token counts (input and output non-zero): the
    /// threshold's stricter reading, reported beside the plain "has a usage
    /// line" count.
    pub fn has_both_counts(&self) -> bool {
        self.input > 0 && self.output > 0
    }
}

/// What one fold over a canonical stream did.
#[derive(Debug, Default)]
pub struct FoldReport {
    /// Canonical records read.
    pub records: usize,
    /// Records that did not parse (counted, never fatal).
    pub malformed: usize,
    /// Records carrying a usage object.
    pub usage_records: usize,
    /// Distinct `{source}:{session}` ids seen in the stream.
    pub sessions: usize,
    /// Sessions with no dispatch in the join map, named.
    pub session_less: Vec<String>,
    /// Usage cells that joined through the Orca session id carried in the
    /// session's own text (`orca_session_id:<uuid>`) rather than through the
    /// canonical session id.
    pub joined_by_orca_session: usize,
    /// The rollup cells.
    pub cells: BTreeMap<CellKey, CellUsage>,
    /// Per-id totals (input and output kept apart).
    pub totals: BTreeMap<String, CellUsage>,
}

impl FoldReport {
    /// Distinct dispatch ids the join map names: the denominator of both
    /// coverage fractions. A map with two sessions for one dispatch holds ONE
    /// dispatch examined, not two.
    pub fn dispatches_examined(&self, map: &BTreeMap<String, DispatchRef>) -> usize {
        map.values()
            .map(|r| r.dispatch.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    /// Dispatches in `map` that got at least one usage record.
    pub fn dispatches_with_usage(&self, map: &BTreeMap<String, DispatchRef>) -> usize {
        let got: std::collections::BTreeSet<&str> = self
            .cells
            .keys()
            .map(|(dispatch, _, _)| dispatch.as_str())
            .collect();
        map.values()
            .map(|r| r.dispatch.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter(|dispatch| got.contains(dispatch))
            .count()
    }

    /// Dispatches whose FOLDED usage has both token counts. The cells are
    /// summed per dispatch first: two usage lines of one dispatch are one
    /// dispatch, so this can never exceed [`Self::dispatches_examined`].
    pub fn dispatches_with_both_counts(&self, map: &BTreeMap<String, DispatchRef>) -> usize {
        let mut per: BTreeMap<&str, CellUsage> = BTreeMap::new();
        for ((dispatch, _, _), u) in &self.cells {
            let cell = per.entry(dispatch.as_str()).or_default();
            cell.input = cell.input.saturating_add(u.input);
            cell.output = cell.output.saturating_add(u.output);
            cell.cache_read = cell.cache_read.saturating_add(u.cache_read);
            cell.cache_write = cell.cache_write.saturating_add(u.cache_write);
            cell.reasoning = cell.reasoning.saturating_add(u.reasoning);
            cell.responses = cell.responses.saturating_add(u.responses);
        }
        let examined: std::collections::BTreeSet<&str> =
            map.values().map(|r| r.dispatch.as_str()).collect();
        per.iter()
            .filter(|(dispatch, u)| examined.contains(*dispatch) && u.has_both_counts())
            .count()
    }
}

/// Fold one canonical stream against the dispatch map. Every usage record is
/// read exactly once (one pass over the stream), which is threshold (c): no
/// dispatch takes more than one page of read to find its usage.
pub fn fold(
    canonical_jsonl: &str,
    map: &BTreeMap<String, DispatchRef>,
) -> Result<FoldReport, String> {
    let mut report = FoldReport::default();
    let mut sessions: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut session_less: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut orca_sessions: BTreeMap<String, String> = BTreeMap::new();
    for (line_no, line) in canonical_jsonl.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        report.records += 1;
        let record: CanonicalRecord = match serde_json::from_str(line) {
            Ok(record) => record,
            Err(_) => {
                report.malformed += 1;
                continue;
            }
        };
        let session_id = format!("{}:{}", record.source, record.session);
        sessions.insert(session_id.clone());
        // The Orca session id is in the worker's own preamble text, which the
        // canonical stream carries as a user record. Reading it here keeps the
        // join inside the imported stream: no transcript is opened twice.
        if let Some(rest) = record.text.split("orca_session_id:").nth(1) {
            let uuid: String = rest
                .chars()
                .take_while(|c| c.is_ascii_hexdigit() || *c == '-')
                .collect();
            if !uuid.is_empty() {
                orca_sessions.insert(session_id.clone(), uuid);
            }
        }
        let Some(usage) = record.usage else {
            continue;
        };
        report.usage_records += 1;
        let by_orca = orca_sessions
            .get(&session_id)
            .and_then(|uuid| map.get(&format!("orca:{uuid}")));
        let (dispatch, joined_orca) = match (map.get(&session_id), by_orca) {
            (Some(d), _) => (d, false),
            (None, Some(d)) => (d, true),
            (None, None) => {
                session_less.insert(session_id);
                continue;
            }
        };
        if joined_orca {
            report.joined_by_orca_session += 1;
        }
        let id = if record.mdl.is_empty() {
            if dispatch.mdl.is_empty() {
                "unknown".to_string()
            } else {
                dispatch.mdl.clone()
            }
        } else {
            record.mdl.clone()
        };
        let key = (dispatch.dispatch.clone(), dispatch.lane.clone(), id.clone());
        report
            .cells
            .entry(key)
            .or_default()
            .add(usage)
            .map_err(|e| format!("line {}: {e}", line_no + 1))?;
        report
            .totals
            .entry(id)
            .or_default()
            .add(usage)
            .map_err(|e| format!("line {}: {e}", line_no + 1))?;
    }
    report.sessions = sessions.len();
    report.session_less = session_less.into_iter().collect();
    Ok(report)
}

/// One id's priced total.
#[derive(Clone, Debug, Serialize)]
pub struct IdPrice {
    pub id: String,
    pub provider: String,
    /// The RateTable version the price used, empty when nothing priced it.
    pub rate_version: String,
    pub micro_usd: i64,
    pub priced: bool,
    /// Why an id is priced zero. Empty when it priced at a non-zero table.
    pub reason: String,
    pub usage: CellUsage,
}

/// The newest table for `(provider, id)`: `RateRegistry::versions` is sorted,
/// so the last match is the newest version string.
fn table_for<'a>(
    registry: &'a RateRegistry,
    provider: &str,
    id: &str,
) -> Option<(&'a RateTable, String)> {
    let version = registry
        .versions()
        .into_iter()
        .filter(|(p, m, _)| p == provider && m == id)
        .map(|(_, _, v)| v)
        .next_back()?;
    let table = registry.get(provider, id, &version)?;
    Some((table, version))
}

/// A table that prices every field at zero is not a price: it is the
/// upstream zero row (provider `zai-coding-plan`, all zeros), which makes the
/// fleet's main lane report $0.0 with zero unpriced tokens. A zero is recorded
/// with its reason, never summed silently.
fn all_zero(table: &RateTable) -> bool {
    let r = table.baseline();
    r.input == 0 && r.output == 0 && r.reasoning == 0 && r.cache_read == 0 && r.cache_write == 0
}

fn counts(u: &CellUsage) -> TokenCounts {
    TokenCounts {
        input: u.input,
        output: u.output,
        reasoning: u.reasoning,
        cache_read: u.cache_read,
        cache_write: u.cache_write,
    }
}

/// Price one id's folded usage. `provider` is the join map's provider for that
/// id; the id is tried as recorded and as its part after the last `/` (the pool
/// spelling `zai/glm-5.4` -> `glm-5.4`).
pub fn price_one(registry: &RateRegistry, provider: &str, id: &str, usage: &CellUsage) -> IdPrice {
    let candidates: Vec<&str> = if id.contains('/') {
        vec![id, id.rsplit_once('/').map(|(_, m)| m).unwrap_or(id)]
    } else {
        vec![id]
    };
    for candidate in candidates {
        if let Some((table, version)) = table_for(registry, provider, candidate) {
            if all_zero(table) {
                return IdPrice {
                    id: id.to_string(),
                    provider: provider.to_string(),
                    rate_version: version.clone(),
                    micro_usd: 0,
                    priced: false,
                    reason: format!(
                        "RateTable {provider}/{candidate}/{version} prices every field at zero \
                         (the upstream zero-row trap): recorded zero, not a measured price"
                    ),
                    usage: *usage,
                };
            }
            return match cost(table, &counts(usage)) {
                Ok(micro_usd) => IdPrice {
                    id: id.to_string(),
                    provider: provider.to_string(),
                    rate_version: version,
                    micro_usd,
                    priced: true,
                    reason: String::new(),
                    usage: *usage,
                },
                Err(e) => IdPrice {
                    id: id.to_string(),
                    provider: provider.to_string(),
                    rate_version: version,
                    micro_usd: 0,
                    priced: false,
                    reason: format!("RateTable cost refused: {e}"),
                    usage: *usage,
                },
            };
        }
    }
    IdPrice {
        id: id.to_string(),
        provider: provider.to_string(),
        rate_version: String::new(),
        micro_usd: 0,
        priced: false,
        reason: format!(
            "no RateTable for {} in the committed rate dir",
            if id.starts_with(&format!("{provider}/")) {
                id.to_string()
            } else {
                format!("{provider}/{id}")
            }
        ),
        usage: *usage,
    }
}

/// Price every id total. The provider comes from the first dispatch cell
/// naming that id.
pub fn price_all(
    registry: &RateRegistry,
    report: &FoldReport,
    map: &BTreeMap<String, DispatchRef>,
) -> Vec<IdPrice> {
    let mut providers: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in map.values() {
        if !entry.mdl.is_empty() {
            providers
                .entry(entry.mdl.as_str())
                .or_insert(entry.provider.as_str());
            if let Some((_, short)) = entry.mdl.rsplit_once('/') {
                providers.entry(short).or_insert(entry.provider.as_str());
            }
        }
    }
    report
        .totals
        .iter()
        .map(|(id, usage)| {
            let provider = providers.get(id.as_str()).copied().unwrap_or("");
            price_one(registry, provider, id, usage)
        })
        .collect()
}

/// One bucket's token reconciliation against the provider's usage page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TokenReconcile {
    pub bucket: String,
    pub ours: i64,
    pub theirs: i64,
    pub within_5_percent: bool,
}

/// Compare our folded token buckets with the provider's own counts for the
/// same window. The comparison is in tokens, not dollars: the subscription
/// plan reports tokens and credits. Integer arithmetic - `|ours - theirs| * 100
/// <= 5 * |theirs|` - so no float touches the check. A provider bucket of zero
/// matches only a zero of ours: a share of nothing is not "within 5 percent".
pub fn reconcile_tokens(ours: &CellUsage, theirs: &CellUsage) -> Vec<TokenReconcile> {
    let rows = [
        ("input", ours.input, theirs.input),
        ("output", ours.output, theirs.output),
        ("cache_read", ours.cache_read, theirs.cache_read),
        ("cache_write", ours.cache_write, theirs.cache_write),
    ];
    rows.iter()
        .map(|(bucket, ours, theirs)| {
            let within = if *theirs == 0 {
                *ours == 0
            } else {
                (((*ours as i128) - (*theirs as i128)).abs() * 100) <= 5 * (*theirs as i128).abs()
            };
            TokenReconcile {
                bucket: bucket.to_string(),
                ours: *ours,
                theirs: *theirs,
                within_5_percent: within,
            }
        })
        .collect()
}

/// Plan credits from the published rule
/// `credits = (input x input_multiplier + cached x cached_multiplier + output x output_multiplier) / 10,000`,
/// answered in MICRO-credits (1 credit = 1,000,000). The multipliers are
/// micro-units too (`4.6` -> `4_600_000`), so the whole rule is integer:
/// `micro_credits = tokens * micro_multiplier / 10_000`, rounded half away
/// from zero.
pub fn credits_micro(
    u: &CellUsage,
    input_multiplier: i64,
    cached_multiplier: i64,
    output_multiplier: i64,
) -> Result<i64, String> {
    let num = (u.input as i128) * (input_multiplier as i128)
        + (u.cache_read as i128) * (cached_multiplier as i128)
        + (u.output as i128) * (output_multiplier as i128);
    let den: u128 = 10_000;
    let neg = num < 0;
    let n = num.unsigned_abs();
    let q = (n + den / 2) / den;
    let signed = i64::try_from(q).map_err(|_| "credits overflow".to_string())?;
    Ok(if neg { -signed } else { signed })
}

/// Write the folded cells into an iotadb `Lorelake` count face and seal it.
/// Returns the number of count cells written.
pub fn write_count_face(dir: &Path, cells: &BTreeMap<CellKey, CellUsage>) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut lake = match iotadb::load_from_dir(64 * 1024, 256 * 1024, 1024 * 1024, dir)
        .map_err(|e| format!("iotadb load_from_dir: {e}"))?
    {
        Some(lake) => lake,
        None => iotadb::Lorelake::new(64 * 1024, 256 * 1024, 1024 * 1024),
    };
    let mut written = 0usize;
    // Per-id totals are ACCUMULATED across cells first: a `put` per cell is
    // last-cell-wins, and two dispatches on one id would leave only the later
    // one's tokens on the count face.
    let mut per_id: BTreeMap<&str, CellUsage> = BTreeMap::new();
    for (_, _, id) in cells.keys() {
        per_id.entry(id.as_str()).or_default();
    }
    for ((dispatch, lane, id), u) in cells {
        let key = format!("{dispatch}|{lane}|{id}");
        for (dim, value) in [
            (dims::DISPATCH_MODEL_INPUT, u.input),
            (dims::DISPATCH_MODEL_OUTPUT, u.output),
            (dims::DISPATCH_MODEL_CACHE_READ, u.cache_read),
            (dims::DISPATCH_MODEL_CACHE_WRITE, u.cache_write),
            (dims::DISPATCH_MODEL_REASONING, u.reasoning),
        ] {
            let v = value as f64;
            lake.counts.put(
                (dim.to_string(), key.clone()),
                iotadb::ontology::CountStat {
                    sum: v,
                    sum_sq: v * v,
                    n: if dim == dims::DISPATCH_MODEL_INPUT {
                        u.responses
                    } else {
                        0
                    },
                },
            );
            written += 1;
        }
        let total = per_id.get_mut(id.as_str()).expect("seeded from the cells");
        total.input = total.input.saturating_add(u.input);
        total.output = total.output.saturating_add(u.output);
        total.responses = total.responses.saturating_add(u.responses);
    }
    for (id, u) in per_id {
        let v = u.input as f64;
        lake.counts.put(
            (dims::MODEL_INPUT.to_string(), id.to_string()),
            iotadb::ontology::CountStat {
                sum: v,
                sum_sq: v * v,
                n: u.responses,
            },
        );
        let v = u.output as f64;
        lake.counts.put(
            (dims::MODEL_OUTPUT.to_string(), id.to_string()),
            iotadb::ontology::CountStat {
                sum: v,
                sum_sq: v * v,
                n: u.responses,
            },
        );
        written += 2;
    }
    iotadb::seal_to_dir(&lake, dir).map_err(|e| format!("iotadb seal: {e}"))?;
    Ok(written)
}

/// Read the count face back: `(dim, key) -> sum`.
pub fn read_count_face(dir: &Path) -> Result<BTreeMap<(String, String), f64>, String> {
    let lake = iotadb::load_from_dir(64 * 1024, 256 * 1024, 1024 * 1024, dir)
        .map_err(|e| format!("iotadb load_from_dir: {e}"))?
        .ok_or_else(|| format!("{}: no lake after the seal", dir.display()))?;
    Ok(lake
        .counts
        .iter()
        .map(|(k, v)| (k.clone(), v.sum))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> BTreeMap<String, DispatchRef> {
        let mut m = BTreeMap::new();
        m.insert(
            "pi:s1".into(),
            DispatchRef {
                dispatch: "ctx_a".into(),
                lane: "lane-1".into(),
                item: "576".into(),
                mdl: "zai/glm-5.4".into(),
                runtime: "pi".into(),
                provider: "zai".into(),
            },
        );
        m.insert(
            "pi:s2".into(),
            DispatchRef {
                dispatch: "ctx_b".into(),
                lane: "lane-2".into(),
                item: "576".into(),
                mdl: "zai/glm-5.3-flash".into(),
                runtime: "pi".into(),
                provider: "zai".into(),
            },
        );
        m
    }

    fn stream() -> String {
        [
            r#"{"schema":"telos.session.v1","seq":1,"source":"pi","session":"s1","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":1000,"output":100,"cache_read":200,"cache_write":50,"reasoning":10}}"#,
            r#"{"schema":"telos.session.v1","seq":2,"source":"pi","session":"s1","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":500,"output":50}}"#,
            r#"{"schema":"telos.session.v1","seq":3,"source":"pi","session":"s2","kind":"meta","text":"usage","model":"zai/glm-5.3-flash","usage":{"input":10,"output":0}}"#,
            r#"{"schema":"telos.session.v1","seq":4,"source":"pi","session":"s3","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":7,"output":3}}"#,
            r#"not json"#,
        ]
        .join("\n")
    }

    #[test]
    fn fold_is_exact_and_counts_malformed_and_session_less() {
        let r = fold(&stream(), &map()).unwrap();
        assert_eq!(r.records, 5);
        assert_eq!(r.malformed, 1);
        assert_eq!(r.usage_records, 4);
        assert_eq!(r.sessions, 3);
        assert_eq!(r.session_less, vec!["pi:s3".to_string()]);
        let a = r
            .cells
            .get(&("ctx_a".into(), "lane-1".into(), "zai/glm-5.4".into()))
            .unwrap();
        assert_eq!(a.input, 1500);
        assert_eq!(a.output, 150);
        assert_eq!(a.cache_read, 200);
        assert_eq!(a.cache_write, 50);
        assert_eq!(a.reasoning, 10);
        assert_eq!(a.responses, 2);
        // s2 folded input 10 with output 0: it has a usage line, not both counts.
        let b = r
            .cells
            .get(&("ctx_b".into(), "lane-2".into(), "zai/glm-5.3-flash".into()))
            .unwrap();
        assert!(!b.has_both_counts());
        assert_eq!(r.dispatches_with_usage(&map()), 2);
        let both = r.cells.values().filter(|c| c.has_both_counts()).count();
        assert_eq!(both, 1);
    }

    fn table(input: i64, output: i64) -> RateTable {
        RateTable {
            version: "test-1".into(),
            currency: "USD".into(),
            input,
            output,
            reasoning: output,
            cache_read: 0,
            cache_write: 0,
            tiers: vec![],
            effective_from: "2026-12-16".into(),
        }
    }

    #[test]
    fn price_is_the_integer_rate_engine_and_absent_ids_are_named() {
        let mut reg = RateRegistry::new();
        reg.insert("zai", "zai/glm-5.4", table(400_000, 1_200_000))
            .unwrap();
        let u = CellUsage {
            input: 1_000_000,
            output: 100_000,
            ..Default::default()
        };
        let p = price_one(&reg, "zai", "zai/glm-5.4", &u);
        assert!(p.priced);
        // 1M * 0.4 + 0.1M * 1.2 = 400_000 + 120_000
        assert_eq!(p.micro_usd, 520_000);
        assert_eq!(p.rate_version, "test-1");
        // Absent: zero, named, never a neighbour's rate. The id is a listed pool
        // id, but this registry has no table for it.
        let r = price_one(&reg, "zai", "zai/glm-5.3", &u);
        assert!(!r.priced);
        assert_eq!(r.micro_usd, 0);
        assert!(r.reason.contains("no RateTable"));
    }

    #[test]
    fn an_all_zero_table_is_recorded_as_the_zero_row_trap() {
        let mut reg = RateRegistry::new();
        reg.insert("zai", "zai/glm-5.4", table(0, 0)).unwrap();
        let p = price_one(&reg, "zai", "zai/glm-5.4", &CellUsage::default());
        assert!(!p.priced);
        assert_eq!(p.micro_usd, 0);
        assert!(p.reason.contains("zero-row trap"));
    }

    #[test]
    fn price_all_takes_the_provider_from_the_join_map() {
        let mut reg = RateRegistry::new();
        reg.insert("zai", "zai/glm-5.4", table(400_000, 1_200_000))
            .unwrap();
        let r = fold(&stream(), &map()).unwrap();
        let prices = price_all(&reg, &r, &map());
        let p = prices.iter().find(|p| p.id == "zai/glm-5.4").unwrap();
        assert!(p.priced, "{}", p.reason);
        assert_eq!(p.provider, "zai");
        // The id with no table stays named, not zero-priced silently.
        let q = prices.iter().find(|p| p.id == "zai/glm-5.3-flash").unwrap();
        assert!(!q.priced);
    }

    #[test]
    fn the_orca_session_id_in_the_preamble_text_is_a_second_join_key() {
        let mut m = BTreeMap::new();
        m.insert(
            "orca:11111111-2222-3333-4444-555555555555".into(),
            DispatchRef {
                dispatch: "ctx_c".into(),
                lane: "lane-3".into(),
                item: "576".into(),
                mdl: "zai/glm-5.4".into(),
                runtime: "pi".into(),
                provider: "zai".into(),
            },
        );
        let s = [
            r#"{"source":"pi","session":"s4","role":"user","kind":"text","text":"You are a dispatched worker. Your Orca session ID is: orca_session_id:11111111-2222-3333-4444-555555555555"}"#,
            r#"{"source":"pi","session":"s4","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":3,"output":4}}"#,
        ]
        .join("\n");
        let r = fold(&s, &m).unwrap();
        assert_eq!(r.joined_by_orca_session, 1);
        let c = r
            .cells
            .get(&("ctx_c".into(), "lane-3".into(), "zai/glm-5.4".into()))
            .unwrap();
        assert_eq!((c.input, c.output), (3, 4));
    }

    #[test]
    fn credits_follow_the_published_rule_in_integers() {
        let u = CellUsage {
            input: 1_000_000,
            cache_read: 1_000_000,
            output: 1_000_000,
            ..Default::default()
        };
        // (1M x 4.6 + 1M x 1.1 + 1M x 16) / 10,000 = 2_170 credits
        let c = credits_micro(&u, 4_600_000, 1_100_000, 16_000_000).unwrap();
        assert_eq!(c, 2_170_000_000, "micro-credits");
        // A tenth of the multipliers halves it exactly.
        let half = credits_micro(&u, 2_300_000, 550_000, 8_000_000).unwrap();
        assert_eq!(half, 1_085_000_000);
    }

    #[test]
    fn token_reconciliation_is_integer_and_zero_safe() {
        let ours = CellUsage {
            input: 105,
            output: 100,
            cache_read: 0,
            cache_write: 9,
            ..Default::default()
        };
        let theirs = CellUsage {
            input: 100,
            output: 100,
            cache_read: 0,
            cache_write: 0,
            ..Default::default()
        };
        let rows = reconcile_tokens(&ours, &theirs);
        let get = |b: &str| {
            rows.iter()
                .find(|r| r.bucket == b)
                .unwrap()
                .within_5_percent
        };
        assert!(get("input"), "5 of 100 is exactly the edge");
        assert!(get("output"));
        assert!(get("cache_read"), "0 matches 0");
        assert!(!get("cache_write"), "9 against 0 is not within 5 percent");
    }

    #[test]
    fn coverage_counts_dispatches_not_cells() {
        // Two dispatches examined; ctx_a carries two usage lines, both with both
        // counts, ctx_b carries only an input line. Cells with both counts = 2
        // over 2 dispatches would read 100 percent met; the dispatch rule is 1
        // of 2 = 50 percent, NOT met.
        let s = [
            r#"{"source":"pi","session":"s1","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":100,"output":10}}"#,
            r#"{"source":"pi","session":"s1","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":50,"output":5}}"#,
            r#"{"source":"pi","session":"s2","kind":"meta","text":"usage","model":"zai/glm-5.3-flash","usage":{"input":7,"output":0}}"#,
        ]
        .join("\n");
        let m = map();
        let r = fold(&s, &m).unwrap();
        assert_eq!(r.cells.len(), 2);
        assert_eq!(r.dispatches_examined(&m), 2);
        assert_eq!(r.dispatches_with_both_counts(&m), 1);
        let pct =
            (r.dispatches_with_both_counts(&m) as f64) * 100.0 / (r.dispatches_examined(&m) as f64);
        assert!(pct < 95.0, "{pct} must not read met");
        // The 200 percent case: 2 cells over 1 dispatch can only count once.
        let one: BTreeMap<String, DispatchRef> = m
            .iter()
            .filter(|(k, _)| k.as_str() == "pi:s1")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(r.dispatches_examined(&one), 1);
        assert_eq!(r.dispatches_with_both_counts(&one), 1);
    }

    #[test]
    fn the_count_face_accumulates_one_id_across_cells() {
        let dir = std::env::temp_dir().join(format!("item576-cost-acc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let s = [
            r#"{"source":"pi","session":"s1","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":100,"output":1}}"#,
            r#"{"source":"pi","session":"s2","kind":"meta","text":"usage","model":"zai/glm-5.4","usage":{"input":50,"output":2}}"#,
        ]
        .join("\n");
        let r = fold(&s, &map()).unwrap();
        write_count_face(&dir, &r.cells).unwrap();
        let back = read_count_face(&dir).unwrap();
        // Two cells, one id: last-cell-wins would read 50.
        assert_eq!(
            back[&(dims::MODEL_INPUT.to_string(), "zai/glm-5.4".to_string())],
            150.0
        );
        assert_eq!(
            back[&(dims::MODEL_OUTPUT.to_string(), "zai/glm-5.4".to_string())],
            3.0
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn count_face_round_trips_exact_integers() {
        let dir = std::env::temp_dir().join(format!("item576-cost-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = fold(&stream(), &map()).unwrap();
        let written = write_count_face(&dir, &r.cells).unwrap();
        assert_eq!(written, r.cells.len() * 7);
        let back = read_count_face(&dir).unwrap();
        let key = "ctx_a|lane-1|zai/glm-5.4";
        assert_eq!(
            back[&(dims::DISPATCH_MODEL_INPUT.to_string(), key.to_string())],
            1500.0
        );
        assert_eq!(
            back[&(dims::DISPATCH_MODEL_OUTPUT.to_string(), key.to_string())],
            150.0
        );
        assert_eq!(
            back[&(dims::DISPATCH_MODEL_CACHE_READ.to_string(), key.to_string())],
            200.0
        );
        assert_eq!(
            back[&(dims::MODEL_INPUT.to_string(), "zai/glm-5.4".to_string())],
            1500.0
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
