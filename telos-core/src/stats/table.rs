//! The typed tables of the stats store, without SQL.
//!
//! A table is a `BTreeMap` from its primary key to a typed row, so every read is
//! in primary-key order by construction and a canonical dump needs no `ORDER BY`.
//! The store persists as one `iotadb-log` file of [`Op`] batches (see
//! [`crate::derived_log`]): each batch is one atomic record, a deleted session is
//! a tombstone record, and a rewrite keeps live rows only.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One typed cell. `Null` is explicit, never an empty string or a zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
}

impl Value {
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// The text the canonical dump writes for a non-null cell.
    pub fn dump_text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Int(i) => i.to_string(),
            Value::Real(f) => f.to_string(),
            Value::Text(s) => s.clone(),
        }
    }
}

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Value {
            fn from(v: $t) -> Self { Value::Int(v as i64) }
        }
    )*};
}
from_int!(i64, i32, u32, u64, usize);

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Int(i64::from(v))
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Real(v)
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Text(v.to_string())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Text(v)
    }
}
impl From<&String> for Value {
    fn from(v: &String) -> Self {
        Value::Text(v.clone())
    }
}
impl<T: Into<Value> + Clone> From<&Option<T>> for Value {
    fn from(v: &Option<T>) -> Self {
        v.clone().map_or(Value::Null, Into::into)
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map_or(Value::Null, Into::into)
    }
}

/// Build a row from heterogeneous cells: `row![session, turn as i64, hash]`.
#[macro_export]
macro_rules! stats_row {
    ($($v:expr),* $(,)?) => {
        vec![$($crate::stats::table::Value::from(::std::clone::Clone::clone(&$v))),*]
    };
}

/// A primary-key part. Integers order before text, as in SQLite.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyPart {
    Int(i64),
    Text(String),
}

pub type Key = Vec<KeyPart>;

/// One table: its name, columns, and how many leading columns are the key.
pub struct TableDef {
    pub name: &'static str,
    pub columns: &'static [&'static str],
    pub key_len: usize,
}

/// The nine typed tables, in canonical dump order.
pub const TABLES: &[TableDef] = &[
    TableDef {
        name: "sessions",
        columns: &["session", "model", "provider"],
        key_len: 1,
    },
    TableDef {
        name: "requests",
        columns: &[
            "session",
            "turn",
            "attempt",
            "request_hash",
            "queue_ms",
            "ttft_ms",
            "stream_ms",
        ],
        key_len: 3,
    },
    TableDef {
        name: "blocks",
        columns: &[
            "session",
            "turn",
            "attempt",
            "idx",
            "kind",
            "tokens",
            "source",
            "bytes",
            "cache_status",
            "prefix_hash",
            "block_id",
        ],
        key_len: 4,
    },
    TableDef {
        name: "responses",
        columns: &[
            "session",
            "turn",
            "attempt",
            "in_tokens",
            "out_tokens",
            "reasoning_tokens",
            "cache_read",
            "cache_write",
            "cost_micro_usd",
            "rate_version",
            "source",
            "cost_disagrees",
        ],
        key_len: 3,
    },
    TableDef {
        name: "tools",
        columns: &[
            "session",
            "turn",
            "ordinal",
            "name",
            "args_digest",
            "duration_us",
            "output_bytes",
            "output_tokens",
            "ok",
            "error_class",
        ],
        key_len: 3,
    },
    TableDef {
        name: "compactions",
        columns: &[
            "session",
            "turn",
            "ordinal",
            "trigger",
            "boundary_id",
            "tokens_before",
            "tokens_after",
            "saved",
            "cache_break",
        ],
        key_len: 3,
    },
    TableDef {
        name: "breaks",
        columns: &[
            "session",
            "turn",
            "attempt",
            "cause",
            "shared_prefix_len",
            "changed_suffix_tokens",
            "cost_micro_usd",
            "rate_version",
            "provenance",
        ],
        key_len: 3,
    },
    TableDef {
        name: "econ_rounds",
        columns: &[
            "round", "variant", "s", "c", "delta", "verdict", "receipt_id",
        ],
        key_len: 1,
    },
    TableDef {
        name: "receipts",
        columns: &[
            "receipt_id",
            "session",
            "round",
            "rate_version",
            "cost_micro_usd",
        ],
        key_len: 1,
    },
];

pub fn table_def(name: &str) -> Option<&'static TableDef> {
    TABLES.iter().find(|t| t.name == name)
}

/// One batched mutation, the unit a log record carries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op {
    /// Insert, replacing any row with the same key.
    Put { table: String, row: Vec<Value> },
    /// Tombstone: remove a session's rows from the named tables.
    DeleteSession {
        session: String,
        tables: Vec<String>,
    },
}

/// The encoded size of a `Put`, the figure dead-byte accounting uses.
pub fn put_size(table: &str, row: &[Value]) -> u64 {
    serde_json::to_vec(&Op::Put {
        table: table.to_string(),
        row: row.to_vec(),
    })
    .map(|v| v.len() as u64)
    .unwrap_or(0)
}

fn key_of(def: &TableDef, row: &[Value]) -> Result<Key, String> {
    if row.len() != def.columns.len() {
        return Err(format!(
            "table {} takes {} columns, got {}",
            def.name,
            def.columns.len(),
            row.len()
        ));
    }
    row[..def.key_len]
        .iter()
        .map(|v| match v {
            Value::Int(i) => Ok(KeyPart::Int(*i)),
            Value::Text(s) => Ok(KeyPart::Text(s.clone())),
            other => Err(format!(
                "table {}: primary key part {other:?} is neither integer nor text",
                def.name
            )),
        })
        .collect()
}

/// All tables' rows plus the bytes superseded or deleted since the last rewrite.
#[derive(Default)]
pub struct Tables {
    pub rows: BTreeMap<&'static str, BTreeMap<Key, Vec<Value>>>,
    /// Bytes of log payload that no longer describe a live row.
    pub dead_bytes: u64,
}

impl Tables {
    pub fn empty() -> Self {
        let mut t = Self::default();
        for def in TABLES {
            t.rows.insert(def.name, BTreeMap::new());
        }
        t
    }

    /// Apply one op. Returns the bytes it made dead.
    pub fn apply(&mut self, op: &Op) -> Result<(), String> {
        match op {
            Op::Put { table, row } => {
                let def = table_def(table).ok_or_else(|| format!("unknown table {table}"))?;
                let key = key_of(def, row)?;
                let map = self.rows.get_mut(def.name).expect("table exists");
                if let Some(old) = map.insert(key, row.clone()) {
                    self.dead_bytes += put_size(def.name, &old);
                }
            }
            Op::DeleteSession { session, tables } => {
                self.dead_bytes += serde_json::to_vec(op).map(|v| v.len() as u64).unwrap_or(0);
                for name in tables {
                    let def = table_def(name).ok_or_else(|| format!("unknown table {name}"))?;
                    for (_, old) in self.remove_session(def, session) {
                        self.dead_bytes += put_size(def.name, &old);
                    }
                }
            }
        }
        Ok(())
    }

    /// Remove and return every row of `def` naming `session`.
    fn remove_session(&mut self, def: &TableDef, session: &str) -> Vec<(Key, Vec<Value>)> {
        let map = self.rows.get_mut(def.name).expect("table exists");
        let keys: Vec<Key> = session_keys(def, map, session);
        keys.into_iter()
            .filter_map(|k| map.remove(&k).map(|row| (k, row)))
            .collect()
    }

    /// The rows of `table` naming `session`: an ordered range scan on the key for
    /// tables keyed by session first, a filter on the `session` column otherwise
    /// (`receipts`, which is keyed by receipt id).
    pub fn session_rows<'a>(
        &'a self,
        def: &TableDef,
        session: &str,
    ) -> Vec<&'a Vec<Value>> {
        let map = &self.rows[def.name];
        session_keys(def, map, session)
            .iter()
            .filter_map(|k| map.get(k))
            .collect()
    }
}

fn session_keys(def: &TableDef, map: &BTreeMap<Key, Vec<Value>>, session: &str) -> Vec<Key> {
    if def.columns[0] == "session" {
        let start = vec![KeyPart::Text(session.to_string())];
        map.range(start..)
            .take_while(|(k, _)| matches!(&k[0], KeyPart::Text(s) if s == session))
            .map(|(k, _)| k.clone())
            .collect()
    } else {
        let col = def
            .columns
            .iter()
            .position(|c| *c == "session")
            .unwrap_or(0);
        map.iter()
            .filter(|(_, row)| matches!(&row[col], Value::Text(s) if s == session))
            .map(|(k, _)| k.clone())
            .collect()
    }
}
