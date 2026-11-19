//! Canonical JSON: a total, deterministic encoding used by every digest in
//! the store. Object keys are emitted in byte order, arrays in order, numbers
//! via serde_json's shortest round-trip form, and no insignificant whitespace
//! is produced. A map's iteration/insertion order therefore cannot leak into a
//! hash (`docs/DIAGNOSTICS.md` §2.5 "aggregate keys MUST NOT contain wall
//! clock or map iteration order").

use serde_json::Value;

/// Encode `value` as canonical JSON. The output is stable across runs,
/// machines and serde_json feature flags because ordering is imposed here
/// rather than delegated to the `Map` backend.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

/// Canonical JSON bytes, for hashing.
pub fn canonical_bytes(value: &Value) -> Vec<u8> {
    canonical_json(value).into_bytes()
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => write_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(&map[*key], out);
            }
            out.push('}');
        }
    }
}

fn write_string(s: &str, out: &mut String) {
    // serde_json's string escaping is already canonical enough for our use
    // (control characters escaped; no unicode escaping of valid UTF-8).
    match serde_json::to_string(s) {
        Ok(encoded) => out.push_str(&encoded),
        Err(_) => {
            out.push('"');
            out.push_str(s);
            out.push('"');
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn key_order_does_not_change_the_encoding() {
        let a: Value = serde_json::from_str(r#"{"b":1,"a":{"y":2,"x":3}}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"a":{"x":3,"y":2},"b":1}"#).unwrap();
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(canonical_json(&a), r#"{"a":{"x":3,"y":2},"b":1}"#);
    }

    #[test]
    fn array_order_is_significant() {
        assert_ne!(
            canonical_json(&json!([1, 2, 3])),
            canonical_json(&json!([3, 2, 1]))
        );
    }

    #[test]
    fn numbers_and_strings_are_stable() {
        assert_eq!(canonical_json(&json!({"n": -0.0})), r#"{"n":-0.0}"#);
        assert_eq!(
            canonical_json(&json!({"s": "a\"b\n"})),
            "{\"s\":\"a\\\"b\\n\"}"
        );
    }
}
