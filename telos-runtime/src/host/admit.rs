//! The host-capacity admission decision over one snapshot.
//!
//! This module is the decision core: [`AdmissionPolicy`], the closed
//! [`Refusal`] set, [`Verdict`] and the pure predicate [`admit`]. It is not
//! a reservation authority (`docs/DIAGNOSTICS.md` §7.5): the
//! reserve-then-launch path in `crate::fleet` is what refuses a launch, and
//! this refusal is one named input to it.
//!
//! The **disk dimension** is here; the **btrfs metadata pool** is not. The two
//! floors read the free bytes and the free inodes of the one filesystem
//! [`AdmissionPolicy::disk_target`] names, out of the snapshot's own
//! [`FilesystemSample`] entries, so a launch is refused for the filesystem that
//! will hold its copy rather than admitted on memory and CPU alone. The figure
//! that failed on record — the btrfs `Metadata, DUP` pool, 85% while `df`
//! reported 463G free — is not a `statvfs(2)` field and has no binding in this
//! tree or in the loaded lineage, so no metadata pool is read here rather than
//! a fabricated one; that absence is the named open on T2. `statvfs(2)` also
//! reports `f_files = f_favail = 0` on btrfs, so the inode arm runs only where
//! the filesystem counts inodes at all, and a zero total is not read as
//! saturation.
//!
//! Per-function cost:
//! * `admit` — O(F) in the filesystem population F (2 by default): one
//!   duration, the five memory/CPU/pressure comparisons, and one linear scan for
//!   the disk target.
//! * `reserve_spendable` — O(1); see its own doc.

use std::time::Duration;

use super::*;

// ---------------------------------------------------------------------------
// Reservation against the same floors
// ---------------------------------------------------------------------------

/// Would a workstream's reservation leave the floors intact?
///
/// Pure in the reading and the four numbers, exactly like [`admit`]: no syscall
/// and no file. `request` bytes and inodes are set on top of `floor`, and the
/// refusal is what would be left under it — the same
/// [`BytesBelowFloor`](Refusal::BytesBelowFloor) and
/// [`InodesBelowFloor`](Refusal::InodesBelowFloor) a launch gets, so a quota
/// refusal and a launch refusal are the same words over the same reading.
///
/// `filesystem` names the scratch root the reading came from. A filesystem that
/// counts no inodes (`f_files == 0`, as btrfs reports on every mount) constrains
/// nothing here either, exactly as in [`admit`]: its zero is not a saturated
/// count.
///
/// Per-function cost: O(1) — two saturating subtractions and two comparisons.
#[allow(
    dead_code,
    reason = "consumed by crate::fleet's scratch reservation; tests/host_snapshot.rs \
              includes this file directly and never calls it"
)]
pub fn reserve_spendable(
    filesystem: &str,
    stat: &FsStat,
    floor_bytes: u64,
    request_bytes: u64,
    floor_inodes: u64,
    request_inodes: u64,
) -> Result<(), Refusal> {
    let left_bytes = stat.available_bytes.saturating_sub(request_bytes);
    if left_bytes < floor_bytes {
        return Err(Refusal::BytesBelowFloor {
            filesystem: filesystem.to_string(),
            available_bytes: left_bytes,
            required_bytes: floor_bytes,
        });
    }
    if stat.total_inodes > 0 {
        let left_inodes = stat.available_inodes.saturating_sub(request_inodes);
        if left_inodes < floor_inodes {
            return Err(Refusal::InodesBelowFloor {
                filesystem: filesystem.to_string(),
                available_inodes: left_inodes,
                required_inodes: floor_inodes,
            });
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Admission
// ---------------------------------------------------------------------------

/// The default floors. A lane is admitted when the host has at least half a
/// gibibyte of memory and one whole CPU free of pressure, and a sample older
/// than [`DEFAULT_MAX_SAMPLE_AGE`] is not evidence of anything. The two disk
/// floors default to zero, which admits every reading: what a byte floor is
/// worth, and on which scratch root, is the policy owner's call and not this
/// module's.
pub const DEFAULT_MIN_AVAILABLE_BYTES: u64 = 512 * 1024 * 1024;
/// The default CPU floor, in milli-CPU.
pub const DEFAULT_MIN_CPU_MILLI: u64 = 1000;
/// The default pressure ceiling, in hundredths of a percent of `some.avg10`.
pub const DEFAULT_MAX_PRESSURE_HUNDREDTHS: u32 = 2000;
/// The default staleness bound.
pub const DEFAULT_MAX_SAMPLE_AGE: Duration = Duration::from_secs(15);
/// The [`FilesystemSample::name`] the disk floors apply to by default: the root
/// itself, which is what [`HostSampler::new`] already samples as `disk`.
pub const DEFAULT_DISK_TARGET: &str = "disk";

/// The thresholds one admission runs under. `enforce_capacity` is the single
/// switch over the capacity checks; the staleness bound is separate,
/// because a stale sample is not a measurement whatever the host looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmissionPolicy {
    /// Whether memory, CPU, pressure and the two disk floors are checked at
    /// all. With this off the only refusal left is a stale or future sample,
    /// which is what makes the control observable: a saturated host, a
    /// filesystem below its floor and an unreadable one are all admitted when
    /// the capacity checks are disabled.
    pub enforce_capacity: bool,
    /// A sample older than this is refused.
    pub max_sample_age: Duration,
    /// The available-memory floor.
    pub min_available_bytes: u64,
    /// The CPU floor, in milli-CPU.
    pub min_cpu_milli: u64,
    /// The pressure ceiling over `some.avg10`, in hundredths of a percent.
    pub max_pressure_hundredths: u32,
    /// The sampled filesystem the two floors below apply to, by
    /// [`FilesystemSample::name`]. A snapshot that does not carry it has not
    /// reported that layer, so it constrains nothing and the verdict names it.
    pub disk_target: &'static str,
    /// The free-byte floor on `disk_target`. Zero admits every reading, and is
    /// the default: a configured zero is a policy of no headroom requirement,
    /// not a missing measurement.
    pub min_free_disk_bytes: u64,
    /// The free-inode floor on `disk_target`, independent of the byte floor: a
    /// filesystem can pass one and fail the other. Zero admits, as above.
    pub min_free_inodes: u64,
}

impl Default for AdmissionPolicy {
    fn default() -> Self {
        Self {
            enforce_capacity: true,
            max_sample_age: DEFAULT_MAX_SAMPLE_AGE,
            min_available_bytes: DEFAULT_MIN_AVAILABLE_BYTES,
            min_cpu_milli: DEFAULT_MIN_CPU_MILLI,
            max_pressure_hundredths: DEFAULT_MAX_PRESSURE_HUNDREDTHS,
            disk_target: DEFAULT_DISK_TARGET,
            min_free_disk_bytes: 0,
            min_free_inodes: 0,
        }
    }
}

/// The closed set of reasons one admission did not happen. Each names the field
/// and the observation behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The sample is older than the bound.
    StaleSample {
        /// How old.
        age: Duration,
        /// The bound it exceeded.
        max_age: Duration,
    },
    /// `sampled_at` is after `now`: a clock that moved backwards, and not
    /// evidence of anything either.
    SampleInFuture {
        /// When the sample was stamped.
        sampled_at: SystemTime,
        /// The instant admission ran at.
        now: SystemTime,
    },
    /// The field is `Unreadable`, `Malformed` or `Unsupported`: the layer exists
    /// and could not be read, so the check has no reading to compare. `Absent` is
    /// not this variant — a layer the root does not report constrains nothing.
    /// This is the closed set's `unknown_field`: it already carries the field,
    /// the reason and what was tried, so the disk dimension refuses an
    /// unreadable filesystem here rather than in a second variant saying the
    /// same thing.
    CapacityUnavailable {
        /// The field name, as [`HostSnapshot::lines`] spells it. A `String` and
        /// not a `&'static str` because the filesystem labels are built from the
        /// sampled target's name.
        field: String,
        /// Why there is no reading.
        reason: Unknown,
        /// What was tried.
        source: String,
    },
    /// The field was read and is below the floor.
    InsufficientMemory {
        /// What was read.
        available_bytes: u64,
        /// The floor.
        required_bytes: u64,
    },
    /// The capacity was read and is below the floor.
    InsufficientCpu {
        /// What was read, in milli-CPU.
        capacity_milli: u64,
        /// The floor, in milli-CPU.
        required_milli: u64,
    },
    /// A pressure reading is above the ceiling.
    PressureAboveLimit {
        /// The resource, as [`HostSnapshot::lines`] spells it.
        resource: &'static str,
        /// What was read, in hundredths of a percent.
        avg10_hundredths: u32,
        /// The ceiling, in hundredths of a percent.
        limit_hundredths: u32,
    },
    /// The sampled filesystem's free bytes are below the floor: `f_bavail *
    /// f_frsize` under [`AdmissionPolicy::min_free_disk_bytes`].
    BytesBelowFloor {
        /// The [`FilesystemSample::name`] that was read.
        filesystem: String,
        /// `f_bavail * f_frsize`, in bytes.
        available_bytes: u64,
        /// The floor, in bytes.
        required_bytes: u64,
    },
    /// The sampled filesystem's free inodes are below the floor: `f_favail`
    /// under [`AdmissionPolicy::min_free_inodes`]. Independent of the byte
    /// floor, because a filesystem can pass one and fail the other.
    InodesBelowFloor {
        /// The [`FilesystemSample::name`] that was read.
        filesystem: String,
        /// `f_favail`.
        available_inodes: u64,
        /// The floor, in inodes.
        required_inodes: u64,
    },
}

impl Refusal {
    /// The closed-set name a receipt quotes for this refusal, from the set
    /// `docs/reviews/opencode-storage-postmortem.md` §2 fixes: `stale_sample`,
    /// `unknown_field`, `bytes_below_floor`, `inodes_below_floor` and the rest.
    /// `unknown_field` is [`Self::CapacityUnavailable`], which is the one
    /// refusal for a field the sampler could not read.
    pub const fn reason_name(&self) -> &'static str {
        match self {
            Self::StaleSample { .. } => "stale_sample",
            Self::SampleInFuture { .. } => "sample_in_future",
            Self::CapacityUnavailable { .. } => "unknown_field",
            Self::InsufficientMemory { .. } => "insufficient_memory",
            Self::InsufficientCpu { .. } => "insufficient_cpu",
            Self::PressureAboveLimit { .. } => "pressure_above_limit",
            Self::BytesBelowFloor { .. } => "bytes_below_floor",
            Self::InodesBelowFloor { .. } => "inodes_below_floor",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaleSample { age, max_age } => {
                write!(f, "stale sample: {age:?} old, bound {max_age:?}")
            }
            Self::SampleInFuture { sampled_at, now } => write!(
                f,
                "sample stamped {sampled_at:?} is after the admission instant {now:?}"
            ),
            Self::CapacityUnavailable {
                field,
                reason,
                source,
            } => write!(f, "{field}: {reason} ({source})"),
            Self::InsufficientMemory {
                available_bytes,
                required_bytes,
            } => write!(
                f,
                "memory.available_bytes = {available_bytes} B < {required_bytes} B"
            ),
            Self::InsufficientCpu {
                capacity_milli,
                required_milli,
            } => write!(
                f,
                "cpu.capacity_milli = {capacity_milli} < {required_milli}"
            ),
            Self::PressureAboveLimit {
                resource,
                avg10_hundredths,
                limit_hundredths,
            } => write!(
                f,
                "{resource} some.avg10 = {avg10_hundredths}/100% > {limit_hundredths}/100%"
            ),
            Self::BytesBelowFloor {
                filesystem,
                available_bytes,
                required_bytes,
            } => write!(
                f,
                "{filesystem} available_bytes = {available_bytes} B < {required_bytes} B"
            ),
            Self::InodesBelowFloor {
                filesystem,
                available_inodes,
                required_inodes,
            } => write!(
                f,
                "{filesystem} available_inodes = {available_inodes} < {required_inodes}"
            ),
        }
    }
}

/// The decision one admission made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Admitted. `unreported` names the capacity inputs this snapshot does not
    /// report, which therefore constrained nothing — never empty on a host with
    /// no cgroup v2 controllers, and its emptiness visible. A `String` per
    /// entry because the disk dimension's labels are built from the sampled
    /// target's name.
    Admitted {
        /// Fields that were `Absent` and were skipped.
        unreported: Vec<String>,
    },
    /// Refused, with the closed-set reason.
    Refused(Refusal),
}

impl Verdict {
    /// Whether work may start.
    pub const fn is_admitted(&self) -> bool {
        matches!(self, Self::Admitted { .. })
    }

    /// One line for a receipt: `admitted` with the unreported inputs, or the
    /// refusal's own sentence.
    pub fn line(&self) -> String {
        match self {
            Self::Admitted { unreported } if unreported.is_empty() => "admitted".to_string(),
            Self::Admitted { unreported } => {
                format!("admitted (unreported: {})", unreported.join(", "))
            }
            Self::Refused(refusal) => format!("refused: {refusal}"),
        }
    }
}

/// One admission decision over one snapshot. Pure in the snapshot, the policy
/// and `now`: it reads no file and calls no syscall.
///
/// Cost: O(F) — one duration, the five memory/CPU/pressure comparisons, and one
/// linear scan of the F sampled filesystems for `disk_target`.
pub fn admit(snapshot: &HostSnapshot, policy: &AdmissionPolicy, now: SystemTime) -> Verdict {
    match now.duration_since(snapshot.sampled_at) {
        Err(_) => {
            return Verdict::Refused(Refusal::SampleInFuture {
                sampled_at: snapshot.sampled_at,
                now,
            })
        }
        Ok(age) if age > policy.max_sample_age => {
            return Verdict::Refused(Refusal::StaleSample {
                age,
                max_age: policy.max_sample_age,
            })
        }
        Ok(_) => {}
    }
    let mut unreported: Vec<String> = Vec::new();
    if !policy.enforce_capacity {
        return Verdict::Admitted { unreported };
    }

    match &snapshot.memory.available_bytes {
        Field::Known { value, .. } if *value < policy.min_available_bytes => {
            return Verdict::Refused(Refusal::InsufficientMemory {
                available_bytes: *value,
                required_bytes: policy.min_available_bytes,
            })
        }
        Field::Unknown {
            reason: Unknown::Absent,
            ..
        } => unreported.push("memory.available_bytes".to_string()),
        Field::Unknown { reason, source, .. } => {
            return Verdict::Refused(Refusal::CapacityUnavailable {
                field: "memory.available_bytes".to_string(),
                reason: reason.clone(),
                source: source.to_string(),
            })
        }
        Field::Known { .. } => {}
    }

    match &snapshot.cpu.capacity_milli {
        Field::Known { value, .. } if *value < policy.min_cpu_milli => {
            return Verdict::Refused(Refusal::InsufficientCpu {
                capacity_milli: *value,
                required_milli: policy.min_cpu_milli,
            })
        }
        Field::Unknown {
            reason: Unknown::Absent,
            ..
        } => unreported.push("cpu.capacity_milli".to_string()),
        Field::Unknown { reason, source, .. } => {
            return Verdict::Refused(Refusal::CapacityUnavailable {
                field: "cpu.capacity_milli".to_string(),
                reason: reason.clone(),
                source: source.to_string(),
            })
        }
        Field::Known { .. } => {}
    }

    for (name, field) in [
        ("pressure.cpu", &snapshot.pressure.cpu),
        ("pressure.memory", &snapshot.pressure.memory),
        ("pressure.io", &snapshot.pressure.io),
    ] {
        match field {
            Field::Known { value, .. } if value.some.avg10 > policy.max_pressure_hundredths => {
                return Verdict::Refused(Refusal::PressureAboveLimit {
                    resource: name,
                    avg10_hundredths: value.some.avg10,
                    limit_hundredths: policy.max_pressure_hundredths,
                })
            }
            Field::Unknown {
                reason: Unknown::Absent,
                ..
            } => unreported.push(name.to_string()),
            Field::Unknown { reason, source, .. } => {
                return Verdict::Refused(Refusal::CapacityUnavailable {
                    field: name.to_string(),
                    reason: reason.clone(),
                    source: source.to_string(),
                })
            }
            Field::Known { .. } => {}
        }
    }

    // The disk dimension, last: the sampled filesystem the policy names, in free
    // bytes and free inodes. `Known` is compared with `<` against each floor in
    // turn, so a zero floor admits every reading and a zero reading with a
    // non-zero floor is refused by that number rather than by a hole.
    let disk_label = format!("fs.{}.stat", policy.disk_target);
    match snapshot
        .filesystems
        .iter()
        .find(|fs| fs.name == policy.disk_target)
    {
        Some(disk) => match &disk.stat {
            Field::Known { value, .. } => {
                if value.available_bytes < policy.min_free_disk_bytes {
                    return Verdict::Refused(Refusal::BytesBelowFloor {
                        filesystem: disk.name.clone(),
                        available_bytes: value.available_bytes,
                        required_bytes: policy.min_free_disk_bytes,
                    });
                }
                // `f_files == 0` is a filesystem that does not count inodes —
                // btrfs reports it on every mount — not one with none left, so
                // the arm is skipped and says which field constrained nothing
                // rather than refusing every launch as "0 free".
                if value.total_inodes == 0 {
                    unreported.push(format!("{disk_label}.available_inodes"));
                } else if value.available_inodes < policy.min_free_inodes {
                    return Verdict::Refused(Refusal::InodesBelowFloor {
                        filesystem: disk.name.clone(),
                        available_inodes: value.available_inodes,
                        required_inodes: policy.min_free_inodes,
                    });
                }
            }
            Field::Unknown {
                reason: Unknown::Absent,
                ..
            } => unreported.push(disk_label),
            Field::Unknown { reason, source, .. } => {
                return Verdict::Refused(Refusal::CapacityUnavailable {
                    field: disk_label,
                    reason: reason.clone(),
                    source: source.to_string(),
                })
            }
        },
        // The target is not in this snapshot's population: the layer is not
        // reported here, so it constrains nothing and the verdict names it.
        None => unreported.push(disk_label),
    }

    Verdict::Admitted { unreported }
}
