//! Rust owns validation, authorization, policy/receipt binding and response construction.
//! The small module host owns network promises and Durable Object persistence.

use serde_json::json;
use telos_gate_core::{
    policy_binding::{
        valid_receipt_id, valid_tenant, EvaluationRequest, EvaluationResponse, PersistedReceipt,
        MAX_POLICY_BYTES,
    },
    service::{authorized, check_head, error, parse_request, valid_token, Reply},
};
use wasm_bindgen::prelude::*;

fn failure(message: &str) -> JsValue {
    JsValue::from_str(message)
}

fn reply_json(reply: Reply) -> String {
    serde_json::to_string(&reply).expect("Reply always serializes")
}

#[wasm_bindgen]
pub fn configuration_valid(token: &str, policy_token: &str, tenant: &str) -> bool {
    valid_token(token) && valid_token(policy_token) && token != policy_token && valid_tenant(tenant)
}

/// Status 0 is the sole continue signal. Authentication happens before reading the body.
#[wasm_bindgen]
pub fn preflight(method: &str, path: &str, authorization: &str, token: &str) -> String {
    let result = if let Some(id) = path.strip_prefix("/v1/receipts/") {
        if method != "GET" {
            Err(error(405, "method_not_allowed"))
        } else if !authorized(Some(authorization), token) {
            Err(error(401, "unauthorized"))
        } else if !valid_receipt_id(id) {
            Err(error(404, "not_found"))
        } else {
            Ok(())
        }
    } else {
        check_head(method, path, Some(authorization), token)
    };
    reply_json(result.err().unwrap_or(Reply {
        status: 0,
        body: String::new(),
    }))
}

#[wasm_bindgen]
pub struct GateExchange {
    request: EvaluationRequest,
    evaluated: Option<EvaluationResponse>,
}

#[wasm_bindgen]
impl GateExchange {
    #[wasm_bindgen(constructor)]
    pub fn new(
        body: &str,
        tenant: &str,
        receipt_id: &str,
        unix_seconds: i64,
    ) -> Result<Self, JsValue> {
        let request = EvaluationRequest {
            version: 1,
            tenant: tenant.into(),
            receipt_id: receipt_id.into(),
            unix_seconds,
            request: parse_request(body.as_bytes()).map_err(|reply| failure(&reply_json(reply)))?,
        };
        request.validate().map_err(failure)?;
        Ok(Self {
            request,
            evaluated: None,
        })
    }

    pub fn policy_request(&self) -> String {
        serde_json::to_string(&self.request).expect("request always serializes")
    }

    /// This returns a storage write, never an allow response.
    pub fn accept_policy(&mut self, body: &str) -> Result<String, JsValue> {
        if self.evaluated.is_some() || body.len() > MAX_POLICY_BYTES {
            return Err(failure("invalid policy response"));
        }
        let evaluated: EvaluationResponse =
            serde_json::from_str(body).map_err(|_| failure("invalid policy response"))?;
        evaluated.validate_for(&self.request).map_err(failure)?;
        let write = json!({
            "tenant": evaluated.request.tenant,
            "receipt_id": evaluated.request.receipt_id,
            "hash": evaluated.hash,
            "document": evaluated.document,
        })
        .to_string();
        if write.len() > MAX_POLICY_BYTES {
            return Err(failure("receipt exceeds durable value limit"));
        }
        self.evaluated = Some(evaluated);
        Ok(write)
    }

    /// A decision can be returned only after acknowledgement of this exact durable write.
    pub fn acknowledge(&mut self, body: &str) -> Result<String, JsValue> {
        if body.len() > 1024 {
            return Err(failure("invalid persistence acknowledgement"));
        }
        let acknowledgement: PersistedReceipt = serde_json::from_str(body)
            .map_err(|_| failure("invalid persistence acknowledgement"))?;
        let evaluated = self
            .evaluated
            .as_ref()
            .ok_or_else(|| failure("policy not evaluated"))?;
        let reply = evaluated
            .acknowledged_reply(&acknowledgement)
            .map_err(failure)?;
        self.evaluated.take();
        Ok(reply_json(reply))
    }
}

/// The internal storage adapter verifies namespace identity before storing or reading.
/// Canonical hash generation remains owned by the trusted native policy implementation.
#[wasm_bindgen]
pub fn validate_storage_record(body: &str, tenant: &str, receipt_id: &str) -> bool {
    if body.len() > MAX_POLICY_BYTES || !valid_tenant(tenant) || !valid_receipt_id(receipt_id) {
        return false;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return false;
    };
    value["tenant"] == tenant
        && value["receipt_id"] == receipt_id
        && value["document"]["tenant_id"] == tenant
        && value["document"]["cycle_id"] == receipt_id
        && value["hash"].as_str().is_some_and(|hash| {
            hash.len() == 66
                && hash.starts_with("0x")
                && hash[2..].bytes().all(|c| c.is_ascii_hexdigit())
        })
        && value["hash"] == value["document"]["canonical_hash"]
}
