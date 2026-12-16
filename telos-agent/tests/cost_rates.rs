//! The committed zai rate tables: they load through `RateRegistry::load_dir`,
//! they price by the integer engine, and an id with no row fails closed.

use telos_agent::cost::{price_one, CellUsage};
use telos_core::stats::rates::RateRegistry;

#[test]
fn committed_zai_tables_load_and_an_unlisted_id_fails_closed() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../rates");
    let registry = RateRegistry::load_dir(&dir).expect("rates loads");
    let usage = CellUsage {
        input: 1_000_000,
        output: 1_000_000,
        ..Default::default()
    };
    for id in ["zai/glm-5.4", "zai/glm-5.3"] {
        let p = price_one(&registry, "zai", id, &usage);
        assert!(p.priced, "{id}: {}", p.reason);
        assert_eq!(p.rate_version, "zai-2026-12-16");
        // 1M x $1.40 + 1M x $4.40
        assert_eq!(p.micro_usd, 5_800_000, "{id}: USD micro");
    }
    let flash = price_one(&registry, "zai", "zai/glm-5.3-flash", &usage);
    assert!(flash.priced, "{}", flash.reason);
    // 1M x $0.15 + 1M x $0.50
    assert_eq!(flash.micro_usd, 650_000);
    // The free route has no table: absent, named, never zero-priced silently.
    let free = price_one(
        &registry,
        "opencode-go",
        "opencode-go/subq-savant-1.4-free",
        &usage,
    );
    assert!(!free.priced, "a missing row must never silently price");
    assert_eq!(free.micro_usd, 0);
    assert!(free.reason.contains("no RateTable"), "{}", free.reason);
}
