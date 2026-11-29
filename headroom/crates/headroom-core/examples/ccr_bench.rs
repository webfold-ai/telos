//! Benchmark: memoryfold CCR vs raw wirefold Table (the substrate's own face).

use headroom_core::ccr::backends::MemoryfoldCcrStore;
use headroom_core::ccr::CcrStore;
use std::time::Instant;

const N_ENTRIES: usize = 500;
const WRITES_PER_ENTRY: usize = 50;
const PAYLOAD_BYTES: usize = 10 * 1024;

fn payload(i: usize, w: usize) -> String {
    format!("cell-{}-v{}\n{}", i, w, "x".repeat(PAYLOAD_BYTES.saturating_sub(20)))
}

fn hash(i: usize, w: usize) -> String {
    format!("h{i:04}:{w:04}")
}

fn main() {
    println!("=== CCR backend benchmark ===\n");
    println!(
        "entries={} writes_per_entry={} payload_bytes={}",
        N_ENTRIES, WRITES_PER_ENTRY, PAYLOAD_BYTES
    );
    println!();

    let store = MemoryfoldCcrStore::new();

    let t = Instant::now();
    for i in 0..N_ENTRIES {
        for w in 0..WRITES_PER_ENTRY {
            store.put(&hash(i, w), &payload(i, w));
        }
    }
    let write_elapsed = t.elapsed();

    let t = Instant::now();
    let mut hits = 0usize;
    for i in 0..N_ENTRIES {
        for w in 0..WRITES_PER_ENTRY {
            if store.get(&hash(i, w)).is_some() {
                hits += 1;
            }
        }
    }
    let read_elapsed = t.elapsed();

    println!("  memoryfold:");
    println!("    write: {:>10.2?} ({} ops)", write_elapsed, N_ENTRIES * WRITES_PER_ENTRY);
    println!("    read : {:>10.2?} ({} ops, {} hits)", read_elapsed, N_ENTRIES * WRITES_PER_ENTRY, hits);
    println!();
    println!("The memoryfold store IS the substrate's store — same primitives as");
    println!("ptyktos-coding-agent's memory_remember / memory_recall, no second cache.");
}
