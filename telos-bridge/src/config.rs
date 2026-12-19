//! The command line, parsed and checked without touching the filesystem or the
//! network (so it is testable), and the listen-address rule: a non-loopback
//! address is HTTPS only.

use std::net::SocketAddr;
use std::path::PathBuf;

pub const USAGE: &str = "usage: telos-bridge --token-file <path> --receipts <path> [--tenant <uuid>]\n\
  [--listen <ip:port>] [--cert <pem> --key <pem>] [--principal <name>]\n\
  [--memory-bin <path>] [--orca-bin <path>] [--max-connections <n>]\n\
\n\
  --token-file   0400 slot holding the bearer token callers must present (>= 32 chars)\n\
  --receipts     durable decision-receipt log (JSON lines, fsynced); its directory must exist\n\
  --tenant       Cedar principal / receipt tenant (a UUID; default the nil UUID)\n\
  --listen       default 127.0.0.1:8766; a non-loopback address REQUIRES --cert/--key (HTTPS)\n\
  --cert/--key   TLS leaf and key from the estate CA (both or neither)\n\
  --principal    label for the caller this token is bound to (default local)\n\
  --memory-bin   the telos-mcp binary (default telos-mcp, resolved through PATH)\n\
  --orca-bin     the orca binary (default orca, resolved through PATH)\n\
  --max-connections  in-flight connection ceiling (default 64)";

/// Parsed settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub listen: SocketAddr,
    pub token_file: PathBuf,
    pub receipts: PathBuf,
    pub tenant: String,
    pub principal: String,
    pub cert: Option<PathBuf>,
    pub key: Option<PathBuf>,
    pub memory_bin: PathBuf,
    pub orca_bin: PathBuf,
    pub max_connections: usize,
}

impl Config {
    /// True when the listener is HTTPS (a certificate is configured).
    #[must_use]
    pub fn tls(&self) -> bool {
        self.cert.is_some() && self.key.is_some()
    }
}

fn principal_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

fn uuid_like(s: &str) -> bool {
    s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// `Ok(None)` for `--help`.
///
/// # Errors
/// A message naming the first rule the command line breaks.
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Config>, String> {
    let mut it = args.into_iter();
    let (mut listen, mut token_file, mut receipts) = (None, None, None);
    let (mut cert, mut key) = (None, None);
    let mut tenant = "00000000-0000-0000-0000-000000000000".to_string();
    let mut principal = "local".to_string();
    let mut memory_bin = PathBuf::from("telos-mcp");
    let mut orca_bin = PathBuf::from("orca");
    let mut max_connections = 64usize;
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "-h" | "--help" => return Ok(None),
            "--listen" => listen = Some(value("--listen")?),
            "--token-file" => token_file = Some(PathBuf::from(value("--token-file")?)),
            "--receipts" => receipts = Some(PathBuf::from(value("--receipts")?)),
            "--tenant" => tenant = value("--tenant")?,
            "--principal" => principal = value("--principal")?,
            "--cert" => cert = Some(PathBuf::from(value("--cert")?)),
            "--key" => key = Some(PathBuf::from(value("--key")?)),
            "--memory-bin" => memory_bin = PathBuf::from(value("--memory-bin")?),
            "--orca-bin" => orca_bin = PathBuf::from(value("--orca-bin")?),
            "--max-connections" => {
                max_connections = value("--max-connections")?
                    .parse()
                    .map_err(|_| "--max-connections must be a number".to_string())?
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    let listen: SocketAddr = listen
        .unwrap_or_else(|| "127.0.0.1:8766".to_string())
        .parse()
        .map_err(|_| "--listen must be ip:port".to_string())?;
    if !(1..=10_000).contains(&max_connections) {
        return Err("--max-connections must be between 1 and 10000".into());
    }
    if cert.is_some() != key.is_some() {
        return Err("--cert and --key go together".into());
    }
    if !listen.ip().is_loopback() && cert.is_none() {
        return Err(format!(
            "--listen {listen} is not loopback: this endpoint speaks HTTPS only off the loopback, so --cert/--key are required"
        ));
    }
    if !uuid_like(&tenant) {
        return Err("--tenant must be a UUID".into());
    }
    if !principal_ok(&principal) {
        return Err("--principal must be 1..=64 of [A-Za-z0-9._:-]".into());
    }
    Ok(Some(Config {
        listen,
        token_file: token_file.ok_or("--token-file is required")?,
        receipts: receipts.ok_or("--receipts is required")?,
        tenant,
        principal,
        cert,
        key,
        memory_bin,
        orca_bin,
        max_connections,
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
        let c = p(&["--token-file", "t", "--receipts", "r.jsonl"]).unwrap().unwrap();
        assert_eq!(c.listen, "127.0.0.1:8766".parse().unwrap());
        assert_eq!(c.tenant, "00000000-0000-0000-0000-000000000000");
        assert_eq!(c.principal, "local");
        assert!(!c.tls());
        assert!(p(&["--help"]).unwrap().is_none());
    }

    #[test]
    fn required_flags_and_pairs() {
        for bad in [
            vec!["--receipts", "r"],
            vec!["--token-file", "t"],
            vec!["--token-file", "t", "--receipts", "r", "--cert", "c"],
            vec!["--token-file", "t", "--receipts", "r", "--key", "k"],
            vec!["--token-file", "t", "--receipts", "r", "--tenant", "nope"],
            vec!["--token-file", "t", "--receipts", "r", "--max-connections", "0"],
            vec!["--token-file", "t", "--receipts", "r", "--token", "x"],
        ] {
            assert!(p(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_remote_listen_requires_tls() {
        let base = ["--token-file", "t", "--receipts", "r"];
        let with = |extra: &[&str]| p(&[&base[..], extra].concat());
        assert!(with(&["--listen", "100.85.73.31:8766"]).is_err());
        assert!(with(&["--listen", "0.0.0.0:8766"]).is_err());
        assert!(with(&["--listen", "100.85.73.31:8766", "--cert", "c", "--key", "k"]).is_ok());
        assert!(with(&["--listen", "127.0.0.1:8766"]).is_ok());
    }
}
