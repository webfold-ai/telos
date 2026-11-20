//! The filesystem capacity floors: `bytes_below_floor`, `inodes_below_floor`
//! and the `unknown_field` refusal, each with the checks-off control that admits
//! the fixture it just refused.
//!
//! Split out of `host_snapshot.rs`, which keeps the twenty tests
//! `scripts/w36-controls.py` runs as `cargo test --test host_snapshot <name>`
//! with the executed count read back and required to be exactly one. A test that
//! left that target would select zero there and redden its own controls, so the
//! split takes the one test no control names. The fixture root, the injected
//! `statvfs(2)` and the readers are shared through
//! `host_snapshot_fixture/mod.rs`, so both targets sample through one fixture.
//!
//! Gate: `cargo test -p telos-runtime --test host_snapshot_disk`. The test name
//! keeps the `host_snapshot` token, so the name filter both files document still
//! selects it.

use std::path::PathBuf;

#[path = "host_snapshot_fixture/mod.rs"]
mod fixture;

use fixture::host;
use fixture::host::{
    admit, AdmissionPolicy, FsKind, FsStat, FsTarget, HostSampler, Refusal, Unknown, Verdict,
};
use fixture::{at, stat, Fixture, StubStatVfs, GIB};

/// The disk floor's sampler: `disk` answers with exactly this figure, because
/// the healthy default's 500 GiB sits above every floor under test.
fn sampler_with_disk(fixture: &Fixture, disk: Result<FsStat, Unknown>) -> HostSampler {
    let tmp = Ok(stat(16 * GIB, 8 * GIB, 2_000_000));
    let answers = vec![
        (fixture.root.clone(), disk),
        (fixture.root.join("tmp"), tmp),
    ];
    HostSampler::new(&fixture.root, Box::new(StubStatVfs::new(answers)))
}

#[test]
fn host_snapshot_disk_floors_refuse_below_the_boundary_and_never_read_unknown_as_zero() {
    // Every arm below expects a refusal and checks the closed-set name it carries.
    let refusal_name = |verdict: &Verdict| match verdict {
        Verdict::Refused(refusal) => refusal.reason_name(),
        other => panic!("expected a refusal, got {other:?}"),
    };
    // 1 GiB free of 500 GiB under a 10 GiB floor: refused by the number, with
    // both sides of the boundary named.
    let fixture = Fixture::new("disk-bytes").healthy();
    let snapshot =
        sampler_with_disk(&fixture, Ok(stat(500 * GIB, GIB, 60_000_000))).sample_at(at(10_000));
    let policy = AdmissionPolicy {
        min_free_disk_bytes: 10 * GIB,
        ..AdmissionPolicy::default()
    };
    let verdict = admit(&snapshot, &policy, at(10_000));
    assert_eq!(refusal_name(&verdict), "bytes_below_floor");
    assert_eq!(
        verdict,
        Verdict::Refused(Refusal::BytesBelowFloor {
            filesystem: "disk".to_string(),
            available_bytes: GIB,
            required_bytes: 10 * GIB,
        })
    );
    assert_eq!(
        verdict.line(),
        "refused: disk available_bytes = 1073741824 B < 10737418240 B"
    );

    // The inode floor is a separate arm: 500 GiB free clears the byte floor
    // above, and 100k inodes against a floor of 1M are refused on their own.
    let fixture = Fixture::new("disk-inodes").healthy();
    let snapshot =
        sampler_with_disk(&fixture, Ok(stat(500 * GIB, 500 * GIB, 100_000))).sample_at(at(10_001));
    let inodes = AdmissionPolicy {
        min_free_inodes: 1_000_000,
        ..AdmissionPolicy::default()
    };
    let refused = admit(&snapshot, &inodes, at(10_001));
    assert_eq!(refusal_name(&refused), "inodes_below_floor");
    assert_eq!(
        refused,
        Verdict::Refused(Refusal::InodesBelowFloor {
            filesystem: "disk".to_string(),
            available_inodes: 100_000,
            required_inodes: 1_000_000,
        })
    );

    // The control. With the capacity checks off, this same below-floor snapshot
    // is admitted — the defect the switch can cause.
    let off = AdmissionPolicy {
        enforce_capacity: false,
        ..inodes
    };
    assert_eq!(
        admit(&snapshot, &off, at(10_001)).line(),
        "admitted",
        "the below-floor disk fixture is wrongly admitted with the checks off"
    );

    // No floor is a policy of no headroom requirement and is the default, so a
    // known zero in bytes admits; the same zero under a floor is refused.
    let policy = AdmissionPolicy::default();
    assert_eq!(policy.disk_target, host::DEFAULT_DISK_TARGET);
    assert_eq!((policy.min_free_disk_bytes, policy.min_free_inodes), (0, 0));
    let snapshot = sampler_with_disk(&fixture, Ok(stat(0, 0, 5))).sample_at(at(10_100));
    assert_eq!(admit(&snapshot, &policy, at(10_100)).line(), "admitted");
    let one_byte = AdmissionPolicy {
        min_free_disk_bytes: 1,
        min_free_inodes: 1,
        ..policy
    };
    assert_eq!(
        admit(&snapshot, &one_byte, at(10_100)),
        Verdict::Refused(Refusal::BytesBelowFloor {
            filesystem: "disk".to_string(),
            available_bytes: 0,
            required_bytes: 1,
        })
    );

    // `f_files == 0` is a filesystem that does not count inodes — btrfs reports
    // it on `/`, `/home` and `/boot`, measured on this host — and not one with
    // none left: the arm is skipped, and the skipped field is named.
    let uncounted = sampler_with_disk(&fixture, Ok(stat(500 * GIB, 500 * GIB, 0)));
    assert_eq!(
        admit(&uncounted.sample_at(at(10_101)), &one_byte, at(10_101)).line(),
        "admitted (unreported: fs.disk.stat.available_inodes)"
    );

    // Present and unreadable: `unknown_field`, with the path the call was on.
    let unreadable =
        sampler_with_disk(&fixture, Err(Unknown::Unreadable { code: 5 })).sample_at(at(10_200));
    let verdict = admit(&unreadable, &one_byte, at(10_200));
    assert_eq!(refusal_name(&verdict), "unknown_field");
    assert_eq!(
        verdict,
        Verdict::Refused(Refusal::CapacityUnavailable {
            field: "fs.disk.stat".to_string(),
            reason: Unknown::Unreadable { code: 5 },
            source: format!("statvfs({})", fixture.root.display()),
        })
    );

    // `Absent` is a complete reading of absence: it constrains nothing and the
    // verdict names the field, as it does for a target outside the population.
    let absent = sampler_with_disk(&fixture, Err(Unknown::Absent)).sample_at(at(10_201));
    let other = HostSampler::new(&fixture.root, Box::new(StubStatVfs::new(Vec::new())))
        .with_targets(vec![FsTarget {
            name: "scratch".to_string(),
            kind: FsKind::Disk,
            path: PathBuf::from("/home/scratch"),
        }])
        .sample_at(at(10_202));
    for snapshot in [&absent, &other] {
        assert_eq!(
            admit(snapshot, &one_byte, snapshot.sampled_at).line(),
            "admitted (unreported: fs.disk.stat)"
        );
    }
}
