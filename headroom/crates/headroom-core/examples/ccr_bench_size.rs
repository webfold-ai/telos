//! Benchmark: Memoryfold CCR store vs raw wirefold Table.
//!
//! Uses the substrate's own memoryfold store, no second cache.

use headroom_core::ccr::backends::MemoryfoldCcrStore;
use headroom_core::ccr::CcrStore;
use std::time::Instant;

const N_ENTRIES: usize = 500;
const WRITES_PER_ENTRY: usize = 50;

fn main() {
    println!("=== CCR size-sweep benchmark ===\n");
    for &bytes in [1usize, 64, 512, 4096, 10_000, 100_000].iter() {
        println!("--- payload={} bytes ---", bytes);
        let filler_len = bytes.saturating_sub(1);
        // Pre-build the payloads OUTSIDE the timed loop so we're timing
        // the put, not format!'s allocation.
        let payloads: Vec<String> = (0..N_ENTRIES * WRITES_PER_ENTRY)
            .map(|_| format!("v{}", "x".repeat(filler_len)))
            .collect();
        let keys: Vec<String> = (0..N_ENTRIES * WRITES_PER_ENTRY)
            .map(|k| format!("h{}:{}", k / WRITES_PER_ENTRY, k % WRITES_PER_ENTRY))
            .collect();

        let store = MemoryfoldCcrStore::new();
        let t = std::time::Instant::now();
        for (k, p) in keys.iter().zip(payloads.iter()) {
            store.put(k, p);
        }
        println!("  memoryfold write: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let mut hits = 0usize;
        for k in keys.iter() {
            if store.get(k).is_some() {
                hits += 1;
            }
        }
        println!("  memoryfold read : {:?} ({} hits)", t.elapsed(), hits);
    }
}
