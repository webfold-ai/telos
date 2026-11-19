//! The fixture root, the `statvfs(2)` stub and the readers shared by the
//! `host_snapshot` and `host_snapshot_disk` targets. Both sample through this one
//! fixture: two private copies of it could drift, and a drifted fixture is a
//! green gate over a different test.
//!
//! `telos-runtime/src/host.rs` is path-included here as well as wired
//! into `lib.rs`, so the identical bytes compile as a library module and as a
//! test-target module — once per target that names this file with `#[path]`.
//!
//! Cargo registers `tests/*.rs` as integration-test targets but not
//! `tests/<dir>/*.rs`, so this file is a module of the two targets rather than a
//! target of its own; `crates/intent-cli/tests/fleet/mod.rs` is the same shape.
//!
//! `#![allow(dead_code)]`: a helper here reaches one target and not the other —
//! `sampler_for` and `MIB` are used by `host_snapshot` alone, `GIB` and `at` by
//! both — and an unused item in a private module is a warning, not a defect.

#![allow(dead_code)]

#[path = "../../src/host.rs"]
pub mod host;

use host::{Field, FsStat, HostSampler, StatVfs, Unknown};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static N: AtomicU64 = AtomicU64::new(0);

pub const GIB: u64 = 1024 * 1024 * 1024;
pub const MIB: u64 = 1024 * 1024;

/// A root shaped like `/proc` and `/sys/fs/cgroup`, removed on drop.
pub struct Fixture {
    pub root: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Fixture {
    pub fn new(label: &str) -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "intent-host-snapshot-{label}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create fixture root");
        Self { root }
    }

    pub fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        std::fs::create_dir_all(path.parent().expect("rel has a parent"))
            .expect("create fixture directory");
        std::fs::write(&path, text).expect("write fixture file");
    }

    /// Replace a file with a *directory* of the same name. Reading it fails with
    /// `EISDIR` whatever the uid, which is a deterministic "present and
    /// unreadable" where a `chmod 000` would be root-dependent.
    pub fn unreadable(&self, rel: &str) {
        let path = self.root.join(rel);
        std::fs::remove_file(&path).expect("remove fixture file");
        std::fs::create_dir(&path).expect("replace fixture file with a directory");
    }

    pub fn remove(&self, rel: &str) {
        let _ = std::fs::remove_file(self.root.join(rel));
    }

    /// The whole healthy shape: 64 GiB of RAM, four CPUs, all three PSI files
    /// at zero, an unbounded memory limit and no pressure. A zero reading
    /// everywhere, which is the ordinary reading and not a hole.
    pub fn healthy(self) -> Self {
        self.write(
            "proc/meminfo",
            "MemTotal:       67108864 kB\n\
             MemFree:        33554432 kB\n\
             MemAvailable:   33554432 kB\n\
             SwapTotal:             0 kB\n\
             HugePages_Total:       0\n",
        );
        self.write(
            "proc/cpuinfo",
            "processor\t: 0\nvendor_id\t: GenuineIntel\n\n\
             processor\t: 1\nvendor_id\t: GenuineIntel\n\n\
             processor\t: 2\nvendor_id\t: GenuineIntel\n\n\
             processor\t: 3\nvendor_id\t: GenuineIntel\n",
        );
        self.write(
            "proc/self/status",
            "Name:\tintent\nState:\tR (running)\nCpus_allowed_list:\t0-3\nMems_allowed_list:\t0\n",
        );
        for resource in ["cpu", "memory", "io"] {
            self.write(
                &format!("proc/pressure/{resource}"),
                "some avg10=0.00 avg60=0.00 avg300=0.00 total=0\n\
                 full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
            );
        }
        self.write("sys/fs/cgroup/memory.max", "max\n");
        self.write("sys/fs/cgroup/memory.current", "1048576\n");
        self.write(
            "sys/fs/cgroup/memory.stat",
            "anon 1048576\nfile 0\nkernel 0\nslab 4096\nsock 0\nshmem 0\n",
        );
        self.write("sys/fs/cgroup/cpu.max", "max 100000\n");
        self.write("sys/fs/cgroup/cpuset.cpus.effective", "0-3\n");
        self
    }
}

/// A `statvfs(2)` that answers from a table, so a fixture supplies numbers
/// without a filesystem that has them. `calls` is shared so a test can read
/// which paths were asked after the sampler has taken ownership of the stub.
pub struct StubStatVfs {
    answers: Vec<(PathBuf, Result<FsStat, Unknown>)>,
    calls: Rc<RefCell<Vec<PathBuf>>>,
}

impl StubStatVfs {
    pub fn new(answers: Vec<(PathBuf, Result<FsStat, Unknown>)>) -> Self {
        Self {
            answers,
            calls: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// A handle to the paths this provider was asked about.
    pub fn calls(&self) -> Rc<RefCell<Vec<PathBuf>>> {
        Rc::clone(&self.calls)
    }
}

impl StatVfs for StubStatVfs {
    fn statvfs(&self, path: &Path) -> Result<FsStat, Unknown> {
        self.calls.borrow_mut().push(path.to_path_buf());
        for (key, answer) in &self.answers {
            if key == path {
                return answer.clone();
            }
        }
        Err(Unknown::Absent)
    }
}

pub fn stat(total: u64, available: u64, inodes: u64) -> FsStat {
    FsStat {
        block_size: 4096,
        total_bytes: total,
        available_bytes: available,
        total_inodes: inodes,
        available_inodes: inodes,
    }
}

/// The default sampler for a fixture: `disk` on the root answered with 500 GiB
/// free, `tmpfs` on `/tmp` with 8 GiB.
pub fn sampler_for(fixture: &Fixture) -> HostSampler {
    let answers = vec![
        (
            fixture.root.clone(),
            Ok(stat(900 * GIB, 500 * GIB, 60_000_000)),
        ),
        (
            fixture.root.join("tmp"),
            Ok(stat(16 * GIB, 8 * GIB, 2_000_000)),
        ),
    ];
    HostSampler::new(&fixture.root, Box::new(StubStatVfs::new(answers)))
}

/// A fixed instant, so every sample in either target carries the same stamp and
/// a staleness test is arithmetic rather than a race.
pub fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

/// The value of a known field, with the field name in the panic. A field that
/// read `Unknown` fails here rather than defaulting.
pub fn value<T: Clone>(field: &Field<T>, what: &str) -> T {
    match field.value() {
        Some(value) => value.clone(),
        None => panic!("{what}: expected a reading, got {:?}", field.reason()),
    }
}
