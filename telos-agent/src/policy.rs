//! Policies decide the next action. M0 ships the scripted policy (deterministic,
//! no model); the HTTP policy drives a frozen model through the harness's tool
//! protocol and lands in M1.

use std::path::Path;

use agent_loop::action::CodeAction;
use anyhow::{bail, Context};

pub enum Policy {
    Script(Vec<CodeAction>),
}

impl Policy {
    pub fn from_script(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("read script {}", path.display()))?;
        let v: serde_json::Value = serde_json::from_str(&text)
            .with_context(|| format!("parse script {}", path.display()))?;
        let actions = v
            .get("actions")
            .and_then(|a| a.as_array())
            .or_else(|| v.as_array())
            .ok_or_else(|| anyhow::anyhow!("script must be an array or {{\"actions\": [...]}}"))?;
        let mut out = Vec::new();
        for (i, a) in actions.iter().enumerate() {
            out.push(parse_action(a).with_context(|| format!("script action {i}"))?);
        }
        Ok(Policy::Script(out))
    }

    pub fn actions(self) -> Vec<CodeAction> {
        match self {
            Policy::Script(v) => v,
        }
    }
}

fn s(v: &serde_json::Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::to_string)
}

fn parse_action(v: &serde_json::Value) -> anyhow::Result<CodeAction> {
    let kind = v.get("action").and_then(|a| a.as_str()).unwrap_or("think");
    Ok(match kind {
        "read" => {
            let paths = v
                .get("paths")
                .and_then(|p| p.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .or_else(|| s(v, "path").map(|p| vec![p]))
                .unwrap_or_default();
            CodeAction::Read { paths }
        }
        "write" => CodeAction::Write {
            path: s(v, "path").unwrap_or_default(),
            content: s(v, "content").unwrap_or_default(),
        },
        "edit" => CodeAction::Edit {
            path: s(v, "path").unwrap_or_default(),
            old_string: s(v, "old")
                .or_else(|| s(v, "old_string"))
                .unwrap_or_default(),
            new_string: s(v, "new")
                .or_else(|| s(v, "new_string"))
                .unwrap_or_default(),
        },
        "glob" => CodeAction::Glob {
            pattern: s(v, "pattern").unwrap_or_else(|| "*".into()),
            root: s(v, "root").unwrap_or_else(|| ".".into()),
        },
        "grep" => CodeAction::Grep {
            pattern: s(v, "pattern").unwrap_or_default(),
            include: s(v, "include"),
            root: s(v, "root").unwrap_or_else(|| ".".into()),
        },
        "bash" => CodeAction::Bash {
            command: s(v, "command").unwrap_or_default(),
        },
        "think" => CodeAction::Think {
            thought: s(v, "thought").unwrap_or_default(),
        },
        other => bail!("unknown script action {other:?}"),
    })
}
