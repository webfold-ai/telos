//! A `ReceiptStore` over iotaDB's `RoomStore`, so margin's control plane keeps filing its decision receipts
//! in the room it always used.
//!
//! `telos-client`'s `persist_receipt` takes a `telos_receipt::store::ReceiptStore`. The store it used to take
//! was a memoryfold `RoomStore`; the trait now sits between the two so a receipt can also go to Postgres
//! (`PgReceiptStore`). This adapter is the other direction: it implements the trait for a `RoomStore` and
//! forwards each call, so nothing about where margin's receipts live changes.
//!
//! One difference to know about: a drawer id is whatever the `RoomStore` returns, which is the BLAKE3 of the
//! body. `telos_receipt::store::content_address` is SHA3-256. `persist_receipt` does not read the id's form,
//! only passes it back, so the two do not meet. A reader that wants the SHA3 address of a receipt computes it
//! from the body.

use iotadb::memory::room::core::{Decision as RoomDecision, Drawer as RoomDrawer, RoomError, RoomStore};
use telos_receipt::store::{Decision, Drawer, ReceiptStore, StoreError};

/// Borrows a `RoomStore` for the length of one call.
pub struct RoomReceiptStore<'a>(&'a mut RoomStore);

impl<'a> RoomReceiptStore<'a> {
    pub fn new(room: &'a mut RoomStore) -> Self {
        Self(room)
    }
}

fn store_error(e: RoomError) -> StoreError {
    match e {
        RoomError::Io(e) => StoreError::Io(e),
        RoomError::NotFound(what) => StoreError::NotFound(what),
        other => StoreError::Backend(format!("{other:?}")),
    }
}

fn drawer(d: RoomDrawer) -> Drawer {
    Drawer {
        id: d.id,
        room_id: d.room_id,
        title: d.title,
        run_id: d.run_id,
        at: d.at,
        len: d.len,
    }
}

fn decision(d: RoomDecision) -> Decision {
    Decision {
        id: d.id,
        kind: d.kind,
        text: d.text,
        at: d.at,
    }
}

impl ReceiptStore for RoomReceiptStore<'_> {
    async fn put_drawer(
        &mut self,
        room_id: &str,
        title: &str,
        body: &str,
        run_id: &str,
        at: u64,
    ) -> Result<Drawer, StoreError> {
        self.0
            .put_drawer(room_id, title, body, run_id, at)
            .map(drawer)
            .map_err(store_error)
    }

    async fn record_decision(
        &mut self,
        room_id: &str,
        kind: &str,
        text: &str,
        at: u64,
    ) -> Result<Decision, StoreError> {
        self.0
            .record_decision(room_id, kind, text, at)
            .map(decision)
            .map_err(store_error)
    }

    async fn drawer_body(&self, drawer_id: &str) -> Result<String, StoreError> {
        self.0.drawer_body(drawer_id).map_err(store_error)
    }

    async fn decisions(&self, room_id: &str) -> Result<Vec<Decision>, StoreError> {
        let room = self.0.load_room(room_id).map_err(store_error)?;
        let mut out: Vec<Decision> = room.decisions.iter().map(|(_, d)| decision(d.clone())).collect();
        out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
        Ok(out)
    }
}
