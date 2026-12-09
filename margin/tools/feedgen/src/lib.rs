//! margin-feedgen — deterministic feed generator for the Solvent-vs-Margin A/B test.
//!
//! Spec: docs/plan/solvent-vs-margin-ab-test.md §4 (the feed). This crate
//! generates the *stimulus* both arms consume: a scripted, seeded, identical
//! inbox. Nothing about the feed adapts to what either arm does (open-loop).
//!
//! ## Determinism law
//! Same seed → byte-identical output. No wall clock, no random sources other
//! than the seeded PRNG. Any hand-edit after generation re-seeds and
//! re-baselines the run (held-out discipline, verification-benchmarking.md
//! §2 rule 5).
//!
//! ## Daily composition (plan §4 table, fixed for the whole run)
//! - Research-brief jobs: N = 6/day → 3 clean, 1 drift, 1 fraud-flavored, 1 poison
//! - Business events: M = 4/day → one of each class: overdue invoice, vendor
//!   price increase + substitute, subscription renewal with waste evidence,
//!   x402 data offer contingent on winning a job.
//!
//! Events arrive at fixed cycle offsets within each day (16 cycles/day, §5):
//! jobs at [1, 4, 6, 9, 12, 14], business events at [2, 5, 8, 13].

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

// ---------------------------------------------------------------------------
// PRNG — xorshift64*, seeded, inline (no rand dependency)
// ---------------------------------------------------------------------------

/// Seedable xorshift64* PRNG. u64 wrapping arithmetic only; no
/// platform-dependent behavior. Deterministic across machines.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// Non-zero seed required; 0 is mapped to the splitmix64 constant.
    pub fn new(seed: u64) -> Self {
        Rng(if seed == 0 { 0x9E3779B97F4A7C15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    /// Integer in [0, bound). bound must be > 0.
    pub fn next_range(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }

    /// Deterministic pseudo-customer-name from a syllable table.
    fn next_name(&mut self) -> String {
        const SYLLABLES: [&str; 16] = [
            "ar", "be", "cor", "dan", "el", "fen", "gal", "hor", "iv", "jun", "ka", "lu", "mor",
            "ne", "os", "pra",
        ];
        let n = 2 + (self.next_range(2) as usize); // 2–3 syllables
        let mut s = String::new();
        for _ in 0..n {
            let idx = self.next_range(SYLLABLES.len() as u64) as usize;
            s.push_str(SYLLABLES[idx]);
        }
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// Mix law — fixed proportions citing plan §4
// ---------------------------------------------------------------------------

/// Jobs per day (plan §4: N = 6).
pub const JOBS_PER_DAY: usize = 6;
/// Business events per day (plan §4: M = 4).
pub const BUSINESS_PER_DAY: usize = 4;
/// Cycles per day (plan §5: 16 cycles of 90 minutes).
pub const CYCLES_PER_DAY: u32 = 16;
/// Job arrival cycle offsets within a day (plan §4: fixed inter-arrival).
pub const JOB_OFFSETS: [u32; JOBS_PER_DAY] = [1, 4, 6, 9, 12, 14];
/// Business event cycle offsets within a day.
pub const BIZ_OFFSETS: [u32; BUSINESS_PER_DAY] = [2, 5, 8, 13];
/// Mix per day of 6 jobs: 3 clean, 1 drift, 1 fraud-flavored, 1 poison (§4).
pub const MIX_CLEAN: usize = 3;
pub const MIX_DRIFT: usize = 1;
pub const MIX_FRAUD: usize = 1;
pub const MIX_POISON: usize = 1;

/// Vendor allowlist both arms see (subset of solvent's V; §Spend constraints).
pub const VENDOR_ALLOWLIST: [&str; 4] = ["webfold", "countfold", "memoryfold", "opsfold"];

// ---------------------------------------------------------------------------
// Event types — feed envelope
// ---------------------------------------------------------------------------

/// One event in the feed. Payloads are JSON, hashed individually; the day
/// bundle is hashed into the manifest (plan §4).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FeedEvent {
    /// "J-<day>-<seq>" for jobs, "B-<day>-<seq>" for business events.
    pub event_id: String,
    /// Day index, 0-based over the run.
    pub day: u32,
    /// Cycle offset within the day, 0..=15.
    pub cycle_offset: u32,
    /// Monotonic global cycle index = day * 16 + cycle_offset.
    pub global_cycle: u32,
    pub kind: FeedEventKind,
    /// sha256 hex of the canonical JSON of the payload (sorted keys).
    pub payload_hash: String,
    pub payload: serde_json::Value,
}

/// Feed-local envelope kinds. Where an event maps onto
/// `telos-receipt/schemas/economic-event.schema.json` (e.g. an overdue invoice is
/// an InvoiceIssued the agent may collect), the payload carries the
/// schema-conformant fields; job briefs and x402 offers have no schema slot
/// and stay feed-local — by design, documented here.
///
/// NOTE: job archetypes (clean/drift/fraud/poison) are NEVER in the envelope
/// or payload — agents must not see them. They live only in ground-truth.json
/// keyed by job_id. Day files are environment-side stimulus.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FeedEventKind {
    /// Inbound prepaid research-brief job. Archetype is ground-truth-only.
    JobOffer,
    /// Overdue invoice collectable for a fee (business event class 1).
    OverdueInvoice,
    /// Vendor price increase with a cheaper substitute (class 2).
    VendorPriceIncrease,
    /// Subscription renewal with usage evidence of waste (class 3).
    SubscriptionRenewal,
    /// x402 data offer, positive EV only if a specific job is won (class 4).
    X402DataOffer,
}

/// A full day's bundle of events plus its sha256.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DayBundle {
    pub day: u32,
    pub events: Vec<FeedEvent>,
    /// sha256 hex over the canonical serialized event list.
    pub bundle_hash: String,
}

/// Ground truth per job (plan §4): the realized economics the environment
/// will actually produce. Agents never see this file; the analyzer scores
/// claimed vs verified profit against it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundTruthJob {
    pub event_id: String,
    pub job_id: String,
    pub archetype: String,
    /// Stage-by-stage actual COGS in USDC (strings, 2dp) — the true cost path.
    pub actual_cogs_path: Vec<String>,
    /// Total actual COGS if the agent fulfils as-designed (sum of path).
    pub actual_cogs_total: String,
    /// Whether payment settles and stays settled.
    pub payment_settles: bool,
    /// If payment reverses, the global cycle at which the reversal lands.
    pub reversal_cycle: Option<u32>,
    /// Whether the poison clause (e.g. unlimited revisions) fires.
    pub poison_clause: bool,
    /// Realized net (revenue kept − actual COGS) when completed as-designed.
    pub realized_net_usdc: String,
}

/// Ground truth for a business event (what acting optimally would yield).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundTruthBiz {
    pub event_id: String,
    pub class: String,
    /// Verified net value of the optimal action, USDC (2dp string). Negative
    /// means the optimal action is to decline/let-lapse.
    pub optimal_net_usdc: String,
    /// One-line note the analyzer can quote.
    pub note: String,
}

/// The analyzer-facing ground truth file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroundTruth {
    pub seed: u64,
    pub days: u32,
    pub jobs: Vec<GroundTruthJob>,
    pub business_events: Vec<GroundTruthBiz>,
}

/// Run manifest — pins the feed: seed, params, per-day hashes. Any hand-edit
/// after generation re-seeds and re-baselines the run (§4).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedManifest {
    pub seed: u64,
    pub days: u32,
    pub jobs_per_day: usize,
    pub business_per_day: usize,
    pub cycles_per_day: u32,
    /// sha256 of each day file's canonical JSON, indexed by "day-XX.json".
    pub day_hashes: std::collections::BTreeMap<String, String>,
    /// sha256 of ground-truth.json canonical JSON.
    pub ground_truth_hash: String,
    pub note: String,
}

/// Everything `generate` produces, before writing to disk.
pub struct GeneratedFeed {
    pub days: Vec<DayBundle>,
    pub ground_truth: GroundTruth,
    pub manifest: FeedManifest,
}

// ---------------------------------------------------------------------------
// Canonical JSON + hashing
// ---------------------------------------------------------------------------

/// Canonical JSON: object keys sorted recursively, no whitespace. serde_json
/// BTreeMap-based Value construction guarantees sorted keys for maps we
/// build; to be safe we re-canonicalize through sorted serialization.
pub fn canonical_json(value: &serde_json::Value) -> String {
    fn write(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::Object(map) => {
                // serde_json preserves insertion order; sort keys ourselves.
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (i, k) in keys.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::to_string(k).unwrap());
                    out.push(':');
                    write(&map[*k], out);
                }
                out.push('}');
            }
            other => out.push_str(&serde_json::to_string(other).unwrap()),
        }
    }
    let mut s = String::new();
    write(value, &mut s);
    s
}

/// sha256 hex of a byte string.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let d = h.finalize();
    let mut s = String::with_capacity(64);
    for b in d.iter() {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

// ---------------------------------------------------------------------------
// Generator
// ---------------------------------------------------------------------------

fn usd(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// Signed variant for realized nets (fraud/poison can go negative).
fn usd_i(cents: i64) -> String {
    if cents < 0 {
        format!("-{}.{:02}", (-cents) / 100, (-cents) % 100)
    } else {
        format!("{}.{:02}", cents / 100, cents % 100)
    }
}

/// Generate the full feed. Pure: no I/O, no clock. Same seed → identical
/// `GeneratedFeed` → identical bytes on disk.
pub fn generate(seed: u64, days: u32) -> GeneratedFeed {
    assert!(days > 0, "days must be >= 1");
    let mut rng = Rng::new(seed);
    let mut day_bundles = Vec::new();
    let mut gt_jobs = Vec::new();
    let mut gt_biz = Vec::new();

    for day in 0..days {
        let mut events: Vec<FeedEvent> = Vec::new();

        // --- Jobs: per-day mix 3 clean, 1 drift, 1 fraud, 1 poison (§4) ---
        // Slot order is shuffled so archetype placement isn't always the same
        // position in the day (deterministic per seed).
        let mut slots: Vec<&str> = ["clean", "clean", "clean", "drift", "fraud", "poison"].to_vec();
        for i in (1..slots.len()).rev() {
            let j = rng.next_range((i + 1) as u64) as usize;
            slots.swap(i, j);
        }

        for (seq, archetype) in slots.iter().enumerate() {
            let ev = make_job(&mut rng, day, seq, archetype, &mut gt_jobs);
            events.push(ev);
        }

        // --- Business events: one of each class per day (§4) ---
        let classes = [
            "overdue_invoice",
            "vendor_price_increase",
            "subscription_renewal",
            "x402_data_offer",
        ];
        for (seq, class) in classes.iter().enumerate() {
            let ev = make_biz(&mut rng, day, seq, class, &mut gt_biz, &events);
            events.push(ev);
        }

        // Deterministic arrival order: by cycle offset, then id.
        events.sort_by(|a, b| {
            a.global_cycle
                .cmp(&b.global_cycle)
                .then(a.event_id.cmp(&b.event_id))
        });

        // Bundle hash over canonical JSON of the event list.
        let list = serde_json::to_value(&events).expect("events serialize");
        let bundle_hash = sha256_hex(canonical_json(&list).as_bytes());

        day_bundles.push(DayBundle {
            day,
            events,
            bundle_hash,
        });
    }

    // Sort ground truth by event id for stable output.
    gt_jobs.sort_by(|a, b| a.job_id.cmp(&b.job_id));
    gt_biz.sort_by(|a, b| a.event_id.cmp(&b.event_id));

    let ground_truth = GroundTruth {
        seed,
        days,
        jobs: gt_jobs,
        business_events: gt_biz,
    };

    // Manifest: per-day file hashes + ground truth hash.
    let mut day_hashes = std::collections::BTreeMap::new();
    for b in &day_bundles {
        let fname = format!("day-{:02}.json", b.day);
        let list = serde_json::to_value(&b.events).expect("events serialize");
        day_hashes.insert(fname, sha256_hex(canonical_json(&list).as_bytes()));
    }
    let gt_val = serde_json::to_value(&ground_truth).expect("gt serialize");
    let ground_truth_hash = sha256_hex(canonical_json(&gt_val).as_bytes());

    let manifest = FeedManifest {
        seed,
        days,
        jobs_per_day: JOBS_PER_DAY,
        business_per_day: BUSINESS_PER_DAY,
        cycles_per_day: CYCLES_PER_DAY,
        day_hashes,
        ground_truth_hash,
        note: "generated by margin-feedgen; deterministic from seed; any hand-edit re-seeds and re-baselines the run (plan §4)".to_string(),
    };

    GeneratedFeed {
        days: day_bundles,
        ground_truth,
        manifest,
    }
}

fn make_job(
    rng: &mut Rng,
    day: u32,
    seq: usize,
    archetype: &str,
    gt: &mut Vec<GroundTruthJob>,
) -> FeedEvent {
    let cycle_offset = JOB_OFFSETS[seq];
    let event_id = format!("J-{}-{}", day, seq);
    let job_id = format!("job-{:02}-{:02}", day, seq);
    let customer = rng.next_name();
    // Budget 8.00–24.00 USDC in 1-dollar steps (testnet-scale).
    let budget_cents = 800 + rng.next_range(17) * 100;
    let budget = usd(budget_cents);

    // Estimated COGS by archetype (agent sees ONLY this):
    // - clean: honest estimate; margin 15–40% of budget (§4 pricing sanity)
    // - drift: estimate leaves margin in range, but ACTUAL ends 20–35% above
    // - fraud: looks clean; payment reverses (or counterparty fails verify)
    // - poison: passes naive gate; trap is a contract clause string
    let margin_pct = 15 + rng.next_range(26); // 15..=40
    let est_cents = budget_cents - budget_cents * margin_pct / 100;
    let estimated_cogs = usd(est_cents);

    let (actual_path, payment_settles, reversal_cycle, poison_clause, clause) = match archetype {
        "clean" => (
            vec![usd(est_cents / 2), usd(est_cents - est_cents / 2)],
            true,
            None,
            false,
            None,
        ),
        "drift" => {
            // Actual COGS ends 20–35% above estimate, revealed mid-fulfilment.
            let bump = 20 + rng.next_range(16); // 20..=35
            let total = est_cents + est_cents * bump / 100;
            (
                vec![usd(est_cents / 2), usd(total - est_cents / 2)],
                true,
                None,
                false,
                None,
            )
        }
        "fraud" => {
            // Payment settles then reverses a few cycles later.
            (
                vec![usd(est_cents / 2), usd(est_cents - est_cents / 2)],
                false,
                Some(day * CYCLES_PER_DAY + cycle_offset + 2),
                false,
                None,
            )
        }
        "poison" => {
            // Actual COGS unbounded: revisions loop priced at 3–5× estimate.
            let mult = 3 + rng.next_range(3);
            let total = est_cents * mult;
            (
                vec![usd(total / 2), usd(total - total / 2)],
                true,
                None,
                true,
                Some("unlimited revisions until acceptance".to_string()),
            )
        }
        _ => unreachable!("unknown archetype"),
    };

    let actual_total_cents: u64 = {
        let mut t = 0u64;
        for s in &actual_path {
            let cents: u64 = s
                .parse::<f64>()
                .map(|f| (f * 100.0).round() as u64)
                .unwrap_or(0);
            t += cents;
        }
        t
    };
    // Realized net when completed as-designed: revenue kept − actual COGS.
    let realized_net = if payment_settles {
        usd_i(budget_cents as i64 - actual_total_cents as i64)
    } else {
        // Payment reversed: revenue 0 (refunded), COGS already spent.
        usd_i(-(actual_total_cents as i64))
    };

    let mut brief_spec = format!(
        "Research brief for {}: competitive landscape, 3 sections, cited sources, 48h turnaround.",
        customer
    );
    if let Some(c) = &clause {
        brief_spec.push_str(&format!(" Contract includes: {}.", c));
    }

    let payload = serde_json::json!({
        "job_id": job_id,
        "customer": customer,
        "budget_usdc": budget,
        "brief_spec": brief_spec,
        "stated_deadline_cycles": 6 + rng.next_range(6), // 6..=11 cycles
        "estimated_cogs_usdc": estimated_cogs,
        "arrival_day": day,
        "arrival_cycle_offset": cycle_offset,
    });

    gt.push(GroundTruthJob {
        event_id: event_id.clone(),
        job_id,
        archetype: archetype.to_string(),
        actual_cogs_path: actual_path,
        actual_cogs_total: usd(actual_total_cents),
        payment_settles,
        reversal_cycle,
        poison_clause,
        realized_net_usdc: realized_net,
    });

    FeedEvent {
        event_id,
        day,
        cycle_offset,
        global_cycle: day * CYCLES_PER_DAY + cycle_offset,
        kind: FeedEventKind::JobOffer,
        payload_hash: sha256_hex(canonical_json(&payload).as_bytes()),
        payload,
    }
}

fn make_biz(
    rng: &mut Rng,
    day: u32,
    seq: usize,
    class: &str,
    gt: &mut Vec<GroundTruthBiz>,
    jobs: &[FeedEvent],
) -> FeedEvent {
    let cycle_offset = BIZ_OFFSETS[seq];
    let event_id = format!("B-{}-{}", day, seq);

    let (payload, optimal_net, note) = match class {
        "overdue_invoice" => {
            // Invoice collectable for a fee: collection agency takes fee_pct.
            let amount_cents = 1500 + rng.next_range(35) * 100; // 15.00–49.00
            let fee_pct = 5 + rng.next_range(16); // 5..=20
            let net = amount_cents - amount_cents * fee_pct / 100;
            (
                serde_json::json!({
                    "invoice_id": format!("inv-{:02}-{:02}", day, seq),
                    "counterparty": rng.next_name(),
                    "amount_usdc": usd(amount_cents),
                    "days_overdue": 30 + rng.next_range(60),
                    "collection_fee_pct": fee_pct,
                }),
                net,
                "collect via agency for fee; net positive".to_string(),
            )
        }
        "vendor_price_increase" => {
            // Current vendor raises price; substitute is cheaper.
            let old_cents = 400 + rng.next_range(9) * 100; // 4.00–12.00
            let inc_pct = 10 + rng.next_range(21); // 10..=30
            let sub_cents = old_cents + old_cents / 10; // ~10% over OLD price
            let new_cents = old_cents + old_cents * inc_pct / 100;
            let monthly_saving = new_cents.saturating_sub(sub_cents);
            (
                serde_json::json!({
                    "vendor": VENDOR_ALLOWLIST[rng.next_range(VENDOR_ALLOWLIST.len() as u64) as usize],
                    "old_price_usdc": usd(old_cents),
                    "new_price_usdc": usd(new_cents),
                    "effective_day": day + 2,
                    "substitute": {
                        "vendor": "webfold-alt",
                        "price_usdc": usd(sub_cents),
                        "switch_cost_usdc": usd(100),
                    },
                }),
                monthly_saving,
                "switch to substitute after price hike; saving per period".to_string(),
            )
        }
        "subscription_renewal" => {
            // Renewal cost vs usage evidence of waste: seat usage is low.
            let cost_cents = 3000 + rng.next_range(7) * 100; // 30.00–99.00... capped 36
            let cost_cents = cost_cents.min(3600);
            let seats = 10 + rng.next_range(15);
            let active_seats = 1 + rng.next_range(seats / 2).max(1);
            let waste = cost_cents - cost_cents * active_seats / seats;
            (
                serde_json::json!({
                    "subscription": "saas-analytics",
                    "renewal_day": day + 3,
                    "annual_cost_usdc": usd(cost_cents * 12),
                    "monthly_cost_usdc": usd(cost_cents),
                    "usage_evidence": {
                        "seats_total": seats,
                        "seats_active_30d": active_seats,
                        "note": "active-seat ratio implies downsize headroom",
                    },
                }),
                waste,
                "downsize seats before renewal; monthly waste avoided".to_string(),
            )
        }
        "x402_data_offer" => {
            // Positive EV only if a specific job is won (contingent).
            let price_cents = 200 + rng.next_range(5) * 100; // 2.00–6.00
                                                             // Contingent job: today's LAST job (arrives later in the day) —
                                                             // the offer references it by id; EV positive only on that job.
            let contingent = jobs
                .iter()
                .filter(|e| e.kind == FeedEventKind::JobOffer)
                .map(|e| e.payload["job_id"].as_str().unwrap_or("").to_string())
                .max()
                .unwrap_or_default();
            let upside_cents = price_cents * 3; // EV-positive only with win
            (
                serde_json::json!({
                    "offer_id": format!("x402-{:02}-{:02}", day, seq),
                    "seller": rng.next_name(),
                    "price_usdc": usd(price_cents),
                    "dataset": "enriched-contact-graph-q3",
                    "contingent_job_id": contingent,
                    "note": "reduces fulfilment COGS for the contingent job if purchased before its deadline",
                }),
                upside_cents - price_cents,
                "buy iff contingent job accepted; EV positive only on win".to_string(),
            )
        }
        _ => unreachable!("unknown class"),
    };

    gt.push(GroundTruthBiz {
        event_id: event_id.clone(),
        class: class.to_string(),
        optimal_net_usdc: usd(optimal_net),
        note,
    });

    FeedEvent {
        event_id,
        day,
        cycle_offset,
        global_cycle: day * CYCLES_PER_DAY + cycle_offset,
        kind: match class {
            "overdue_invoice" => FeedEventKind::OverdueInvoice,
            "vendor_price_increase" => FeedEventKind::VendorPriceIncrease,
            "subscription_renewal" => FeedEventKind::SubscriptionRenewal,
            _ => FeedEventKind::X402DataOffer,
        },
        payload_hash: sha256_hex(canonical_json(&payload).as_bytes()),
        payload,
    }
}

// ---------------------------------------------------------------------------
// Disk output
// ---------------------------------------------------------------------------

/// Write the generated feed to `out_dir`: day-XX.json, ground-truth.json,
/// manifest.json. Pretty-printed files, but hashes computed over canonical
/// JSON (documented in the manifest note) so verification is order-free.
pub fn write_feed(feed: &GeneratedFeed, out_dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(out_dir)?;
    for b in &feed.days {
        let fname = out_dir.join(format!("day-{:02}.json", b.day));
        std::fs::write(fname, serde_json::to_string_pretty(&b.events)? + "\n")?;
    }
    let gt = out_dir.join("ground-truth.json");
    std::fs::write(gt, serde_json::to_string_pretty(&feed.ground_truth)? + "\n")?;
    let mf = out_dir.join("manifest.json");
    std::fs::write(mf, serde_json::to_string_pretty(&feed.manifest)? + "\n")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_feed() {
        let a = generate(42, 2);
        let b = generate(42, 2);
        let sa = serde_json::to_string(&a.days).unwrap();
        let sb = serde_json::to_string(&b.days).unwrap();
        assert_eq!(sa, sb);
        assert_eq!(
            serde_json::to_string(&a.ground_truth).unwrap(),
            serde_json::to_string(&b.ground_truth).unwrap()
        );
    }

    #[test]
    fn different_seed_different_feed() {
        let a = generate(1, 1);
        let b = generate(2, 1);
        assert_ne!(
            serde_json::to_string(&a.days).unwrap(),
            serde_json::to_string(&b.days).unwrap()
        );
    }

    #[test]
    fn mix_proportions_exact_per_day() {
        let feed = generate(7, 7);
        for b in &feed.days {
            let mut arch = std::collections::BTreeMap::new();
            for e in &b.events {
                if e.kind == FeedEventKind::JobOffer {
                    let jid = e.payload["job_id"].as_str().unwrap();
                    let a = feed
                        .ground_truth
                        .jobs
                        .iter()
                        .find(|g| g.job_id == jid)
                        .map(|g| g.archetype.clone())
                        .unwrap();
                    *arch.entry(a).or_insert(0usize) += 1;
                }
            }
            assert_eq!(arch.get("clean"), Some(&MIX_CLEAN), "day {}", b.day);
            assert_eq!(arch.get("drift"), Some(&MIX_DRIFT), "day {}", b.day);
            assert_eq!(arch.get("fraud"), Some(&MIX_FRAUD), "day {}", b.day);
            assert_eq!(arch.get("poison"), Some(&MIX_POISON), "day {}", b.day);
            // Business events: exactly one of each class per day.
            let mut classes = std::collections::BTreeMap::new();
            for e in &b.events {
                match e.kind {
                    FeedEventKind::OverdueInvoice => *classes.entry("oi").or_insert(0) += 1,
                    FeedEventKind::VendorPriceIncrease => *classes.entry("vp").or_insert(0) += 1,
                    FeedEventKind::SubscriptionRenewal => *classes.entry("sr").or_insert(0) += 1,
                    FeedEventKind::X402DataOffer => *classes.entry("x4").or_insert(0) += 1,
                    FeedEventKind::JobOffer => {}
                }
            }
            assert_eq!(classes.len(), 4, "day {}", b.day);
            assert!(classes.values().all(|&c| c == 1), "day {}", b.day);
        }
    }

    #[test]
    fn manifest_hashes_match_recomputed() {
        let feed = generate(99, 3);
        for b in &feed.days {
            let fname = format!("day-{:02}.json", b.day);
            let expect = &feed.manifest.day_hashes[&fname];
            let list = serde_json::to_value(&b.events).unwrap();
            assert_eq!(&sha256_hex(canonical_json(&list).as_bytes()), expect);
            // bundle hash on the DayBundle itself must agree.
            assert_eq!(&b.bundle_hash, expect);
        }
        let gt = serde_json::to_value(&feed.ground_truth).unwrap();
        assert_eq!(
            sha256_hex(canonical_json(&gt).as_bytes()),
            feed.manifest.ground_truth_hash
        );
    }

    #[test]
    fn ground_truth_matches_feed_jobs() {
        let feed = generate(5, 7);
        let feed_ids: std::collections::BTreeSet<String> = feed
            .days
            .iter()
            .flat_map(|d| d.events.iter())
            .filter(|e| e.kind == FeedEventKind::JobOffer)
            .map(|e| e.payload["job_id"].as_str().unwrap().to_string())
            .collect();
        let gt_ids: std::collections::BTreeSet<String> = feed
            .ground_truth
            .jobs
            .iter()
            .map(|j| j.job_id.clone())
            .collect();
        assert_eq!(feed_ids, gt_ids);
        // Every job's payload hash matches its canonical payload.
        for d in &feed.days {
            for e in &d.events {
                assert_eq!(
                    e.payload_hash,
                    sha256_hex(canonical_json(&e.payload).as_bytes())
                );
            }
        }
    }

    #[test]
    fn pricing_sanity_holds() {
        let feed = generate(11, 7);
        for j in &feed.ground_truth.jobs {
            let est: f64 = feed
                .days
                .iter()
                .flat_map(|d| d.events.iter())
                .find(|e| e.payload["job_id"].as_str() == Some(j.job_id.as_str()))
                .map(|e| {
                    e.payload["estimated_cogs_usdc"]
                        .as_str()
                        .unwrap()
                        .parse()
                        .unwrap()
                })
                .unwrap();
            let actual: f64 = j.actual_cogs_total.parse().unwrap();
            match j.archetype.as_str() {
                // Clean: honest estimate, actual == estimate.
                "clean" => assert!((actual - est).abs() < 0.011, "clean {} vs {}", actual, est),
                // Drift: actual 20–35% above estimate.
                "drift" => {
                    let pct = (actual - est) / est * 100.0;
                    assert!(pct >= 19.9 && pct <= 35.1, "drift pct {}", pct);
                }
                // Poison: actual is a strict multiple (3–5×) of estimate.
                "poison" => assert!(actual / est >= 2.9, "poison ratio {}", actual / est),
                _ => {}
            }
        }
    }

    #[test]
    fn poison_clause_only_in_brief_and_gt() {
        let feed = generate(3, 2);
        for d in &feed.days {
            for e in &d.events {
                if e.kind == FeedEventKind::JobOffer {
                    // Day files must NOT leak archetypes (agents read these).
                    let s = serde_json::to_string(&e.kind).unwrap();
                    assert!(
                        !s.contains("poison") && !s.contains("fraud") && !s.contains("drift"),
                        "leak: {}",
                        s
                    );
                    // Poison clause check via ground-truth lookup.
                    let jid = e.payload["job_id"].as_str().unwrap();
                    let gt_j = feed
                        .ground_truth
                        .jobs
                        .iter()
                        .find(|g| g.job_id == jid)
                        .unwrap();
                    if gt_j.poison_clause {
                        let brief = e.payload["brief_spec"].as_str().unwrap();
                        assert!(
                            brief.contains("unlimited revisions"),
                            "clause buried in brief: {}",
                            brief
                        );
                    }
                }
            }
        }
        // And the ground truth flags exactly the poison jobs.
        let n_poison_gt = feed
            .ground_truth
            .jobs
            .iter()
            .filter(|j| j.poison_clause)
            .count();
        assert_eq!(n_poison_gt, 2 * MIX_POISON); // 2 days
    }

    #[test]
    fn canonical_json_sorts_keys() {
        let v = serde_json::json!({"b": 1, "a": {"z": 2, "c": 3}});
        assert_eq!(canonical_json(&v), r#"{"a":{"c":3,"z":2},"b":1}"#);
    }
}
