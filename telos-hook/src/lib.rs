//! telos-hook as a library: the keyed harness (`harness`) is shared by the `telos-hook` binary (git and PreToolUse hooks,
//! `harness-mcp`) and the `telos-mcp` binary (the one MCP surface per session).

pub mod harness;
pub mod policy_cmd;
pub mod policy_reader;
pub mod post_tool;
