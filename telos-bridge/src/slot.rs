//! The bearer-token slot: a 0400 file the bridge reads once at startup.
//!
//! Everything here fails closed and names only the path and the reason, never
//! the value: a token that cannot be shown to be private is not loaded at all.

use std::path::{Path, PathBuf};

/// Shortest token accepted (the gate service's own floor is 16; this endpoint
/// faces a network, so it asks for more).
pub const MIN_TOKEN_CHARS: usize = 32;

/// A loaded token. `Debug` is redacted so it cannot reach a log by accident.
#[derive(Clone)]
pub struct Token(String);

impl Token {
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    /// A token built from a literal: tests only.
    #[cfg(test)]
    #[must_use]
    pub fn for_test(value: &str) -> Self {
        Self(value.to_string())
    }

    /// A stable, non-reversible label for logs. Never the token.
    #[must_use]
    pub fn label(&self) -> String {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(self.0.as_bytes());
        format!("sha256:{}…", hex8(&digest[..4]))
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

fn hex8(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Why a slot was refused. The message never contains the file's contents.
#[derive(Debug)]
pub struct SlotError(pub String);

impl std::fmt::Display for SlotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SlotError {}

/// Read and validate `path`.
///
/// Refused: not a regular file; any group/other permission bit; an owner other
/// than the effective uid; fewer than [`MIN_TOKEN_CHARS`] characters; any
/// whitespace or control character; invalid UTF-8.
pub fn load(path: &Path) -> Result<Token, SlotError> {
    use std::os::unix::fs::MetadataExt;

    let meta = std::fs::metadata(path).map_err(|e| {
        SlotError(format!("token slot {}: {}", path.display(), e.kind()))
    })?;
    if !meta.is_file() {
        return Err(SlotError(format!(
            "token slot {}: not a regular file",
            path.display()
        )));
    }
    let euid = unsafe { libc::geteuid() };
    if meta.uid() != euid {
        return Err(SlotError(format!(
            "token slot {}: owned by uid {}, not the bridge's uid {}",
            path.display(),
            meta.uid(),
            euid
        )));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(SlotError(format!(
            "token slot {}: mode {:04o} is not private (0400 required: group/other must have no access)",
            path.display(),
            meta.mode() & 0o777
        )));
    }
    let raw = std::fs::read(path)
        .map_err(|e| SlotError(format!("token slot {}: {}", path.display(), e.kind())))?;
    let text = String::from_utf8(raw)
        .map_err(|_| SlotError(format!("token slot {}: not UTF-8", path.display())))?;
    let token = text.trim();
    if token.chars().count() < MIN_TOKEN_CHARS {
        return Err(SlotError(format!(
            "token slot {}: shorter than {MIN_TOKEN_CHARS} characters",
            path.display()
        )));
    }
    if token.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(SlotError(format!(
            "token slot {}: contains whitespace or control characters",
            path.display()
        )));
    }
    Ok(Token(token.to_string()))
}

/// The default slot location under a state directory.
#[must_use]
pub fn default_path(state_dir: &Path) -> PathBuf {
    state_dir.join("token")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    fn file(dir: &Path, name: &str, mode: u32, body: &str) -> PathBuf {
        let p = dir.join(name);
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(body.as_bytes()).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("telos-bridge-slot-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const TOKEN: &str = "synthetic-token-0123456789abcdef0123456789abcdef";

    #[test]
    fn a_private_slot_loads() {
        let d = dir("ok");
        let p = file(&d, "token", 0o400, &format!("{TOKEN}\n"));
        let t = load(&p).unwrap();
        assert_eq!(t.as_bytes(), TOKEN.as_bytes());
        assert!(!format!("{t:?}").contains(TOKEN));
        assert!(!t.label().contains(TOKEN));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_shared_slot_is_refused_and_the_value_never_appears() {
        let d = dir("mode");
        for mode in [0o644, 0o440, 0o404, 0o600 | 0o010] {
            let p = file(&d, &format!("t{mode:o}"), mode, TOKEN);
            let e = load(&p).unwrap_err().to_string();
            assert!(e.contains("not private"), "{mode:o}: {e}");
            assert!(!e.contains(TOKEN), "the error leaked the token: {e}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn short_whitespace_and_missing_are_refused_without_the_value() {
        let d = dir("short");
        let p = file(&d, "short", 0o400, "too-short");
        let e = load(&p).unwrap_err().to_string();
        assert!(e.contains("shorter than"), "{e}");
        assert!(!e.contains("too-short"), "{e}");

        let p = file(&d, "space", 0o400, &format!("{} {}", &TOKEN[..20], &TOKEN[20..]));
        let e = load(&p).unwrap_err().to_string();
        assert!(e.contains("whitespace"), "{e}");
        assert!(!e.contains(&TOKEN[..20]), "{e}");

        let e = load(&d.join("absent")).unwrap_err().to_string();
        assert!(e.contains("absent"), "{e}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_directory_is_not_a_slot() {
        let d = dir("dir");
        let e = load(&d).unwrap_err().to_string();
        assert!(e.contains("not a regular file"), "{e}");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
