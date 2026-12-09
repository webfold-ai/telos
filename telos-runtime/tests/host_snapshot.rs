//! The host snapshot sampler: every field present, every absence typed, and the
//! one admission decision this slice owns.
//!
//! The filesystem byte and inode floors are their own target,
//! `host_snapshot_disk.rs`; this file holds the twenty tests
//! `scripts/w36-controls.py` names in the `host_snapshot` target, and the two
//! share one fixture root, one `statvfs(2)` stub and one set of readers through
//! `host_snapshot_fixture/mod.rs`.
//!
//! `telos-runtime/src/host.rs` is path-included by that module as well
//! as wired into `lib.rs`, so the identical bytes compile as a library module
//! and as a test-target module.
//!
//! Gate: `cargo test -p telos-runtime --test host_snapshot`. Every test name
//! carries the `host_snapshot` token, because libtest filters on test names and
//! not on module paths: a name without the token selects zero tests and the gate
//! reports green having run nothing.
//!
//! The fixtures are roots shaped like `/proc` and `/sys/fs/cgroup`, so every
//! test runs through the identical reader that samples the live machine. The
//! refusals a control must trip — a saturated fixture, an unreadable one, and in
//! `host_snapshot_disk.rs` a filesystem below its byte or inode floor, all
//! admitted when the capacity checks are off — are their own cases.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[path = "host_snapshot_fixture/mod.rs"]
mod fixture;

use fixture::host;
use fixture::host::{
    admit, AdmissionPolicy, Completeness, Field, FsKind, FsTarget, HostSampler, HostStatVfs,
    Refusal, Source, StatVfs, Unknown, Verdict,
};
use fixture::{at, sampler_for, stat, value, Fixture, StubStatVfs, GIB, MIB};

/// That a field refused on its bytes rather than on a failed read.
fn assert_malformed<T>(field: &Field<T>, name: &str) {
    assert!(
        matches!(field.reason(), Some(Unknown::Malformed { .. })),
        "{name} must be Malformed, got {:?}",
        field.reason()
    );
}

// ---------------------------------------------------------------------------
// Present fields
// ---------------------------------------------------------------------------

#[test]
fn host_snapshot_present_fields_are_known_and_sourced() {
    let fixture = Fixture::new("present").healthy();
    let snapshot = sampler_for(&fixture).sample_at(at(1_000));

    assert_eq!(snapshot.sampled_at, at(1_000));
    assert_eq!(snapshot.root, fixture.root);
    assert_eq!(snapshot.cgroup_dir, "sys/fs/cgroup");

    // Host totals sit beside the cgroup's, in bytes.
    assert_eq!(
        value(&snapshot.memory.host_total_bytes, "MemTotal"),
        64 * GIB
    );
    assert_eq!(
        value(&snapshot.memory.host_available_bytes, "MemAvailable"),
        32 * GIB
    );
    assert_eq!(snapshot.memory.host_total_bytes.sampled_at(), at(1_000));
    assert_eq!(
        snapshot.memory.host_total_bytes.source(),
        &Source::File("proc/meminfo".to_string())
    );

    // `memory.max` reading `max` is a limit of no finite size, not a missing
    // reading.
    assert_eq!(
        value(&snapshot.memory.cgroup_limit, "memory.max"),
        host::MemoryLimit::Unbounded
    );
    assert_eq!(
        value(&snapshot.memory.cgroup_used_bytes, "memory.current"),
        MIB
    );
    assert_eq!(
        value(&snapshot.memory.cgroup_stat, "memory.stat").present(),
        host::MEMORY_STAT_ROWS
    );

    // Unbounded cgroup ⇒ the host binds, and every named input was read.
    assert_eq!(
        value(&snapshot.memory.available_bytes, "available"),
        32 * GIB
    );
    assert_eq!(
        snapshot.memory.available_bytes.completeness(),
        Some(Completeness::Complete)
    );

    assert_eq!(value(&snapshot.cpu.host_cpus, "cpuinfo"), 4);
    assert_eq!(
        value(&snapshot.cpu.affinity_list, "status list"),
        "0-3".to_string()
    );
    assert_eq!(value(&snapshot.cpu.affinity_cpus, "affinity count"), 4);
    assert_eq!(
        value(&snapshot.cpu.quota, "cpu.max"),
        host::CpuLimit::Unbounded
    );
    assert_eq!(value(&snapshot.cpu.cpuset_cpus, "cpuset count"), 4);
    assert_eq!(
        value(&snapshot.cpu.capacity_milli, "capacity"),
        4_000,
        "four whole CPUs is 4000 milli-CPU"
    );
    assert_eq!(
        snapshot.cpu.capacity_milli.completeness(),
        Some(Completeness::Complete)
    );

    for (name, field) in [
        ("cpu", &snapshot.pressure.cpu),
        ("memory", &snapshot.pressure.memory),
        ("io", &snapshot.pressure.io),
    ] {
        let pressure = value(field, name);
        assert_eq!(pressure.some.avg10, 0, "{name} avg10 is a zero reading");
        assert_eq!(pressure.some.total_us, 0);
        assert!(pressure.full.is_some(), "{name} reports a `full` line");
    }

    assert_eq!(snapshot.filesystems.len(), 2);
    assert_eq!(snapshot.filesystems[0].name, "disk");
    assert_eq!(snapshot.filesystems[0].kind, FsKind::Disk);
    assert_eq!(snapshot.filesystems[0].resolved, fixture.root);
    assert_eq!(
        value(&snapshot.filesystems[0].stat, "disk stat").available_bytes,
        500 * GIB
    );
    assert_eq!(snapshot.filesystems[1].name, "tmpfs");
    assert_eq!(snapshot.filesystems[1].kind, FsKind::Tmpfs);
    assert_eq!(snapshot.filesystems[1].resolved, fixture.root.join("tmp"));
    assert_eq!(
        snapshot.filesystems[0].stat.source(),
        &Source::StatVfs(fixture.root.clone())
    );
}

#[test]
fn host_snapshot_every_field_is_stamped_and_labelled() {
    let fixture = Fixture::new("labelled").healthy();
    let snapshot = sampler_for(&fixture).sample_at(at(2_000));

    let lines = snapshot.lines();
    // 16 typed fields plus one per filesystem target.
    assert_eq!(lines.len(), 16 + snapshot.filesystems.len());
    let mut seen = BTreeSet::new();
    for line in &lines {
        let (name, rest) = line.split_once(" = ").expect("name = value");
        assert!(seen.insert(name.to_string()), "{name} appears twice");
        assert!(rest.contains('('), "{name} carries no source: {rest}");
        assert!(
            rest.contains("complete)") || rest.contains("partial)"),
            "{name} is not labelled with a completeness: {rest}"
        );
    }
    for expected in [
        "memory.available_bytes",
        "cpu.capacity_milli",
        "pressure.io",
        "fs.disk.stat",
        "fs.tmpfs.stat",
    ] {
        assert!(seen.contains(expected), "{expected} missing from lines()");
    }
    let report = snapshot.report();
    assert!(report.starts_with("sampled_at = "));
    assert!(report.contains("cgroup_dir = sys/fs/cgroup"));
    assert_eq!(report.lines().count(), lines.len() + 3);
}

// ---------------------------------------------------------------------------
// Missing, unreadable and malformed
// ---------------------------------------------------------------------------

#[test]
fn host_snapshot_missing_file_is_unknown_not_zero() {
    let fixture = Fixture::new("missing").healthy();
    fixture.remove("sys/fs/cgroup/memory.stat");
    fixture.remove("sys/fs/cgroup/cpu.max");
    fixture.remove("proc/pressure/io");
    let snapshot = sampler_for(&fixture).sample_at(at(3_000));

    // Absent is `Unknown(Absent)` with the path it tried — not a zero and not a
    // completeness lie.
    assert_eq!(snapshot.memory.cgroup_stat.reason(), Some(&Unknown::Absent));
    assert_eq!(
        snapshot.memory.cgroup_stat.source(),
        &Source::File("sys/fs/cgroup/memory.stat".to_string())
    );
    assert!(!snapshot.memory.cgroup_stat.is_known());
    assert_eq!(snapshot.memory.cgroup_stat.completeness(), None);
    assert_eq!(snapshot.cpu.quota.reason(), Some(&Unknown::Absent));
    assert_eq!(snapshot.pressure.io.reason(), Some(&Unknown::Absent));

    // An absent layer is a reading of absence, so the derivations that name it
    // proceed over the layers that are here.
    assert_eq!(
        value(&snapshot.memory.available_bytes, "available"),
        32 * GIB
    );
    assert_eq!(
        snapshot.memory.available_bytes.completeness(),
        Some(Completeness::Complete),
        "memory.max is present and reads `max`, so nothing is missing"
    );
    assert!(snapshot
        .memory
        .available_bytes
        .render()
        .contains("derived("));
}

#[test]
fn host_snapshot_absent_cgroup_makes_the_derivations_partial() {
    let fixture = Fixture::new("absent-cgroup").healthy();
    for name in ["memory.max", "memory.current", "memory.stat", "cpu.max"] {
        fixture.remove(&format!("sys/fs/cgroup/{name}"));
    }
    fixture.remove("sys/fs/cgroup/cpuset.cpus.effective");
    let snapshot = sampler_for(&fixture).sample_at(at(3_100));

    // No cgroup layer at all: the host is all of it, and `Partial` says the
    // layer that would have bounded this is the one that is not here.
    assert_eq!(
        value(&snapshot.memory.available_bytes, "available"),
        32 * GIB
    );
    assert_eq!(
        snapshot.memory.available_bytes.completeness(),
        Some(Completeness::Partial)
    );
    assert_eq!(value(&snapshot.cpu.capacity_milli, "capacity"), 4_000);
    assert_eq!(
        snapshot.cpu.capacity_milli.completeness(),
        Some(Completeness::Partial)
    );

    // An absent layer constrains nothing, and the verdict records which.
    assert_eq!(
        admit(&snapshot, &AdmissionPolicy::default(), at(3_100)),
        Verdict::Admitted {
            unreported: Vec::new()
        }
    );

    // An absent PSI file is the same reading.
    fixture.remove("proc/pressure/io");
    let snapshot = sampler_for(&fixture).sample_at(at(3_101));
    assert_eq!(
        admit(&snapshot, &AdmissionPolicy::default(), at(3_101)),
        Verdict::Admitted {
            unreported: vec!["pressure.io".to_string()]
        }
    );
}

#[test]
fn host_snapshot_unreadable_file_is_unknown_with_provenance() {
    let fixture = Fixture::new("unreadable").healthy();
    fixture.unreadable("sys/fs/cgroup/memory.max");
    let snapshot = sampler_for(&fixture).sample_at(at(4_000));

    // Present and unreadable: `Unreadable`, never `Absent` and never 0.
    match snapshot.memory.cgroup_limit.reason() {
        Some(Unknown::Unreadable { code }) => assert_eq!(*code, 21, "EISDIR"),
        other => panic!("expected Unreadable, got {other:?}"),
    }
    assert_eq!(
        snapshot.memory.cgroup_limit.source(),
        &Source::File("sys/fs/cgroup/memory.max".to_string())
    );
    assert!(Unknown::Unreadable { code: 21 }.blocks_admission());
    assert!(!Unknown::Absent.blocks_admission());

    // The derivation stops there rather than falling back to the host: a cgroup
    // that exists and could not be read is not a cgroup with no limit.
    assert_eq!(
        snapshot.memory.available_bytes.reason(),
        Some(&Unknown::Unreadable { code: 21 })
    );
    assert_eq!(
        snapshot.memory.available_bytes.source(),
        &Source::File("sys/fs/cgroup/memory.max".to_string()),
        "the provenance names the input that failed, not the derivation"
    );
}

#[test]
fn host_snapshot_malformed_is_not_absent() {
    let fixture = Fixture::new("malformed").healthy();
    fixture.write("sys/fs/cgroup/memory.max", "lots\n");
    fixture.write("proc/pressure/cpu", "some avg10=0.00\n");
    fixture.write("proc/cpuinfo", "vendor_id: GenuineIntel\n");
    let snapshot = sampler_for(&fixture).sample_at(at(4_100));

    assert_malformed(&snapshot.memory.cgroup_limit, "memory.max");
    assert_malformed(&snapshot.pressure.cpu, "pressure.cpu");
    assert_malformed(&snapshot.cpu.host_cpus, "proc/cpuinfo");
    assert!(snapshot.memory.cgroup_limit.render().contains("malformed:"));

    // The CPU derivation stops on its malformed base rather than proceeding
    // with the layers that did parse.
    assert!(matches!(
        snapshot.cpu.capacity_milli.reason(),
        Some(Unknown::Malformed { .. })
    ));
    assert!(admit(&snapshot, &AdmissionPolicy::default(), at(4_100))
        .line()
        .contains("memory.max"));

    // A cpuset that is not a list is malformed, not zero CPUs.
    let fixture = Fixture::new("malformed-cpuset").healthy();
    fixture.write("sys/fs/cgroup/cpuset.cpus.effective", "0-three\n");
    let snapshot = sampler_for(&fixture).sample_at(at(4_101));
    assert!(matches!(
        snapshot.cpu.cpuset_cpus.reason(),
        Some(Unknown::Malformed { .. })
    ));
    // `4-3` is a descending range, and `0-3,` an empty entry.
    for (stamp, text) in [(4_102_u64, "4-3\n"), (4_103, "0-3,\n")] {
        fixture.write("sys/fs/cgroup/cpuset.cpus.effective", text);
        let snapshot = sampler_for(&fixture).sample_at(at(stamp));
        assert!(
            matches!(
                snapshot.cpu.cpuset_cpus.reason(),
                Some(Unknown::Malformed { .. })
            ),
            "`{text}` must be Malformed"
        );
    }
    // A bare index names one CPU, not its own number: the count is 1.
    fixture.write("sys/fs/cgroup/cpuset.cpus.effective", "7\n");
    let snapshot = sampler_for(&fixture).sample_at(at(4_104));
    assert_eq!(value(&snapshot.cpu.cpuset_cpus, "cpuset count"), 1);
    assert_eq!(value(&snapshot.cpu.capacity_milli, "capacity"), 1_000);
}

#[test]
fn host_snapshot_empty_cpu_list_reads_zero_not_unknown() {
    let fixture = Fixture::new("empty-cpuset").healthy();
    fixture.write("sys/fs/cgroup/cpuset.cpus.effective", "\n");
    let snapshot = sampler_for(&fixture).sample_at(at(4_200));

    // An empty cpuset is the empty set: a zero reading, which the CPU floor
    // refuses by number rather than by a hole.
    assert_eq!(value(&snapshot.cpu.cpuset_list, "cpuset text"), "");
    assert_eq!(value(&snapshot.cpu.cpuset_cpus, "cpuset count"), 0);
    assert_eq!(value(&snapshot.cpu.capacity_milli, "capacity"), 0);
    assert_eq!(
        admit(&snapshot, &AdmissionPolicy::default(), at(4_200)),
        Verdict::Refused(Refusal::InsufficientCpu {
            capacity_milli: 0,
            required_milli: host::DEFAULT_MIN_CPU_MILLI,
        })
    );

    // A cpuset of one CPU is 1000 milli-CPU, not 1.
    let fixture = Fixture::new("one-cpu").healthy();
    fixture.write("sys/fs/cgroup/cpuset.cpus.effective", "2-2\n");
    let snapshot = sampler_for(&fixture).sample_at(at(4_201));
    assert_eq!(value(&snapshot.cpu.cpuset_cpus, "cpuset count"), 1);
    assert_eq!(value(&snapshot.cpu.capacity_milli, "capacity"), 1_000);
}

#[test]
fn host_snapshot_zero_inode_count_is_a_reading() {
    let fixture = Fixture::new("no-inodes").healthy();
    let answers = vec![
        (fixture.root.clone(), Ok(stat(900 * GIB, 500 * GIB, 0))),
        (
            fixture.root.join("tmp"),
            Err(Unknown::Unreadable { code: 2 }),
        ),
    ];
    let sampler = HostSampler::new(&fixture.root, Box::new(StubStatVfs::new(answers)));
    let snapshot = sampler.sample_at(at(4_300));

    // A filesystem that does not count inodes reports zero, and zero is the
    // reading.
    let disk = value(&snapshot.filesystems[0].stat, "disk stat");
    assert_eq!(disk.total_inodes, 0);
    assert_eq!(disk.available_inodes, 0);
    assert_eq!(disk.block_size, 4096);
    assert!(disk.to_string().contains("inodes=0"));

    // A target the provider could not answer is Unknown with its reason and the
    // path the call was made on.
    match snapshot.filesystems[1].stat.reason() {
        Some(Unknown::Unreadable { code }) => assert_eq!(*code, 2),
        other => panic!("expected Unreadable, got {other:?}"),
    }
    assert_eq!(
        snapshot.filesystems[1].stat.source(),
        &Source::StatVfs(fixture.root.join("tmp"))
    );
}

// ---------------------------------------------------------------------------
// The cgroup that binds
// ---------------------------------------------------------------------------

#[test]
fn host_snapshot_cgroup_quota_smaller_than_host_total() {
    let fixture = Fixture::new("bounded").healthy();
    // 1 GiB limit, 512 MiB used: the cgroup headroom is half the host total.
    fixture.write("sys/fs/cgroup/memory.max", "1073741824\n");
    fixture.write("sys/fs/cgroup/memory.current", "536870912\n");
    // 50000us of CPU per 100000us period: half of one CPU, on a four-CPU host.
    fixture.write("sys/fs/cgroup/cpu.max", "50000 100000\n");

    let snapshot = sampler_for(&fixture).sample_at(at(5_000));
    let host_total = value(&snapshot.memory.host_total_bytes, "MemTotal");
    let available = value(&snapshot.memory.available_bytes, "available");

    assert_eq!(host_total, 64 * GIB);
    assert_eq!(
        available,
        512 * MIB,
        "the cgroup headroom binds, not the host's 32 GiB available"
    );
    assert!(available < host_total);
    assert_eq!(
        snapshot.memory.available_bytes.completeness(),
        Some(Completeness::Complete),
        "the limit and its usage were both read"
    );

    assert_eq!(
        value(&snapshot.cpu.capacity_milli, "capacity"),
        500,
        "the quota binds, not the four CPUs the host and cpuset report"
    );
    assert_eq!(value(&snapshot.cpu.quota, "cpu.max").milli(), Some(500));
    assert_eq!(
        host::CpuLimit::Unbounded.milli(),
        None,
        "an unbounded quota constrains nothing"
    );

    // A bounded limit with no usage reading is a hole inside a layer that
    // exists, so it is `Malformed` and not a fallback to the host.
    let fixture = Fixture::new("bounded-no-current").healthy();
    fixture.write("sys/fs/cgroup/memory.max", "1073741824\n");
    fixture.remove("sys/fs/cgroup/memory.current");
    let snapshot = sampler_for(&fixture).sample_at(at(5_001));
    assert!(matches!(
        snapshot.memory.available_bytes.reason(),
        Some(Unknown::Malformed { .. })
    ));
}

#[test]
fn host_snapshot_effective_cgroup_is_the_zero_line_path() {
    let fixture = Fixture::new("cgroup-path").healthy();
    fixture.write("proc/self/cgroup", "0::/lane.slice/worker\n1::ignored\n");
    fixture.write("sys/fs/cgroup/lane.slice/worker/memory.max", "1073741824\n");
    fixture.write(
        "sys/fs/cgroup/lane.slice/worker/memory.current",
        "1073741824\n",
    );
    fixture.write("sys/fs/cgroup/lane.slice/worker/cpu.max", "25000 100000\n");
    fixture.write(
        "sys/fs/cgroup/lane.slice/worker/cpuset.cpus.effective",
        "0-1\n",
    );
    fixture.write(
        "sys/fs/cgroup/lane.slice/worker/memory.stat",
        "anon 1\nfile 1\nslab 1\nsock 1\n",
    );

    let sampler = sampler_for(&fixture);
    assert_eq!(sampler.root(), fixture.root);
    assert_eq!(sampler.cgroup_dir(), "sys/fs/cgroup/lane.slice/worker");
    let snapshot = sampler.sample_at(at(5_100));

    // The `max` left at the mount root is not what was read.
    assert_eq!(
        value(&snapshot.memory.cgroup_limit, "memory.max"),
        host::MemoryLimit::Bounded(GIB)
    );
    assert_eq!(
        snapshot.memory.cgroup_limit.source(),
        &Source::File("sys/fs/cgroup/lane.slice/worker/memory.max".to_string())
    );
    assert_eq!(value(&snapshot.memory.available_bytes, "available"), 0);
    assert_eq!(value(&snapshot.cpu.capacity_milli, "capacity"), 250);
    assert_eq!(
        snapshot.memory.cgroup_stat.completeness(),
        Some(Completeness::Complete)
    );

    // A root with no `0::` line resolves to the mount itself.
    let fixture = Fixture::new("cgroup-none").healthy();
    fixture.write("proc/self/cgroup", "1::legacy\n");
    assert_eq!(sampler_for(&fixture).cgroup_dir(), "sys/fs/cgroup");
    fixture.write("proc/self/cgroup", "0::/\n");
    assert_eq!(sampler_for(&fixture).cgroup_dir(), "sys/fs/cgroup");
}

// ---------------------------------------------------------------------------
// Admission, and the four legs of the control
// ---------------------------------------------------------------------------

#[test]
fn host_snapshot_zero_load_is_admitted() {
    // Leg 1. Zero load is a legitimate reading, not a hole: every capacity
    // field is `Known` and at or above its floor, so the admission passes.
    let fixture = Fixture::new("zero-load").healthy();
    let snapshot = sampler_for(&fixture).sample_at(at(6_000));
    let verdict = admit(&snapshot, &AdmissionPolicy::default(), at(6_000));

    assert!(
        verdict.is_admitted(),
        "zero load must be admitted, got {}",
        verdict.line()
    );
    assert_eq!(verdict.line(), "admitted");
    assert_eq!(snapshot.memory.available_bytes.value(), Some(&(32 * GIB)));
    assert_eq!(snapshot.pressure.memory.value().unwrap().some.avg10, 0);
    assert_eq!(snapshot.pressure.io.value().unwrap().some.avg10, 0);
}

#[test]
fn host_snapshot_saturated_is_refused() {
    // Leg 2. A 256 MiB limit with 56 bytes of headroom is read and refused by
    // the number.
    let fixture = Fixture::new("saturated").healthy();
    fixture.write("sys/fs/cgroup/memory.max", "268435456\n");
    fixture.write("sys/fs/cgroup/memory.current", "268435400\n");
    let snapshot = sampler_for(&fixture).sample_at(at(6_100));

    assert_eq!(value(&snapshot.memory.available_bytes, "available"), 56);
    let verdict = admit(&snapshot, &AdmissionPolicy::default(), at(6_100));
    assert_eq!(
        verdict,
        Verdict::Refused(Refusal::InsufficientMemory {
            available_bytes: 56,
            required_bytes: host::DEFAULT_MIN_AVAILABLE_BYTES,
        })
    );
    assert!(verdict.line().contains("memory.available_bytes = 56 B"));
    assert!(!verdict.is_admitted());
}

#[test]
fn host_snapshot_unreadable_is_refused() {
    // Leg 3. The refusal is not the saturated one: the field is `Unknown` and
    // the refusal names the reason and the source, which is what separates it
    // from a reading that came back small.
    let fixture = Fixture::new("unreadable-admission").healthy();
    fixture.unreadable("sys/fs/cgroup/memory.max");
    let snapshot = sampler_for(&fixture).sample_at(at(6_200));

    let verdict = admit(&snapshot, &AdmissionPolicy::default(), at(6_200));
    assert_eq!(
        verdict,
        Verdict::Refused(Refusal::CapacityUnavailable {
            field: "memory.available_bytes".to_string(),
            reason: Unknown::Unreadable { code: 21 },
            source: "sys/fs/cgroup/memory.max".to_string(),
        })
    );
    assert!(verdict.line().contains("unreadable (os error 21)"));
}

#[test]
fn host_snapshot_capacity_checks_disabled_admit_both() {
    // Leg 4, the control. Zero load is not what is under test here: with the
    // capacity checks off, a saturated fixture and an unreadable one are both
    // admitted. That is the defect the switch can cause, and the reason it is
    // the only thing the control turns off. Legs 2 and 3 are these same two
    // fixtures refused with the checks on.
    let disabled = AdmissionPolicy {
        enforce_capacity: false,
        ..AdmissionPolicy::default()
    };

    let saturated = Fixture::new("control-saturated").healthy();
    saturated.write("sys/fs/cgroup/memory.max", "268435456\n");
    saturated.write("sys/fs/cgroup/memory.current", "268435400\n");
    let saturated = sampler_for(&saturated).sample_at(at(6_300));

    let unreadable = Fixture::new("control-unreadable").healthy();
    unreadable.unreadable("sys/fs/cgroup/memory.max");
    let unreadable = sampler_for(&unreadable).sample_at(at(6_300));

    // The same two fixtures through a saturated *pressure* fixture, which is the
    // pressure leg of the owner's control.
    let pressured = Fixture::new("control-pressure").healthy();
    pressured.write(
        "proc/pressure/io",
        "some avg10=88.00 avg60=2.00 avg300=0.00 total=99\n\
         full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
    );
    let pressured = sampler_for(&pressured).sample_at(at(6_300));

    let enabled = AdmissionPolicy::default();
    assert!(matches!(
        admit(&saturated, &enabled, at(6_300)),
        Verdict::Refused(Refusal::InsufficientMemory { .. })
    ));
    assert!(matches!(
        admit(&unreadable, &enabled, at(6_300)),
        Verdict::Refused(Refusal::CapacityUnavailable { .. })
    ));
    assert_eq!(
        admit(&pressured, &enabled, at(6_300)),
        Verdict::Refused(Refusal::PressureAboveLimit {
            resource: "pressure.io",
            avg10_hundredths: 8800,
            limit_hundredths: host::DEFAULT_MAX_PRESSURE_HUNDREDTHS,
        })
    );
    assert_eq!(
        admit(&saturated, &disabled, at(6_300)).line(),
        "admitted",
        "the saturated fixture is wrongly admitted with the check off"
    );
    assert_eq!(
        admit(&unreadable, &disabled, at(6_300)).line(),
        "admitted",
        "the unreadable fixture is wrongly admitted with the check off"
    );
    assert_eq!(
        admit(&pressured, &disabled, at(6_300)).line(),
        "admitted",
        "the saturated-pressure fixture is wrongly admitted with the check off"
    );
    assert!(admit(&saturated, &disabled, at(6_300)).is_admitted());
    assert!(admit(&unreadable, &disabled, at(6_300)).is_admitted());
    assert!(admit(&pressured, &disabled, at(6_300)).is_admitted());
}

#[test]
fn host_snapshot_absent_psi_is_unknown_and_never_zero() {
    // The owner's control: an unreadable `/proc/pressure` MUST NOT be admitted
    // as zero. `Absent` here is that unreadable case — the file is not reported
    // under this root — and it stays `Unknown` with its path, is never `Known(0)`,
    // and is named in the verdict's `unreported` list rather than compared
    // against a bound.
    let fixture = Fixture::new("absent-psi").healthy();
    for resource in ["cpu", "memory", "io"] {
        fixture.remove(&format!("proc/pressure/{resource}"));
    }
    let snapshot = sampler_for(&fixture).sample_at(at(6_400));

    for (name, field) in [
        ("pressure.cpu", &snapshot.pressure.cpu),
        ("pressure.memory", &snapshot.pressure.memory),
        ("pressure.io", &snapshot.pressure.io),
    ] {
        assert_eq!(field.reason(), Some(&Unknown::Absent), "{name}");
        assert!(!field.is_known(), "{name} is not a reading");
        assert!(!field.render().contains("=0"), "{name} rendered as zero");
        assert!(!field.render().starts_with("0"), "{name} rendered as zero");
    }
    // The absent layers constrain nothing, and the verdict says which three.
    assert_eq!(
        admit(&snapshot, &AdmissionPolicy::default(), at(6_400)),
        Verdict::Admitted {
            unreported: vec![
                "pressure.cpu".to_string(),
                "pressure.memory".to_string(),
                "pressure.io".to_string()
            ]
        }
    );
    // The `unreported` list is what stops the absence being silent: an admitted
    // snapshot that constrained nothing names itself.
    assert!(admit(&snapshot, &AdmissionPolicy::default(), at(6_400))
        .line()
        .contains("unreported: pressure.cpu, pressure.memory, pressure.io"));

    // An unreadable PSI file, as distinct from an absent one, refuses.
    let fixture = Fixture::new("unreadable-psi").healthy();
    fixture.unreadable("proc/pressure/cpu");
    let snapshot = sampler_for(&fixture).sample_at(at(6_401));
    assert_eq!(
        snapshot.pressure.cpu.reason(),
        Some(&Unknown::Unreadable { code: 21 })
    );
    assert!(matches!(
        admit(&snapshot, &AdmissionPolicy::default(), at(6_401)),
        Verdict::Refused(Refusal::CapacityUnavailable { field: _, .. })
    ));
}

#[test]
fn host_snapshot_stale_sample_is_refused() {
    let fixture = Fixture::new("stale").healthy();
    let policy = AdmissionPolicy::default();
    let sampled_at = at(7_000);
    let snapshot = sampler_for(&fixture).sample_at(sampled_at);

    assert_eq!(
        policy.max_sample_age,
        host::DEFAULT_MAX_SAMPLE_AGE,
        "the default bound is 15 s"
    );
    assert!(admit(&snapshot, &policy, at(7_001)).is_admitted());
    // The bound is inclusive: a sample exactly `max_sample_age` old is evidence.
    assert!(admit(&snapshot, &policy, at(7_015)).is_admitted());
    // One second past it is not.
    assert_eq!(
        admit(&snapshot, &policy, at(7_016)),
        Verdict::Refused(Refusal::StaleSample {
            age: Duration::from_secs(16),
            max_age: host::DEFAULT_MAX_SAMPLE_AGE,
        })
    );
    // A stale sample is refused even with the capacity checks off: it is not a
    // measurement whatever the host looks like.
    assert!(matches!(
        admit(
            &snapshot,
            &AdmissionPolicy {
                enforce_capacity: false,
                ..policy
            },
            at(7_100)
        ),
        Verdict::Refused(Refusal::StaleSample { .. })
    ));
    // A sample stamped after the admission instant is not evidence either.
    assert_eq!(
        admit(&snapshot, &policy, at(6_999)),
        Verdict::Refused(Refusal::SampleInFuture {
            sampled_at,
            now: at(6_999),
        })
    );
    assert!(admit(&snapshot, &policy, at(6_999))
        .line()
        .contains("after the admission"));
}

#[test]
fn host_snapshot_cpu_and_pressure_refusals() {
    let fixture = Fixture::new("cpu-pressure").healthy();
    fixture.write("sys/fs/cgroup/cpu.max", "25000 100000\n");
    fixture.write(
        "proc/pressure/memory",
        "some avg10=91.50 avg60=1.00 avg300=0.00 total=17\n\
         full avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
    );
    let snapshot = sampler_for(&fixture).sample_at(at(8_000));

    // CPU is refused first, at 250 milli-CPU against a 1000 floor.
    assert_eq!(
        admit(&snapshot, &AdmissionPolicy::default(), at(8_000)),
        Verdict::Refused(Refusal::InsufficientCpu {
            capacity_milli: 250,
            required_milli: host::DEFAULT_MIN_CPU_MILLI,
        })
    );

    // Lift the CPU floor and the pressure refusal is next, with the reading
    // named in hundredths of a percent.
    let policy = AdmissionPolicy {
        min_cpu_milli: 100,
        ..AdmissionPolicy::default()
    };
    assert_eq!(
        admit(&snapshot, &policy, at(8_000)),
        Verdict::Refused(Refusal::PressureAboveLimit {
            resource: "pressure.memory",
            avg10_hundredths: 9150,
            limit_hundredths: host::DEFAULT_MAX_PRESSURE_HUNDREDTHS,
        })
    );
    assert!(admit(&snapshot, &policy, at(8_000))
        .line()
        .contains("some.avg10 = 9150/100%"));

    // A `full` line the kernel does not report is not a hole.
    let fixture = Fixture::new("no-full").healthy();
    fixture.write(
        "proc/pressure/io",
        "some avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
    );
    let snapshot = sampler_for(&fixture).sample_at(at(8_100));
    assert!(snapshot.pressure.io.value().unwrap().full.is_none());
    assert!(snapshot.pressure.io.render().contains("full(unreported)"));
    assert_eq!(
        admit(&snapshot, &AdmissionPolicy::default(), at(8_100)),
        Verdict::Admitted {
            unreported: Vec::new()
        }
    );
}

// ---------------------------------------------------------------------------
// The real syscall, custom targets, and the live host
// ---------------------------------------------------------------------------

#[test]
fn host_snapshot_custom_targets_and_statvfs_calls() {
    let fixture = Fixture::new("targets").healthy();
    let answers = vec![(
        fixture.root.join("home/scratch"),
        Ok(stat(4 * GIB, 3 * GIB, 10_000)),
    )];
    let stub = StubStatVfs::new(answers);
    let calls = stub.calls();
    let sampler = HostSampler::new(&fixture.root, Box::new(stub)).with_targets(vec![FsTarget {
        name: "scratch".to_string(),
        kind: FsKind::Tmpfs,
        path: PathBuf::from("/home/scratch"),
    }]);
    let snapshot = sampler.sample_at(at(9_000));

    assert_eq!(snapshot.filesystems.len(), 1);
    assert_eq!(snapshot.filesystems[0].name, "scratch");
    assert_eq!(snapshot.filesystems[0].path, PathBuf::from("/home/scratch"));
    assert_eq!(
        snapshot.filesystems[0].resolved,
        fixture.root.join("home/scratch"),
        "an absolute host path resolves under the root"
    );
    assert_eq!(
        *calls.borrow(),
        vec![fixture.root.join("home/scratch")],
        "exactly the resolved target was asked about"
    );
    assert_eq!(
        snapshot.filesystems[0].stat.source(),
        &Source::StatVfs(fixture.root.join("home/scratch"))
    );
    assert_eq!(
        value(&snapshot.filesystems[0].stat, "scratch stat").available_bytes,
        3 * GIB
    );

    // The default population asks about the root and `/tmp`, in that order.
    let fixture = Fixture::new("calls").healthy();
    let stub = StubStatVfs::new(Vec::new());
    let calls = stub.calls();
    let sampler = HostSampler::new(&fixture.root, Box::new(stub));
    let snapshot = sampler.sample_at(at(9_001));
    assert_eq!(
        *calls.borrow(),
        vec![fixture.root.clone(), fixture.root.join("tmp")]
    );
    for fs in &snapshot.filesystems {
        assert!(matches!(fs.stat.reason(), Some(Unknown::Absent)), "{fs:?}");
    }
}

#[test]
fn host_snapshot_real_statvfs_reports_and_refuses() {
    let reported = HostStatVfs
        .statvfs(Path::new("/tmp"))
        .expect("statvfs(2) on /tmp");
    assert!(reported.block_size > 0);
    assert!(reported.total_bytes > 0);
    assert!(reported.total_bytes >= reported.available_bytes);

    // A path that is not there is a present-and-unreadable layer, not an absent
    // one.
    match HostStatVfs.statvfs(Path::new("/nonexistent-intent-host")) {
        Err(Unknown::Unreadable { code }) => assert_eq!(code, 2, "ENOENT"),
        other => panic!("expected Unreadable(ENOENT), got {other:?}"),
    }
}

#[test]
fn host_snapshot_live_root_reads_the_real_host() {
    // The live machine is the last fixture: the same reader, the same rules, and
    // a report a receipt can quote. Nothing here asserts a capacity — a loaded
    // box must not redden the gate — only that every field is typed and
    // labelled.
    let snapshot = HostSampler::new("/", Box::new(HostStatVfs)).sample();
    assert_eq!(snapshot.root, PathBuf::from("/"));
    assert!(snapshot.cgroup_dir.starts_with("sys/fs/cgroup"));

    let total = snapshot.memory.host_total_bytes.value().copied();
    assert!(
        matches!(total, Some(bytes) if bytes > 0),
        "the live host reports a MemTotal"
    );
    let cpus = snapshot.cpu.host_cpus.value().copied();
    assert!(
        matches!(cpus, Some(n) if n > 0),
        "the live host reports CPUs"
    );
    for line in snapshot.lines() {
        assert!(line.contains('('), "unlabelled live reading: {line}");
    }
    assert!(snapshot.report().contains("cgroup_dir = "));
}
