//! `control_harness` — the static gates' red-control fixtures.
//!
//! `run_controls` stays in `gates.rs` beside the `GATES` table it exercises; the
//! throwaway fixture directory, the fixture writer and the "this gate must go
//! red on this violation" driver it is built from live here. Split out for line
//! headroom (the 1200-line per-file cap); the code below is byte for byte what
//! was in `gates.rs`.

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::Gate;

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);
pub(super) struct FixtureDir(PathBuf);
impl FixtureDir {
    pub(super) fn new(label: &str) -> Result<Self> {
        for _ in 0..32 {
            let serial = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "intent-static-gates-{}-{serial}-{label}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(error).with_context(|| format!("create {}", path.display()))
                }
            }
        }
        bail!("could not allocate a unique static-gate fixture directory")
    }
    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn write(path: &Path, contents: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents).with_context(|| format!("write fixture {}", path.display()))
}

pub(super) fn control_red(
    name: &str,
    setup: impl FnOnce(&Path) -> Result<()>,
    gate: Gate,
) -> Result<()> {
    let fixture = FixtureDir::new(name)?;
    setup(fixture.path())?;
    if gate(fixture.path()).is_empty() {
        bail!("control[{name}] passed on violating fixture")
    }
    println!("ok   control[{name}]: red as required");
    Ok(())
}
