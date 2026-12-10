//! Private trial workspaces and the fail-closed evaluation namespace check.

use std::fs::{self, DirBuilder, File};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

/// One unique host-backed directory exposed to a single evaluation process.
/// Its root is removed on drop only if the path still names the directory this
/// value created; symlink replacement or inode replacement prevents cleanup.
pub struct TrialWork {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl TrialWork {
    /// Create a private, never-reused trial root directly below `/tmp`.
    /// Creation uses 192 bits from the OS random source and atomic `mkdir`;
    /// at most 32 collisions are tried, so creation cost is bounded.
    pub fn new() -> anyhow::Result<Self> {
        let mut random = File::open("/dev/urandom")?;
        for _ in 0..32 {
            let mut nonce = [0_u8; 24];
            random.read_exact(&mut nonce)?;
            let name = nonce
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let path = Path::new("/tmp").join(format!("intent-trial-{name}"));
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&path) {
                Ok(()) => {
                    let metadata = match fs::symlink_metadata(&path) {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            let _ = fs::remove_dir(&path);
                            return Err(error.into());
                        }
                    };
                    if !metadata.file_type().is_dir() {
                        let _ = fs::remove_dir(&path);
                        anyhow::bail!("new trial root is not a directory");
                    }
                    return Ok(Self {
                        path,
                        device: metadata.dev(),
                        inode: metadata.ino(),
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        }
        anyhow::bail!("could not allocate a unique trial directory after 32 attempts")
    }

    pub fn as_path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TrialWork {
    /// Removing a trial is proportional to its entry count and file bytes;
    /// `remove_dir_all` removes symlinks as entries without following them.
    fn drop(&mut self) {
        let Ok(metadata) = fs::symlink_metadata(&self.path) else {
            return;
        };
        if metadata.file_type().is_dir()
            && metadata.dev() == self.device
            && metadata.ino() == self.inode
        {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Execute a real probe under the same namespace used for evaluated commands.
/// Namespace support and the required mounts are mandatory: errors refuse the
/// scored run instead of falling back to the host process environment.
pub fn preflight(work: &Path) -> anyhow::Result<()> {
    let host_home = std::env::var("HOME").unwrap_or_default();
    let host_checkout = format!("{host_home}/Workspace/intent/Cargo.toml");
    let script = format!(
        "set -u; fail() {{ printf 'evaluation preflight failed: %s\\n' \"$1\" >&2; exit 97; }}; [ \"$HOME\" = \"{home}\" ] || fail 'HOME is not private'; [ \"$TMPDIR\" = /tmp ] || fail 'TMPDIR is not private'; [ \"$PATH\" = /usr/bin:/bin ] || fail 'PATH is not fixed'; [ -z \"${{INTENT_PREFLIGHT_SECRET+x}}\" ] || fail 'host environment reached child'; [ -w /work ] || fail 'trial bind is not writable'; [ -w /tmp ] || fail 'private temp is not writable'; [ ! -r \"$1\" ] || fail 'host checkout is visible'; printf isolated",
        home = telos_agent::tools::sandbox::EVALUATION_HOME
    );
    let mut command = telos_agent::tools::sandbox::evaluation_command(
        work,
        "sh",
        &["-c", script.as_str(), "sh", host_checkout.as_str()],
    )
    .map_err(anyhow::Error::msg)?;
    command.env("INTENT_PREFLIGHT_SECRET", "must-not-enter-the-namespace");
    let output = command.output()?;
    if !output.status.success() || output.stdout != b"isolated" {
        anyhow::bail!(
            "evaluation namespace preflight refused (status {}; stderr: {})",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}
