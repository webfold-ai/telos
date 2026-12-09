//! In-fragment byte-path containment core for `path_jail` (W15-T4).
//!
//! A path arrives as a sequence of segment *kinds* (the boundary in
//! `telos-agent::tools::path_jail` classifies `Path::components()` into these
//! integers). The core decides whether lexical normalization keeps the path at or
//! below its starting directory: no `..` above depth zero, and no absolute root
//! reset. Symlink resolution and OS mapping are *not* here — they are the
//! encoding boundary, tested in `path_jail`.

use telos_pure_core::pure_core;

/// Segment kind: an ordinary component (`a`, `b.txt`, …).
pub const NORMAL: i64 = 0;
/// Segment kind: `..`.
pub const PARENT: i64 = 1;
/// Segment kind: an absolute root (`/`, a Windows prefix, …).
pub const ABSOLUTE: i64 = 2;
/// Segment kind: `.` (ignored).
pub const CURDIR: i64 = 3;

/// True when a path's segment kinds never climb above the starting directory and
/// never reset to an absolute root.
///
/// This is the admitted fragment of the path jail: `stays_inside` false is a
/// denial. It tracks depth only; the caller canonicalizes the deepest existing
/// ancestor to catch symlink escapes.
#[pure_core]
pub fn stays_inside(kinds: &[i64]) -> bool {
    let mut depth: i64 = 0;
    let mut ok: bool = true;
    let mut i: usize = 0;
    while i < kinds.len() {
        let k = kinds[i];
        if k == ABSOLUTE {
            ok = false;
        } else if k == PARENT {
            if depth > 0 {
                depth -= 1;
            } else {
                ok = false;
            }
        } else if k == NORMAL {
            depth += 1;
        }
        // CURDIR and any unknown kind are no-ops.
        i += 1;
    }
    ok
}
