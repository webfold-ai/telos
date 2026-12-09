//! The `ReceiptStore` adapter over iotaDB's `RoomStore`: what margin's control plane files, it reads back.

use iotadb::memory::room::core::{RoomKind, RoomStore};
use margin_control_plane::room_receipts::RoomReceiptStore;
use std::path::{Path, PathBuf};
use telos_receipt::store::{ReceiptStore, StoreError};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("room-receipts-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
}

fn room(name: &str) -> RoomStore {
    let mut store = RoomStore::open(scratch(name));
    store
        .create_room("margin-control-plane".into(), "Margin Control Plane".into(), RoomKind::Bet, String::new())
        .unwrap();
    store
}

#[test]
fn a_filed_receipt_reads_back_verbatim_and_its_manifest_matches() {
    let mut rooms = room("roundtrip");
    let mut store = RoomReceiptStore::new(&mut rooms);
    let body = r#"{"receipt_id":"r-1","canonical_hash":"abc"}"#;
    let drawer = run(store.put_drawer("margin-control-plane", "decision-receipt:r-1", body, "run-1", 100)).unwrap();
    assert_eq!(drawer.room_id, "margin-control-plane");
    assert_eq!(drawer.title, "decision-receipt:r-1");
    assert_eq!(drawer.len, body.len() as u64);
    assert_eq!(run(store.drawer_body(&drawer.id)).unwrap(), body);
}

#[test]
fn decisions_come_back_oldest_first() {
    let mut rooms = room("decisions");
    let mut store = RoomReceiptStore::new(&mut rooms);
    // 9 and 10: as text "10" sorts before "9", so an unsorted read by decision id comes back newest first.
    run(store.record_decision("margin-control-plane", "policy-decision", "ten", 10)).unwrap();
    run(store.record_decision("margin-control-plane", "policy-decision", "nine", 9)).unwrap();
    let got = run(store.decisions("margin-control-plane")).unwrap();
    assert_eq!(got.iter().map(|d| d.text.as_str()).collect::<Vec<_>>(), ["nine", "ten"]);
}

#[test]
fn a_missing_room_is_an_error_not_an_empty_success() {
    let mut rooms = room("missing");
    let mut store = RoomReceiptStore::new(&mut rooms);
    assert!(run(store.put_drawer("no-such-room", "t", "b", "r", 1)).is_err());
    assert!(matches!(run(store.decisions("no-such-room")), Err(StoreError::NotFound(_) | StoreError::Io(_))));
}

#[test]
fn a_missing_drawer_is_not_found() {
    let mut rooms = room("nodrawer");
    let store = RoomReceiptStore::new(&mut rooms);
    assert!(run(store.drawer_body("deadbeef")).is_err());
}
