//! A host-owned logical conversion key. Never infer identity from document bytes,
//! tool arguments, a connection, or the JSON-RPC request counter.
use serde_json::{json, Value};

pub const KEY: &str = "webfold/idempotency-key";
pub const TOOL: &str = "convert_document";
pub const SERVER: &str = "webfold-documents";

#[derive(Clone)]
pub struct DocumentKey(String);

impl DocumentKey {
    /// Generate before dispatch. Keep the key with the approved operation for recovery.
    pub fn fresh() -> Result<Self, String> {
        let mut bytes = [0u8; 16];
        getrandom::getrandom(&mut bytes).map_err(|_| "document key entropy unavailable")?;
        Ok(Self(format!("telos:{:032x}", u128::from_be_bytes(bytes))))
    }

    pub fn recover(key: &str) -> Result<Self, String> {
        if key.is_empty()
            || key.len() > 128
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
        {
            return Err("invalid Webfold document operation key".into());
        }
        Ok(Self(key.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn metadata(&self) -> Value {
        json!({(KEY): self.as_str()})
    }
}

/// Preserve unrelated host metadata. Invalid explicit keys must never turn into
/// fresh work, including on a recovery after a dropped connection.
pub(super) fn prepare(meta: Option<&Value>) -> Result<(DocumentKey, Value), String> {
    let mut fields = match meta {
        None => serde_json::Map::new(),
        Some(Value::Object(fields)) => fields.clone(),
        Some(_) => return Err("expected an MCP metadata object".into()),
    };
    let key = match fields.get(KEY) {
        None => DocumentKey::fresh()?,
        Some(Value::String(s)) => DocumentKey::recover(s)?,
        Some(_) => return Err("expected a string Webfold document operation key".into()),
    };
    fields.insert(KEY.into(), Value::String(key.0.clone()));
    Ok((key, Value::Object(fields)))
}
