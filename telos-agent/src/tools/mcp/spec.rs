//! Reading `[mcp_servers.<name>]` out of this crate's TOML config into [`StdioSpec`].
//!
//! The spec type and its validation rules are `conduit-mcp`'s; this is the config format, which is this crate's.

use super::StdioSpec;

/// The config key this module reads: `[mcp_servers.<name>]`, where `<name>` is also the tool namespace. It is the same
/// key the foreign-config importer already recognises and refuses (`telos-core/src/settings/import.rs`); Intent's own
/// `Settings` schema does not carry it yet.
pub const MCP_SERVERS_KEY: &str = "mcp_servers";

/// The two ways this crate reads a spec from TOML, as methods on the shared type.
pub trait StdioSpecExt: Sized {
    /// Parse one `[mcp_servers.<name>]` table: the key must be `[a-z0-9_-]+` (it is the tool namespace), unknown keys are
    /// refused, and the shared rules run ([`StdioSpec::validate`]).
    fn parse(name: &str, table: toml::Value) -> Result<Self, String>;

    /// Every `[mcp_servers.<name>]` table in a TOML document, in key order. A document with no such table is empty,
    /// not an error.
    fn parse_document(document: &str) -> Result<Vec<Self>, String>;
}

impl StdioSpecExt for StdioSpec {
    fn parse(name: &str, table: toml::Value) -> Result<Self, String> {
        let name = name.trim();
        if !super::valid_short_name(name) {
            return Err(format!(
                "mcp_servers: the server key {name:?} must be [a-z0-9_-]+ — it is the tool namespace"
            ));
        }
        let mut spec: StdioSpec = table
            .try_into()
            .map_err(|e| format!("mcp_servers.{name}: {e}"))?;
        spec.name = name.to_string();
        spec.validate()?;
        Ok(spec)
    }

    fn parse_document(document: &str) -> Result<Vec<Self>, String> {
        let table: toml::Table = document
            .parse()
            .map_err(|e| format!("{MCP_SERVERS_KEY}: {e}"))?;
        let servers = match table.get(MCP_SERVERS_KEY) {
            Some(toml::Value::Table(servers)) => servers.clone(),
            Some(other) => {
                return Err(format!(
                    "{MCP_SERVERS_KEY}: MUST be a table of named servers, got {other}"
                ))
            }
            None => return Ok(Vec::new()),
        };
        let mut specs = Vec::with_capacity(servers.len());
        for (name, table) in servers {
            specs.push(Self::parse(&name, table)?);
        }
        specs.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(specs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const SPEC: &str = r#"
[mcp_servers.fixture]
command = "python3"
args = ["-m", "fixture_mcp"]
timeout_ms = 1500
"#;

    #[test]
    fn the_config_key_parses_into_a_stdio_server() {
        let specs = StdioSpec::parse_document(SPEC).expect("parse");
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].name, "fixture");
        assert_eq!(specs[0].command.as_deref(), Some("python3"));
        assert_eq!(specs[0].url, None);
        assert_eq!(specs[0].token, None);
        assert_eq!(specs[0].args, vec!["-m", "fixture_mcp"]);
        assert_eq!(specs[0].timeout_ms, 1500);
        assert_eq!(specs[0].timeout(), Duration::from_millis(1500));
        assert!(StdioSpec::parse_document("theme = \"calm\"\n")
            .expect("a document with no servers is empty")
            .is_empty());
    }

    fn table(document: &str) -> toml::Value {
        toml::from_str(document).expect("a valid toml fragment")
    }

    #[test]
    fn a_broken_server_table_is_refused_not_defaulted() {
        // Neither binding: the table names no program and no endpoint.
        let err = StdioSpec::parse("srv", table("args = [\"x\"]")).expect_err("refuse");
        assert!(err.contains("command"), "{err}");
        assert!(err.contains("url"), "{err}");
        // Both bindings: two mutually exclusive declarations are not resolved by
        // guessing which one was meant.
        let err = StdioSpec::parse(
            "srv",
            table("command = \"x\"\nurl = \"http://127.0.0.1:1/mcp\""),
        )
        .expect_err("refuse");
        assert!(err.contains("mutually exclusive"), "{err}");
        // A remote server's endpoint is an http(s) URL or nothing.
        let err =
            StdioSpec::parse("srv", table("url = \"ftp://mcp.example/v1\"")).expect_err("refuse");
        assert!(err.contains("http://"), "{err}");
        // An empty bearer is not a credential.
        let empty_bearer = table("url = \"https://mcp.example/v1\"\ntoken = \"\"");
        let err = StdioSpec::parse("srv", empty_bearer).expect_err("refuse");
        assert!(err.contains("token"), "{err}");
        // A remote table with no token is legal: an endpoint may be public.
        let spec = StdioSpec::parse("srv", table("url = \"https://mcp.example/v1\""))
            .expect("a url alone binds an endpoint");
        assert_eq!(spec.url.as_deref(), Some("https://mcp.example/v1"));
        assert_eq!(spec.token, None);
        // A typo'd key is refused rather than ignored.
        let err =
            StdioSpec::parse("srv", table("command = \"x\"\ntimout_ms = 5")).expect_err("refuse");
        assert!(err.contains("timout_ms"), "{err}");
        // A zero deadline would mean "never wait", which is a guaranteed
        // spurious timeout, not a choice.
        let err =
            StdioSpec::parse("srv", table("command = \"x\"\ntimeout_ms = 0")).expect_err("refuse");
        assert!(err.contains("timeout_ms"), "{err}");
        // A key outside the namespace alphabet cannot name a namespace.
        let err = StdioSpec::parse("Fixture Server", table("command = \"x\"")).expect_err("refuse");
        assert!(err.contains("[a-z0-9_-]+"), "{err}");
    }
}
