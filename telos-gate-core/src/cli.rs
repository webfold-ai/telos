//! Command line of the `telos-gate` binary, parsed and checked without touching the filesystem
//! or the network (so it is testable here).
//!
//! ```text
//! telos-gate --token-file PATH --receipts PATH [--listen 127.0.0.1:8099]
//!            [--cedar PATH --zen PATH] [--tenant UUID] [--max-connections N] [--behind-tls-proxy]
//!            [--policy-token-file PATH]
//! ```
//!
//! The service speaks plain HTTP, so a non-loopback `--listen` is refused unless
//! `--behind-tls-proxy` says TLS is terminated in front of it. The token is read from a file
//! (never an argument: arguments show up in `ps`).

use std::net::SocketAddr;
use std::path::PathBuf;

/// The usage text.
pub const USAGE: &str = "usage: telos-gate --token-file <path> --receipts <path> [--listen <ip:port>]\n\
  [--cedar <path> --zen <path>] [--tenant <uuid>] [--max-connections <n>] [--behind-tls-proxy]\n\
\n\
  --token-file   bearer token callers must present (>= 16 characters)\n\
  --receipts     durable receipt log (JSON lines, fsynced, mode 0600); its directory must exist\n\
  --listen       default 127.0.0.1:8099; a non-loopback address needs --behind-tls-proxy\n\
  --cedar/--zen  policy sources; without them the bundled permit-by-default bundle is used (loudly)\n\
  --tenant       tenant UUID recorded in receipts (default: the nil UUID)\n\
  --policy-token-file  enable the internal Worker policy binding with a distinct secret file; requires explicit policy and tenant\n";

/// Parsed settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub listen: SocketAddr,
    pub token_file: PathBuf,
    pub policy_token_file: Option<PathBuf>,
    pub receipts: PathBuf,
    pub cedar: Option<PathBuf>,
    pub zen: Option<PathBuf>,
    pub tenant: String,
    pub max_connections: usize,
    pub behind_tls_proxy: bool,
}

/// `Ok(None)` for `--help`.
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Config>, String> {
    let mut it = args.into_iter();
    let (mut listen, mut token_file, mut receipts, mut cedar, mut zen) =
        (None, None, None, None, None);
    let mut tenant = "00000000-0000-0000-0000-000000000000".to_string();
    let mut policy_token_file = None;
    let (mut max_connections, mut behind) = (64usize, false);
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--listen" => listen = Some(value("--listen")?),
            "--token-file" => token_file = Some(PathBuf::from(value("--token-file")?)),
            "--policy-token-file" => {
                policy_token_file = Some(PathBuf::from(value("--policy-token-file")?))
            }
            "--receipts" => receipts = Some(PathBuf::from(value("--receipts")?)),
            "--cedar" => cedar = Some(PathBuf::from(value("--cedar")?)),
            "--zen" => zen = Some(PathBuf::from(value("--zen")?)),
            "--tenant" => tenant = value("--tenant")?,
            "--max-connections" => {
                max_connections = value("--max-connections")?
                    .parse()
                    .map_err(|_| "--max-connections must be a number".to_string())?
            }
            "--behind-tls-proxy" => behind = true,
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    let listen: SocketAddr = listen
        .unwrap_or_else(|| "127.0.0.1:8099".to_string())
        .parse()
        .map_err(|_| "--listen must be ip:port".to_string())?;
    if !listen.ip().is_loopback() && !behind {
        return Err("--listen is not a loopback address: this service speaks plain HTTP; terminate TLS in front of it and pass --behind-tls-proxy".into());
    }
    if cedar.is_some() != zen.is_some() {
        return Err("--cedar and --zen go together".into());
    }
    if !(1..=10_000).contains(&max_connections) {
        return Err("--max-connections must be between 1 and 10000".into());
    }
    if tenant.len() != 36 || !tenant.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Err("--tenant must be a UUID".into());
    }
    if policy_token_file.is_some()
        && (cedar.is_none() || zen.is_none() || !crate::policy_binding::valid_tenant(&tenant))
    {
        return Err(
            "--policy-token-file requires explicit --cedar, --zen and a canonical non-nil --tenant"
                .into(),
        );
    }
    Ok(Some(Config {
        listen,
        token_file: token_file.ok_or("--token-file is required")?,
        policy_token_file,
        receipts: receipts.ok_or("--receipts is required")?,
        cedar,
        zen,
        tenant,
        max_connections,
        behind_tls_proxy: behind,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Option<Config>, String> {
        parse_args(a.iter().map(|s| s.to_string()))
    }

    #[test]
    fn a_minimal_command_line_gets_safe_defaults() {
        let c = p(&["--token-file", "/run/t", "--receipts", "/var/r.jsonl"])
            .unwrap()
            .unwrap();
        assert_eq!(c.listen, "127.0.0.1:8099".parse().unwrap());
        assert_eq!(c.max_connections, 64);
        assert!(c.cedar.is_none() && !c.behind_tls_proxy);
    }

    #[test]
    fn required_flags_and_pairs() {
        assert!(p(&["--receipts", "r"]).is_err());
        assert!(p(&["--token-file", "t"]).is_err());
        assert!(p(&["--token-file", "t", "--receipts", "r", "--cedar", "c"]).is_err());
        assert!(p(&[
            "--token-file",
            "t",
            "--receipts",
            "r",
            "--cedar",
            "c",
            "--zen",
            "z"
        ])
        .is_ok());
        assert_eq!(p(&["--help"]), Ok(None));
        assert!(
            p(&["--token", "x"]).is_err(),
            "a token is never an argument"
        );
        assert!(p(&["--token-file"]).is_err());
    }

    #[test]
    fn non_loopback_needs_the_tls_proxy_acknowledgement() {
        let base = ["--token-file", "t", "--receipts", "r"];
        let with = |extra: &[&str]| p(&[&base[..], extra].concat());
        assert!(with(&["--listen", "0.0.0.0:8099"]).is_err());
        assert!(with(&["--listen", "192.0.2.5:8099"]).is_err());
        assert!(with(&["--listen", "0.0.0.0:8099", "--behind-tls-proxy"]).is_ok());
        assert!(with(&["--listen", "[::1]:8099"]).is_ok());
        assert!(with(&["--listen", "localhost"]).is_err());
    }

    #[test]
    fn numbers_and_tenant_are_checked() {
        let base = ["--token-file", "t", "--receipts", "r"];
        let with = |extra: &[&str]| p(&[&base[..], extra].concat());
        assert!(with(&["--max-connections", "0"]).is_err());
        assert!(with(&["--max-connections", "x"]).is_err());
        assert!(with(&["--tenant", "not-a-uuid"]).is_err());
        assert!(with(&["--tenant", "123e4567-e89b-12d3-a456-426614174000"]).is_ok());
    }

    #[test]
    fn policy_binding_requires_explicit_policy_and_tenant() {
        let base = [
            "--token-file",
            "t",
            "--receipts",
            "r",
            "--policy-token-file",
            "p",
        ];
        let with = |extra: &[&str]| p(&[&base[..], extra].concat());
        assert!(with(&[]).is_err());
        assert!(with(&["--cedar", "c", "--zen", "z"]).is_err());
        let config = with(&[
            "--cedar",
            "c",
            "--zen",
            "z",
            "--tenant",
            "123e4567-e89b-12d3-a456-426614174000",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(config.policy_token_file, Some(PathBuf::from("p")));
    }
}
