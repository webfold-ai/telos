//! `telos-bridge`: the governed MCP bridge from 0sec to local Telos and Orca.
//!
//! ```text
//! telos-bridge --token-file <0400 slot> --receipts <jsonl> [--tenant <uuid>]
//!              [--listen <ip:port>] [--cert <pem> --key <pem>] [--principal <name>]
//!              [--memory-bin <path>] [--orca-bin <path>] [--max-connections <n>]
//! ```
//!
//! Startup fails closed: no private token slot, no policy, no receipt log, no
//! TLS off the loopback, no listener. Nothing logs the token.

use std::net::TcpListener;
use std::process::ExitCode;
use std::sync::Arc;

use telos_bridge::backends::{work_dir_or_home, LocalBackends};
use telos_bridge::bridge::Bridge;
use telos_bridge::config::{parse_args, USAGE};
use telos_bridge::http::{serve, Limits};
use telos_bridge::policy::BridgePolicy;
use telos_bridge::server::McpEndpoint;
use telos_bridge::slot;
use telos_bridge::tls;
use telos_gate_core::receipt_log::FileReceiptLog;

fn run() -> Result<(), String> {
    let Some(cfg) = parse_args(std::env::args().skip(1))? else {
        print!("{USAGE}");
        return Ok(());
    };

    let token = slot::load(&cfg.token_file).map_err(|e| e.to_string())?;
    let policy = Arc::new(BridgePolicy::embedded()?);
    let receipts = Arc::new(
        FileReceiptLog::open(&cfg.receipts)
            .map_err(|e| format!("receipt log {}: {}", cfg.receipts.display(), e.kind()))?,
    );
    let backends = Arc::new(LocalBackends::new(cfg.memory_bin.clone(), cfg.orca_bin.clone(), work_dir_or_home()));
    let bridge = Arc::new(Bridge::new(
        policy,
        receipts,
        cfg.receipts.clone(),
        backends,
        cfg.tenant.clone(),
        cfg.principal.clone(),
    ));
    let endpoint = Arc::new(McpEndpoint::new(bridge, token.clone()));
    let tls_config = match (&cfg.cert, &cfg.key) {
        (Some(cert), Some(key)) => Some(tls::load(cert, key)?),
        _ => None,
    };

    let listener = TcpListener::bind(cfg.listen)
        .map_err(|e| format!("cannot listen on {}: {}", cfg.listen, e.kind()))?;
    let mut server = serve(
        listener,
        endpoint,
        tls_config,
        Limits { max_connections: cfg.max_connections, ..Limits::default() },
    )
    .map_err(|e| format!("cannot serve: {e}"))?;
    eprintln!(
        "telos-bridge listening on {} ({}, principal {}, tenant {}, token slot {} loaded {})",
        server.addr(),
        if cfg.tls() { "https" } else { "http on loopback only" },
        cfg.principal,
        cfg.tenant,
        cfg.token_file.display(),
        token.label()
    );
    server.wait();
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("telos-bridge: {msg}");
            ExitCode::from(2)
        }
    }
}
