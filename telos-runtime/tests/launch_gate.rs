//! INT-STOR-T1b — the launch path consults the host admission, and the two
//! storage floors are the launch path's policy.
//!
//! The decision surface under test is [`telos_runtime::fleet::tick_gated`]: the
//! real reserve-then-launch path of `crate::fleet`, with the real
//! [`LaunchGate`] and the real [`launch_policy`]. The only substitution is the
//! *reading* — a [`HostSampler`] over a fixture root, so the case states the
//! capacity it means instead of inheriting the machine's. `crates/intent-cli`
//! is a binary-only crate, so its `telos-runtime fleet tick` cannot be reached from a
//! test at all; this is the layer below its argument parsing, and the gate code
//! executed here is the gate code it runs.
//!
//! Gate: `cargo test -p telos-runtime --test launch_gate`. Every test name
//! carries the `launch_gate` token, because libtest filters on test names and not
//! on module paths: a name without the token selects zero tests and the gate
//! reports green having run nothing.
//!
//! | test | what it holds |
//! |---|---|
//! | G1 | a filesystem below the byte floor refuses every launch at the real path, takes no lease, and names `bytes_below_floor` — the control's case |
//! | G2 | the same fixture under zero floors launches, so the refusal is the floor and not the gate's plumbing |
//! | G3 | the inode floor refuses independently, with 500 GiB free |
//! | G4 | `f_files == 0` (btrfs) skips the inode arm and names the field, and the byte floor still decides |
//! | G5 | a tick at target consults nothing and launches nothing |
//!
//! **Reserve-before-launch still holds under a refusal.** G1 reads the state file
//! back after the tick: no task moved to `leased` and no generation was bumped,
//! because the gate refuses before the first reservation is taken.

use telos_runtime::fleet::{
    launch_policy, tick_gated, BlockerCause, FleetState, LaunchError, LaunchGate, LaunchRequest,
    TaskState, LAUNCH_MIN_FREE_DISK_BYTES, LAUNCH_MIN_FREE_INODES,
};
use telos_runtime::host::{FsStat, HostSampler, StatVfs, Unknown, Verdict};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const GIB: u64 = 1024 * 1024 * 1024;

static N: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Fixture: a root shaped like `/proc` and `/sys/fs/cgroup`, and a `statvfs(2)`
// answered from a table. The same shape `tests/host_snapshot.rs` builds, kept
// here so this target stands alone rather than sharing another target's module.
// ---------------------------------------------------------------------------

struct Fixture {
    root: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Fixture {
    fn new(label: &str) -> Self {
        let n = N.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "intent-launch-gate-{label}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create fixture root");
        Self { root }
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        std::fs::create_dir_all(path.parent().expect("rel has a parent"))
            .expect("create fixture directory");
        std::fs::write(&path, text).expect("write fixture file");
    }

    /// A healthy machine: 64 GiB of RAM, four CPUs, all three PSI files at
    /// zero, an unbounded memory limit and no pressure. Every capacity figure
    /// here is above `launch_policy`'s memory, CPU and pressure thresholds, so
    /// the storage floors are the only clause under test that can refuse.
    fn healthy(self) -> Self {
        self.write(
            "proc/meminfo",
            "MemTotal:       67108864 kB\n\
             MemFree:        33554432 kB\n\
             MemAvailable:   33554432 kB\n\
             SwapTotal:             0 kB\n",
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

    /// The gate over this root, answering the `disk` target (the root) and the
    /// `tmpfs` target (`/tmp` under the root) from a table.
    fn gate(&self, disk: FsStat) -> LaunchGate {
        let answers = vec![
            (self.root.clone(), Ok(disk)),
            (
                self.root.join("tmp"),
                Ok(stat(16 * GIB, 8 * GIB, 2_000_000)),
            ),
        ];
        LaunchGate::new(
            HostSampler::new(&self.root, Box::new(StubStatVfs { answers })),
            launch_policy(),
        )
    }

    /// A `count`-task population beside this root: approved, dependency-free,
    /// disjoint-path, `pending`. Written and read back through the production
    /// entry point, so the parser and the absolute-path rule are the shipped
    /// ones.
    fn population(&self, label: &str, count: usize, fleet: &[(&str, &str)]) -> FleetState {
        let path = self.root.join(format!("{label}.toml"));
        let mut text = String::from("[fleet]\n");
        for (key, value) in fleet {
            text.push_str(&format!("{key} = {value}\n"));
        }
        for index in 0..count {
            text.push_str(&format!(
                "\n[[task]]\nid = \"t-{index:02}\"\ndepends_on = []\nowned_paths = \
                 [\"/w/fleet/{index:02}.rs\"]\nbase_revision = \"af3ad9a\"\napproved = true\nstate = \
                 \"pending\"\nlease = 0\n"
            ));
        }
        std::fs::write(&path, text).expect("write state");
        FleetState::load(&path).expect("the population parses")
    }
}

fn stat(total: u64, available: u64, inodes: u64) -> FsStat {
    FsStat {
        block_size: 4096,
        total_bytes: total,
        available_bytes: available,
        total_inodes: inodes,
        available_inodes: inodes,
    }
}

struct StubStatVfs {
    answers: Vec<(PathBuf, Result<FsStat, Unknown>)>,
}

impl StatVfs for StubStatVfs {
    fn statvfs(&self, path: &Path) -> Result<FsStat, Unknown> {
        for (key, answer) in &self.answers {
            if key == path {
                return answer.clone();
            }
        }
        Err(Unknown::Absent)
    }
}

/// A launch that accepts and counts, so "the gate refused" is distinguishable
/// from "the route refused". The counter is shared, so the closure owns it and
/// the test reads it after the tick.
fn counting_launch(
    calls: Rc<Cell<usize>>,
) -> impl FnMut(&LaunchRequest) -> Result<Option<String>, LaunchError> {
    move |_request| {
        calls.set(calls.get() + 1);
        Ok(None)
    }
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn blocker_codes(outcome: &telos_runtime::fleet::TickOutcome) -> Vec<String> {
    outcome
        .blockers
        .iter()
        .map(|blocker| format!("{}:{}", blocker.task, blocker.cause.as_str()))
        .collect()
}

/// The two floors are the lead's call, stated in one place and read back here.
#[test]
fn launch_gate_the_policy_carries_the_two_lead_floors() {
    let policy = launch_policy();
    assert_eq!(policy.min_free_disk_bytes, 64 * GIB);
    assert_eq!(policy.min_free_disk_bytes, LAUNCH_MIN_FREE_DISK_BYTES);
    assert_eq!(policy.min_free_inodes, 100_000);
    assert_eq!(policy.min_free_inodes, LAUNCH_MIN_FREE_INODES);
    assert!(
        policy.enforce_capacity,
        "a launch policy that has switched the capacity checks off admits every reading"
    );
}

/// G1 — the control's case. A healthy host whose `disk` target has 1 GiB free,
/// under the 64 GiB floor, on the real reserve-then-launch path: no launch
/// reaches the route, no lease is taken, and every eligible task carries
/// `host_refused: bytes_below_floor`.
///
/// **Mutation that MUST redden this:** drop the disk clause from `admit` in
/// `telos-runtime/src/host/admit.rs` (the `let disk_label = …` through
/// the `None => unreported.push(disk_label)` arm). The fixture is then admitted,
/// the route is reached twice, and both the call count and the empty blocker list
/// fail below.
#[test]
fn launch_gate_a_below_byte_floor_refuses_every_launch_and_takes_no_lease() {
    let fixture = Fixture::new("below-bytes").healthy();
    let mut state = fixture.population(
        "below-bytes",
        2,
        &[
            ("target_active", "4"),
            ("floor_active", "1"),
            ("refill", "true"),
        ],
    );
    let path = state.path.clone();
    let gate = fixture.gate(stat(900 * GIB, GIB, 60_000_000));
    let calls = Rc::new(Cell::new(0usize));
    let outcome = tick_gated(&mut state, &mut counting_launch(Rc::clone(&calls)), &gate)
        .expect("the tick runs");

    println!(
        "G1 below-bytes: launched={} calls={} capacity={} blockers={:?}",
        outcome.launched.len(),
        calls.get(),
        outcome.capacity,
        blocker_codes(&outcome)
    );
    assert_eq!(outcome.capacity, 4, "four free slots at active 0");
    assert_eq!(
        calls.get(),
        0,
        "the launch route was reached on a filesystem {} B below the {} B floor",
        GIB,
        LAUNCH_MIN_FREE_DISK_BYTES
    );
    assert!(
        outcome.launched.is_empty(),
        "a below-floor filesystem launched {} task(s)",
        outcome.launched.len()
    );
    assert_eq!(
        blocker_codes(&outcome),
        vec![
            "t-00:host_refused: bytes_below_floor".to_string(),
            "t-01:host_refused: bytes_below_floor".to_string(),
        ],
        "the refusal is a named cause against every eligible task, not silence"
    );
    assert!(
        outcome
            .blockers
            .iter()
            .all(|blocker| blocker.cause
                == BlockerCause::HostRefused("bytes_below_floor".to_string())),
        "the cause is the closed-set host refusal, not a dispatch error"
    );
    // Reserve-before-launch under a refusal: the file on disk is untouched.
    let reread = FleetState::load(&path).expect("the state file survives the tick");
    for task in &reread.tasks {
        assert_eq!(
            task.state,
            TaskState::Pending,
            "`{}` is `{}` after a refused tick: the gate must refuse before the \
             first reservation",
            task.id,
            task.state
        );
        assert_eq!(task.lease, 0, "`{}` holds a lease with no writer", task.id);
    }
}

/// G2 — the in-suite arm of the same control. The identical fixture under a
/// policy with both storage floors at zero launches both tasks and records no
/// blocker, so G1's refusal is the floor and not the gate refusing everything.
#[test]
fn launch_gate_the_same_fixture_launches_when_the_two_floors_are_zero() {
    let fixture = Fixture::new("zero-floors").healthy();
    let mut state = fixture.population(
        "zero-floors",
        2,
        &[("target_active", "4"), ("refill", "true")],
    );
    let gate = LaunchGate::new(
        HostSampler::new(
            &fixture.root,
            Box::new(StubStatVfs {
                answers: vec![
                    (fixture.root.clone(), Ok(stat(900 * GIB, GIB, 60_000_000))),
                    (
                        fixture.root.join("tmp"),
                        Ok(stat(16 * GIB, 8 * GIB, 2_000_000)),
                    ),
                ],
            }),
        ),
        telos_runtime::host::AdmissionPolicy::default(),
    );
    let calls = Rc::new(Cell::new(0usize));
    let outcome = tick_gated(&mut state, &mut counting_launch(Rc::clone(&calls)), &gate)
        .expect("the tick runs");

    println!(
        "G2 zero-floors: launched={} calls={} blockers={:?}",
        outcome.launched.len(),
        calls.get(),
        blocker_codes(&outcome)
    );
    assert_eq!(calls.get(), 2, "a zero floor admits every reading");
    assert_eq!(outcome.launched.len(), 2);
    assert!(outcome.blockers.is_empty(), "{:?}", blocker_codes(&outcome));
}

/// G3 — the inode arm is a separate refusal with its own floor: 500 GiB free
/// passes the byte floor by a wide margin and 50_000 free inodes fail the
/// 100_000 floor.
#[test]
fn launch_gate_the_inode_floor_refuses_with_ample_bytes_free() {
    let fixture = Fixture::new("below-inodes").healthy();
    let mut state = fixture.population(
        "below-inodes",
        1,
        &[("target_active", "4"), ("refill", "true")],
    );
    let gate = fixture.gate(stat(900 * GIB, 500 * GIB, 50_000));
    let calls = Rc::new(Cell::new(0usize));
    let outcome = tick_gated(&mut state, &mut counting_launch(Rc::clone(&calls)), &gate)
        .expect("the tick runs");

    println!("G3 below-inodes: {:?}", blocker_codes(&outcome));
    assert_eq!(
        calls.get(),
        0,
        "the route ran on a filesystem below its inode floor"
    );
    assert_eq!(
        blocker_codes(&outcome),
        vec!["t-00:host_refused: inodes_below_floor".to_string()],
        "the inode floor is its own refusal, not the byte floor's"
    );
}

/// G4 — `f_files == 0`, which is btrfs and the measured scratch root: the inode
/// arm is skipped and names the field it could not read, and the byte floor alone
/// decides. Above both floors the same fixture is admitted and says so.
#[test]
fn launch_gate_an_uncounted_inode_total_is_named_rather_than_read_as_zero() {
    let fixture = Fixture::new("uncounted").healthy();
    let below = fixture.gate(stat(900 * GIB, GIB, 0));
    assert_eq!(
        below.check(at(20_000)).line(),
        format!("refused: disk available_bytes = {GIB} B < {LAUNCH_MIN_FREE_DISK_BYTES} B"),
        "an uncounted inode total must not stand in for the byte floor"
    );
    let above = fixture.gate(stat(900 * GIB, 500 * GIB, 0));
    println!("G4 uncounted: {}", above.check(at(20_001)).line());
    assert_eq!(
        above.check(at(20_001)).line(),
        "admitted (unreported: fs.disk.stat.available_inodes)",
        "a filesystem that does not count inodes admits on bytes and says which \
         field constrained nothing"
    );
}

/// G5 — a fleet at target reserves nothing, so the gate is not consulted: the
/// outcome is the fleet working, with no blocker and no host reading.
#[test]
fn launch_gate_a_tick_at_target_consults_nothing() {
    let fixture = Fixture::new("at-target").healthy();
    let mut state = fixture.population(
        "at-target",
        1,
        &[("target_active", "0"), ("refill", "true")],
    );
    // A gate whose disk reading is unreadable would refuse, so an admitted tick
    // here is evidence the gate was not asked.
    let gate = LaunchGate::new(
        HostSampler::new(
            &fixture.root,
            Box::new(StubStatVfs {
                answers: vec![(fixture.root.clone(), Err(Unknown::Absent))],
            }),
        ),
        launch_policy(),
    );
    let calls = Rc::new(Cell::new(0usize));
    let outcome = tick_gated(&mut state, &mut counting_launch(Rc::clone(&calls)), &gate)
        .expect("the tick runs");
    assert_eq!(outcome.capacity, 0);
    assert_eq!(calls.get(), 0);
    assert!(outcome.launched.is_empty());
    assert!(outcome.blockers.is_empty(), "{:?}", blocker_codes(&outcome));
}

/// The verdict a live gate produces, for a receipt: the shipped floors over this
/// machine's own reading.
#[test]
fn launch_gate_the_shipped_floors_are_what_this_host_is_read_against() {
    let gate = LaunchGate::host("/");
    let verdict = gate.check(SystemTime::now());
    println!(
        "live: policy={{min_free_disk_bytes:{}, min_free_inodes:{}}} verdict={}",
        LAUNCH_MIN_FREE_DISK_BYTES,
        LAUNCH_MIN_FREE_INODES,
        verdict.line()
    );
    assert_eq!(gate.policy().disk_target, "disk");
    // Not an assertion about the host: a live reading may refuse for any of the
    // policy's clauses. What this holds is that the shipped gate is readable over
    // a real root and returns one of the module's own two shapes.
    assert!(
        matches!(verdict, Verdict::Admitted { .. } | Verdict::Refused(_)),
        "the live gate returned a verdict outside the closed set"
    );
}
