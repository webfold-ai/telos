//! Content identity for portable workflow revisions.
use super::{err, PlanTemplate, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// A named reference resolved by the target environment.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BindingRef {
    #[serde(default = "environment")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub target: Option<String>,
}

fn environment() -> String {
    "environment".into()
}

fn portable_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:@".contains(&b))
}

fn normalize_bindings(bindings: &mut [BindingRef]) -> Result<()> {
    if bindings.len() > 100 {
        return Err(err("promotion supports at most 100 bindings"));
    }
    for binding in bindings.iter_mut() {
        if !matches!(
            binding.kind.as_str(),
            "secret" | "credential" | "variable" | "environment"
        ) {
            return Err(err("promotion binding kind is invalid"));
        }
        let target = binding.target.get_or_insert_with(|| binding.name.clone());
        if !portable_name(&binding.name) || !portable_name(target) {
            return Err(err("promotion binding names must be portable"));
        }
    }
    bindings.sort_by(|a, b| (&a.kind, &a.name).cmp(&(&b.kind, &b.name)));
    if bindings
        .windows(2)
        .any(|pair| pair[0].kind == pair[1].kind && pair[0].name == pair[1].name)
    {
        return Err(err("promotion bindings contain a duplicate name"));
    }
    Ok(())
}

fn sort_strings(object: &mut Value, field: &str) {
    if let Some(items) = object.get_mut(field).and_then(Value::as_array_mut) {
        items.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
}

fn edge_key(edge: &Value) -> (Option<&str>, Option<&str>) {
    (edge["id"].as_str(), edge["kind"].as_str())
}

fn canonical_template(template: &PlanTemplate) -> Result<Value> {
    let mut value = serde_json::to_value(template).map_err(err)?;
    if let Some(tasks) = value["tasks"].as_array_mut() {
        tasks.sort_by(|a, b| a["task"]["id"].as_str().cmp(&b["task"]["id"].as_str()));
        for row in tasks {
            let task = &mut row["task"];
            for field in ["depends_on", "tags", "files"] {
                sort_strings(task, field);
            }
            if let Some(edges) = task["dependencies"].as_array_mut() {
                edges.sort_by(|a, b| edge_key(a).cmp(&edge_key(b)));
            }
            // Revision v1 predates these recovery options. Their defaults must
            // hash like the older definition; explicit policy changes still count.
            if let Some(recovery) = task["recovery"].as_object_mut() {
                if recovery.get("on_lease_lapse").and_then(Value::as_str) == Some("release") {
                    recovery.remove("on_lease_lapse");
                }
                for field in ["claim_ttl_ms", "expires_at_ms"] {
                    if recovery.get(field).is_some_and(Value::is_null) {
                        recovery.remove(field);
                    }
                }
            }
        }
    }
    if let Some(context) = value["context"].as_array_mut() {
        context.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        for entry in context {
            sort_strings(entry, "tags");
        }
    }
    Ok(value)
}

pub(super) fn prepare(
    template: PlanTemplate,
    mut bindings: Vec<BindingRef>,
) -> Result<(PlanTemplate, String, Vec<BindingRef>)> {
    normalize_bindings(&mut bindings)?;
    for name in template
        .tasks
        .iter()
        .flat_map(|row| &row.task.tags)
        .filter_map(|tag| tag.strip_prefix("env:"))
    {
        if !bindings.iter().any(|binding| binding.name == name) {
            return Err(err("promotion environment reference has no binding"));
        }
    }
    let mut payload = json!({"bindings": bindings, "template": canonical_template(&template)?});
    payload.sort_all_objects();
    let bytes = serde_json::to_vec(&payload).map_err(err)?;
    Ok((template, format!("{:x}", Sha256::digest(bytes)), bindings))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn revision(definition: Value, bindings: Value) -> Result<String> {
        let template = serde_json::from_value(definition).unwrap();
        let bindings = serde_json::from_value(bindings).unwrap();
        Ok(prepare(template, bindings)?.1)
    }

    #[test]
    fn worker_fixture_preserves_the_published_revision() {
        let mut template = json!({"version":1,"tasks":[{"parent":null,"task":{
            "id":"task-1","title":"Hash the fixture input",
            "kind":"sha256-fixture","description":"abc"
        }}]});
        let recorded = "6526aa3ca393d8fdd13b630b26f9e296c27ab6cc49ae4daf36cab7d0e7228355";
        assert_eq!(revision(template.clone(), json!([])).unwrap(), recorded);
        template["tasks"][0]["task"]["recovery"] = json!({"claim_ttl_ms":1000});
        assert_ne!(revision(template, json!([])).unwrap(), recorded);
    }

    #[test]
    fn ordering_and_binding_defaults_preserve_identity() {
        let task = json!({"task":{"id":"a","title":"Read","tags":["env:X","env:Y"]}});
        let other = json!({"task":{"id":"b","title":"Write"}});
        let mut reordered = task.clone();
        reordered["task"]["tags"] = json!(["env:Y", "env:X"]);
        let a = json!({"version":1,"tasks":[task,other]});
        let b = json!({"version":1,"tasks":[other,reordered]});
        let bindings = json!([{"name":"X"},{"name":"Y","target":"Z"}]);
        assert!(revision(a.clone(), json!([{"name":"X"}])).is_err());
        assert_eq!(
            revision(a, bindings).unwrap(),
            revision(
                b,
                json!([{"name":"Y","target":"Z"},{"name":"X","target":"X"}])
            )
            .unwrap()
        );
    }
}
