//! Rust-only adaptation of Grit's tree-sitter symbol/call extraction.
//! Copyright 2025-2026 RTK AI. Apache-2.0; see repository LICENSE and NOTICE.
//! Upstream: rtk-ai/grit, via webfold-ai/grit at
//! b37ebdc645b6b33eb4fbf5a2c4bb384ec877bd38, src/parser/mod.rs (Apache-2.0).
//! Changes: explicit authorized file input, byte ranges, qualified lexical names,
//! SHA-256 digests, parse-error refusal, no scanning or storage backends.
//! This is syntactic dependency discovery, NOT Rust compiler name resolution.

use super::{err, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tree_sitter::{Node, Parser};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Symbol {
    pub id: String,
    pub name: String,
    pub start: usize,
    pub end: usize,
    pub calls: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileIndex {
    pub digest: String,
    pub symbols: Vec<Symbol>,
}
pub fn digest(source: &str) -> String {
    format!("{:x}", Sha256::digest(source.as_bytes()))
}

pub fn rust(path: &str, source: &str) -> Result<FileIndex> {
    if !path.ends_with(".rs") {
        return Err(err(
            "first native index slice supports Rust only; no guessed ranges",
        ));
    }
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .map_err(err)?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| err("parser cancelled"))?;
    if tree.root_node().has_error() {
        return Err(err(
            "Rust parse error; file-wide fallback requires an explicit index policy",
        ));
    }
    let mut symbols = vec![];
    collect(tree.root_node(), source, path, "", &mut symbols);
    let mut ids = std::collections::BTreeSet::new();
    if symbols.iter().any(|s| !ids.insert(s.id.clone())) {
        return Err(err(
            "ambiguous symbol identity; qualify or use file-wide claim",
        ));
    }
    Ok(FileIndex {
        digest: digest(source),
        symbols,
    })
}
fn text<'a>(n: Node<'_>, source: &'a str) -> &'a str {
    &source[n.byte_range()]
}
fn collect(n: Node<'_>, source: &str, path: &str, prefix: &str, out: &mut Vec<Symbol>) {
    if n.kind() == "function_item" {
        if let Some(name) = n.child_by_field_name("name") {
            let name = text(name, source).to_string();
            let mut calls = vec![];
            extract_calls(n, source, &mut calls);
            calls.sort();
            calls.dedup();
            out.push(Symbol {
                id: format!("{path}::{prefix}{name}"),
                name,
                start: n.start_byte(),
                end: n.end_byte(),
                calls,
            });
        }
        // Nested functions belong to the outer range, avoiding overlapping grants.
        return;
    }
    let context = match n.kind() {
        "mod_item" | "trait_item" => n.child_by_field_name("name"),
        "impl_item" => n.child_by_field_name("type"),
        _ => None,
    };
    let prefix = context
        .map(|c| format!("{prefix}{}::", text(c, source)))
        .unwrap_or_else(|| prefix.into());
    let mut cursor = n.walk();
    for child in n.named_children(&mut cursor) {
        collect(child, source, path, &prefix, out);
    }
}
fn extract_calls(n: Node<'_>, source: &str, out: &mut Vec<String>) {
    if n.kind() == "call_expression" {
        if let Some(function) = n.child_by_field_name("function") {
            let name = match function.kind() {
                "identifier" => Some(function),
                "scoped_identifier" => function.child_by_field_name("name"),
                "field_expression" => function.child_by_field_name("field"),
                _ => None,
            };
            if let Some(name) = name {
                out.push(text(name, source).into());
            }
        }
    }
    let mut cursor = n.walk();
    for child in n.named_children(&mut cursor) {
        extract_calls(child, source, out);
    }
}
