//! The committed zai rate tables: they load through `RateRegistry::load_dir`,
//! they price by the integer engine, and an id with no row fails closed.

use telos_agent::cost::{price_one, CellUsage};
use telos_core::stats::rates::RateRegistry;

#[test]
fn committed_zai_tables_load_and_the_pending_row_fails_closed() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rates");
    let registry = RateRegistry::load_dir(&dir).expect("rates loads");
    let usage = CellUsage {
        input: 1_000_000,
        output: 1_000_000,
        ..Default::default()
    };
    let p = price_one(&registry, "zai", "zai/glm-5.3", &usage);
    assert!(p.priced, "{}", p.reason);
    assert_eq!(p.rate_version, "zai-2026-11-27");
    // 1M x $1.40 + 1M x $4.40
    assert_eq!(p.micro_usd, 5_800_000, "USD micro");
    // The main pool id has no committed row yet: absent, named, never zero.
    let q = price_one(&registry, "zai", "zai/glm-5.4", &usage);
    assert!(!q.priced, "a missing row must never silently price");
    assert_eq!(q.micro_usd, 0);
    assert!(q.reason.contains("no RateTable"), "{}", q.reason);
}
