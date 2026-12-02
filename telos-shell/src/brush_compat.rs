//! brush-core 0.2.16 → the API surface pi-shell needs.
//!
//! brush-core 0.2.16 (the version whose base API pi-shell's 39k LoC was
//! written against) has 2 non-exhaustive match bugs in its own src (fixed
//! in the vendored copy at vendor/brush-core). But it also lacks the
//! JobSelector/SpawnObserver/DescriptorPath types and the pathsearch
//! blocking fns that pi-shell's code references — those were added in
//! brush-core 0.2.x intermediate versions that were never published.
//!
//! This module defines the missing types as thin wrappers over what
//! brush-core 0.2.16 does have, so pi-shell compiles without a full
//! API-drift rewrite to 0.5.0 (which is a separate, larger job).

use std::path::PathBuf;

pub mod jobs {

    //! Job selection — a re-export over brush-core 0.2.16's JobManager.
    pub use brush_core::jobs::{Job, JobManager, JobState, JobTask, JobTaskWaitResult};
}

pub mod openfiles {
    //! DescriptorPath was brush-core 0.2.x's name for an open-file descriptor
    //! path; 0.2.16 calls it OpenFile. Same shape, different name.
    pub use brush_core::openfiles::{OpenFile, OpenFiles};
    /// `DescriptorPath` is `OpenFile` in brush-core 0.2.16's API.
    pub type DescriptorPath = OpenFile;
}

/// pathsearch — brush-core 0.2.16 doesn't export a standalone pathsearch
/// module; the search lives in shell.rs's own code. Provide thin wrappers
/// so the import sites compile.
pub mod pathsearch {
    use std::path::{Path, PathBuf};

    /// `is_executable` was a standalone fn in earlier brush-core 0.2.x
    /// versions. In 0.2.16 the check is inline in shell.rs.
    #[must_use]
    pub fn is_executable(path: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            path.is_file() && path.metadata().map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            path.is_file()
        }
    }

    /// `find_executable` was a standalone fn in earlier 0.2.x versions.
    pub fn find_executable(filename: &str, paths: &[PathBuf]) -> Option<PathBuf> {
        for dir in paths {
            let candidate = dir.join(filename);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    /// `resolve_executable_blocking` — same shape, different name.
    pub fn resolve_executable_blocking(
        filename: &str,
        paths: &[PathBuf],
    ) -> Option<PathBuf> {
        find_executable(filename, paths)
    }

    /// `find_executables_blocking` — find all matches.
    pub fn find_executables_blocking(filename: &str, paths: &[PathBuf]) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for dir in paths {
            let candidate = dir.join(filename);
            if is_executable(&candidate) {
                out.push(candidate);
            }
        }
        out
    }
}

/// `SpawnObserver` was a trait in earlier brush-core 0.2.x versions that
/// let the caller know when a process spawned. It was removed in 0.2.16.
/// The SpawnRegistry's observe_spawn method replaces it — the caller calls
/// it directly instead of being notified via a trait hook.
pub trait SpawnObserver {
    fn on_spawn(&self, pid: i32, pgid: Option<i32>);
}

/// `sys::fs::normalize_shell_path` was a fn in earlier 0.2.x versions.
pub fn normalize_shell_path(path: &str) -> PathBuf {
    expand_tilde(path)
}

fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var("HOME").ok() {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

/// `xutf::width_char` — the xutf crate isn't published at 0.2.4. Use
/// unicode-width instead (same face, same package family).
pub mod xutf {
    #[must_use]
    pub fn width_char(c: char) -> usize {
        unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)
    }
}
