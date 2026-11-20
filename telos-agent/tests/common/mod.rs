//! The dispatch seam the tool tests cross, shared by `tools_core.rs` (the file
//! tools) and `tools_webfetch.rs` (C8). One `SessionHost` recipe and one
//! `ToolResult` accessor, so a case in either target opens a host and dispatches
//! a call the same way. Not a test target: cargo builds it only through the
//! `mod common;` in each test that declares it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_agent::seam;
use telos_agent::types::{ApprovalMode, ToolCall, ToolResult, Toolset};

static N: AtomicU64 = AtomicU64::new(0);

/// A temporary work directory removed on drop.
pub struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A work directory named by `label`, unique within this process.
pub fn workdir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("intent-tools-{label}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).expect("mkdir work dir");
    Dir(p)
}

/// A recording host in sovereign approval mode, rooted at `dir`.
pub fn host(dir: &Path) -> telos_agent::SessionHost {
    let mut host = telos_agent::SessionHost::open(
        &dir.join("events.jsonl"),
        dir,
        "mock/recorded",
        telos_agent::approvals::NamedMode::new(Some(ApprovalMode::Sovereign)),
        Toolset::Coding,
        "tools",
        None,
    )
    .expect("open host");
    // INTENT-W44: this suite is about the tool bodies, not about deployment authority, so
    // the fixture names a current deployment; without one the seam's authority gate
    // refuses every call before reaching what is under test. The gate's own
    // refusals are covered in `src/seam_tests.rs`.
    let (deployment, authority) = telos_agent::host::stub_deployment(7, "tools-fixture");
    host.set_deployment(deployment, authority);
    host
}

/// The one dispatch seam: `seam::dispatch` → `host::run_tool_once`.
pub fn dispatch(
    host: &mut telos_agent::SessionHost,
    name: &str,
    args: serde_json::Value,
) -> ToolResult {
    let call = ToolCall {
        call_id: format!("call_{name}"),
        name: name.into(),
        args,
    };
    seam::dispatch(host, &call, 0).expect("dispatch")
}

/// A result's typed error as a string, empty when the call carried none. The
/// single site that clones it out of the result.
pub fn reason(result: &ToolResult) -> String {
    result.error.clone().unwrap_or_default()
}
