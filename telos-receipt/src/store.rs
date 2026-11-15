//! The receipt persistence interface. telos owns this small trait so the
//! receipt crate links no particular backend: `telos-policy` and the receipt
//! shape never depend on a store. Backends:
//!
//! - `PgReceiptStore` (feature `postgres`): the durable backend, Postgres via sqlx.
//! - `MemoryReceiptStore`: in-process, for unit tests only (nothing survives a restart).
//!
//! Observable shape (kept from the earlier room-store persistence): a *drawer*
//! is the verbatim, content-addressed receipt body; a *decision* is a cheap
//! pointer row so a room's decisions can be listed without reading bodies.

use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};
use std::collections::HashMap;
use std::io;

#[cfg(feature = "postgres")]
mod pg;
#[cfg(feature = "postgres")]
pub use pg::PgReceiptStore;

/// Manifest row of one stored body. `id` is the content address (SHA3-256 hex).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drawer {
    pub id: String,
    pub room_id: String,
    pub title: String,
    pub run_id: String,
    pub at: u64,
    pub len: u64,
}

/// A pointer row recorded next to the drawer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub at: u64,
}

#[derive(Debug)]
pub enum StoreError {
    Io(io::Error),
    /// The request was refused (e.g. a malformed room id).
    Denied(String),
    /// The backend failed (connection, query, schema).
    Backend(String),
    /// No such drawer.
    NotFound(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Denied(r) => write!(f, "refused: {r}"),
            Self::Backend(r) => write!(f, "store backend: {r}"),
            Self::NotFound(id) => write!(f, "no drawer {id}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The content address of a body: SHA3-256, hex.
pub fn content_address(body: &str) -> String {
    hex::encode(Sha3_256::digest(body.as_bytes()))
}

/// What `persist_receipt` needs from a store.
#[allow(async_fn_in_trait)]
pub trait ReceiptStore {
    /// File `body` verbatim; the returned drawer id is its content address.
    async fn put_drawer(
        &mut self,
        room_id: &str,
        title: &str,
        body: &str,
        run_id: &str,
        at: u64,
    ) -> Result<Drawer, StoreError>;

    /// Record a pointer decision of `kind` in the room.
    async fn record_decision(
        &mut self,
        room_id: &str,
        kind: &str,
        text: &str,
        at: u64,
    ) -> Result<Decision, StoreError>;

    /// Read a drawer's verbatim body.
    async fn drawer_body(&self, drawer_id: &str) -> Result<String, StoreError>;

    /// Every pointer decision recorded in a room, oldest first.
    async fn decisions(&self, room_id: &str) -> Result<Vec<Decision>, StoreError>;
}

pub(crate) fn plain_name(s: &str, what: &str) -> Result<(), StoreError> {
    let ok = !s.is_empty()
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    if ok {
        Ok(())
    } else {
        Err(StoreError::Denied(format!(
            "{what} {s:?} is not a plain name"
        )))
    }
}

/// In-process store for unit tests only: nothing here survives a restart.
#[derive(Default)]
pub struct MemoryReceiptStore {
    bodies: HashMap<String, String>,
    decisions: HashMap<String, Vec<Decision>>,
}

impl MemoryReceiptStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ReceiptStore for MemoryReceiptStore {
    async fn put_drawer(
        &mut self,
        room_id: &str,
        title: &str,
        body: &str,
        run_id: &str,
        at: u64,
    ) -> Result<Drawer, StoreError> {
        plain_name(room_id, "room id")?;
        let id = content_address(body);
        self.bodies.insert(id.clone(), body.to_string());
        Ok(Drawer {
            id,
            room_id: room_id.to_string(),
            title: title.to_string(),
            run_id: run_id.to_string(),
            at,
            len: body.len() as u64,
        })
    }

    async fn record_decision(
        &mut self,
        room_id: &str,
        kind: &str,
        text: &str,
        at: u64,
    ) -> Result<Decision, StoreError> {
        plain_name(room_id, "room id")?;
        let decision = Decision {
            id: format!("decision-{kind}-{at}"),
            kind: kind.to_string(),
            text: text.to_string(),
            at,
        };
        self.decisions
            .entry(room_id.to_string())
            .or_default()
            .push(decision.clone());
        Ok(decision)
    }

    async fn drawer_body(&self, drawer_id: &str) -> Result<String, StoreError> {
        self.bodies
            .get(drawer_id)
            .cloned()
            .ok_or_else(|| StoreError::NotFound(drawer_id.to_string()))
    }

    async fn decisions(&self, room_id: &str) -> Result<Vec<Decision>, StoreError> {
        plain_name(room_id, "room id")?;
        Ok(self.decisions.get(room_id).cloned().unwrap_or_default())
    }
}
