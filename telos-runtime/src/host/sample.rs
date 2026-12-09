//! The snapshot, the sampler and the filesystem reads.
//!
//! `HostSampler::sample_at` is the only entry point that reads the machine:
//! one cgroup memory layer, one CPU layer, three PSI files, and one
//! `statvfs(2)` call per filesystem target. The parsers it drives live in
//! the parent module with the rest of the vocabulary, and the snapshot's
//! public items are re-exported there, so every path is unchanged by the
//! split.
//!
//! Per-function cost:
//! * `HostSampler::sample_at` — a fixed number of reads: 4 cgroup files,
//!   3 pressure files, `proc/meminfo`, `proc/cpuinfo`, `proc/self/cgroup`,
//!   `proc/self/status` and one `statvfs(2)` per filesystem target. O(1) in the
//!   number of processes on the host; O(bytes) in the files it reads.
//! * `HostSnapshot::lines` — O(fields), one pass over a fixed field list.

use super::*;

// ---------------------------------------------------------------------------
// The sampler
// ---------------------------------------------------------------------------

/// The memory half of a snapshot. Host totals sit beside the cgroup's, because
/// a limit smaller than the host's is the ordinary case and a reader that
/// reports only one of them cannot tell which bound it is under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemorySample {
    /// `MemTotal`.
    pub host_total_bytes: Field<u64>,
    /// `MemAvailable`.
    pub host_available_bytes: Field<u64>,
    /// `memory.max` in the effective cgroup.
    pub cgroup_limit: Field<MemoryLimit>,
    /// `memory.current` in the effective cgroup.
    pub cgroup_used_bytes: Field<u64>,
    /// The four named `memory.stat` rows in the effective cgroup.
    pub cgroup_stat: Field<MemoryStat>,
    /// The effective available memory, derived from the three above.
    pub available_bytes: Field<u64>,
}

/// The CPU half of a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuSample {
    /// The `processor` rows of `proc/cpuinfo`.
    pub host_cpus: Field<u32>,
    /// `Cpus_allowed_list` from `proc/self/status`, verbatim.
    pub affinity_list: Field<String>,
    /// The number of CPUs in `affinity_list`.
    pub affinity_cpus: Field<u32>,
    /// `cpu.max` in the effective cgroup.
    pub quota: Field<CpuLimit>,
    /// `cpuset.cpus.effective` in the effective cgroup, verbatim.
    pub cpuset_list: Field<String>,
    /// The number of CPUs in `cpuset_list`.
    pub cpuset_cpus: Field<u32>,
    /// The effective capacity in milli-CPU (1000 = one whole CPU).
    pub capacity_milli: Field<u64>,
}

/// The three PSI resources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PressureSample {
    /// `proc/pressure/cpu`.
    pub cpu: Field<Pressure>,
    /// `proc/pressure/memory`.
    pub memory: Field<Pressure>,
    /// `proc/pressure/io`.
    pub io: Field<Pressure>,
}

/// One read of the host. Every field is typed, sourced, stamped and complete or
/// not; nothing in it is inferred, and nothing in it is a process observation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSnapshot {
    /// The root everything below was read under.
    pub root: PathBuf,
    /// The cgroup directory the cgroup fields were read from, relative to the
    /// root. The path in every cgroup field's provenance begins with it.
    pub cgroup_dir: String,
    /// When this snapshot was taken.
    pub sampled_at: SystemTime,
    /// Memory.
    pub memory: MemorySample,
    /// CPU.
    pub cpu: CpuSample,
    /// Pressure.
    pub pressure: PressureSample,
    /// One entry per [`FsTarget`], in target order.
    pub filesystems: Vec<FilesystemSample>,
}

/// Where the cgroup v2 tree is mounted. A fixed convention (`cgroup2` mounts
/// here on every systemd and cgroup-tools host), and the one path this module
/// reaches outside `/proc`.
const CGROUP_MOUNT: &str = "sys/fs/cgroup";

/// The sampler: a root, a `statvfs(2)` provider and a filesystem population.
/// Cheap to build and reusable across samples; it holds no state that a sample
/// changes.
pub struct HostSampler {
    root: PathBuf,
    statvfs: Box<dyn StatVfs>,
    targets: Vec<FsTarget>,
}

impl HostSampler {
    /// A sampler over `root` with the two default filesystems: the root itself
    /// as `disk`, and `/tmp` as `tmpfs`.
    pub fn new(root: impl Into<PathBuf>, statvfs: Box<dyn StatVfs>) -> Self {
        Self {
            root: root.into(),
            statvfs,
            targets: vec![
                FsTarget {
                    name: "disk".to_string(),
                    kind: FsKind::Disk,
                    path: PathBuf::from("/"),
                },
                FsTarget {
                    name: "tmpfs".to_string(),
                    kind: FsKind::Tmpfs,
                    path: PathBuf::from("/tmp"),
                },
            ],
        }
    }

    /// Replace the filesystem population. Called once, before sampling.
    pub fn with_targets(mut self, targets: Vec<FsTarget>) -> Self {
        self.targets = targets;
        self
    }

    /// The root this sampler reads under.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The cgroup directory, relative to the root: the path on the `0::` line of
    /// `proc/self/cgroup` under the cgroup mount. A root that does not report
    /// `proc/self/cgroup`, or reports one with no `0::` line, resolves to the
    /// mount itself — a provenance fallback, not a capacity reading, and the
    /// resolved directory is what every cgroup field then names.
    pub fn cgroup_dir(&self) -> String {
        let Ok(text) = fs::read_to_string(at_path(&self.root, "proc/self/cgroup")) else {
            return CGROUP_MOUNT.to_string();
        };
        let Some(relative) = text
            .lines()
            .find_map(|line| line.strip_prefix("0::"))
            .map(|rest| rest.trim().trim_start_matches('/'))
        else {
            return CGROUP_MOUNT.to_string();
        };
        if relative.is_empty() {
            CGROUP_MOUNT.to_string()
        } else {
            format!("{CGROUP_MOUNT}/{relative}")
        }
    }

    /// Read the host now.
    pub fn sample(&self) -> HostSnapshot {
        self.sample_at(SystemTime::now())
    }

    /// Read the host, stamping every field with `at`. The only entry point the
    /// tests use, so a fixture's sample time is part of the fixture rather than
    /// of the clock.
    pub fn sample_at(&self, at: SystemTime) -> HostSnapshot {
        let reader = Reader {
            root: &self.root,
            at,
        };
        let cgroup = self.cgroup_dir();
        let cgroup_file = |name: &str| format!("{cgroup}/{name}");

        let host_total_bytes = meminfo_field(&reader, "MemTotal");
        let host_available_bytes = meminfo_field(&reader, "MemAvailable");
        let cgroup_limit = reader.field(&cgroup_file("memory.max"), parse_memory_limit);
        let cgroup_used_bytes = reader.field(&cgroup_file("memory.current"), one_u64);
        let cgroup_stat = memory_stat_field(&reader, &cgroup_file("memory.stat"));
        let available_bytes =
            available_memory(at, &host_available_bytes, &cgroup_limit, &cgroup_used_bytes);
        let host_cpus = reader.field("proc/cpuinfo", parse_host_cpus);
        let (affinity_list, affinity_cpus) =
            keyed_list_field(&reader, "proc/self/status", "Cpus_allowed_list");
        let quota = reader.field(&cgroup_file("cpu.max"), parse_cpu_limit);
        let (cpuset_list, cpuset_cpus) =
            bare_list_field(&reader, &cgroup_file("cpuset.cpus.effective"));
        let capacity_milli =
            cpu_capacity_milli(at, &host_cpus, &affinity_cpus, &cpuset_cpus, &quota);

        HostSnapshot {
            root: self.root.clone(),
            cgroup_dir: cgroup,
            sampled_at: at,
            memory: MemorySample {
                host_total_bytes,
                host_available_bytes,
                cgroup_limit,
                cgroup_used_bytes,
                cgroup_stat,
                available_bytes,
            },
            cpu: CpuSample {
                host_cpus,
                affinity_list,
                affinity_cpus,
                quota,
                cpuset_list,
                cpuset_cpus,
                capacity_milli,
            },
            pressure: PressureSample {
                cpu: pressure_field(&reader, "proc/pressure/cpu"),
                memory: pressure_field(&reader, "proc/pressure/memory"),
                io: pressure_field(&reader, "proc/pressure/io"),
            },
            filesystems: self.sample_filesystems(at),
        }
    }

    fn sample_filesystems(&self, at: SystemTime) -> Vec<FilesystemSample> {
        self.targets
            .iter()
            .map(|target| {
                let resolved = resolve(&self.root, &target.path);
                let result = self.statvfs.statvfs(&resolved);
                let stat = match result {
                    Ok(stat) => Field::known(
                        stat,
                        Completeness::Complete,
                        Source::StatVfs(resolved.clone()),
                        at,
                    ),
                    Err(reason) => Field::unknown(reason, Source::StatVfs(resolved.clone()), at),
                };
                FilesystemSample {
                    name: target.name.clone(),
                    kind: target.kind,
                    path: target.path.clone(),
                    resolved,
                    stat,
                }
            })
            .collect()
    }
}

/// One whole-word unsigned decimal, and nothing else. A file with trailing
/// prose in it is refused rather than read up to the first space.
fn one_u64(text: &str) -> Result<u64, String> {
    let text = text.trim();
    text.parse::<u64>()
        .map_err(|_| format!("`{text}` is not an unsigned decimal"))
}

/// `cpu.max`: `max <period>` or `<quota> <period>`.
fn parse_cpu_limit(text: &str) -> Result<CpuLimit, String> {
    let mut words = text.split_whitespace();
    let quota = words.next().ok_or_else(|| "no quota word".to_string())?;
    let period = words
        .next()
        .ok_or_else(|| "no period word".to_string())?
        .parse::<u64>()
        .map_err(|_| "the period is not an unsigned decimal".to_string())?;
    if words.next().is_some() {
        return Err("more than two words".to_string());
    }
    match quota {
        "max" => Ok(CpuLimit::Unbounded),
        quota => Ok(CpuLimit::Bounded {
            quota: quota
                .parse::<u64>()
                .map_err(|_| "the quota is not `max` or an unsigned decimal".to_string())?,
            period,
        }),
    }
}

impl HostSnapshot {
    /// Every field as one labelled line, in a fixed order, with its source and
    /// completeness. A receipt quotes these lines rather than a number.
    ///
    /// Cost: O(fields), one pass over a fixed field list; `fs` adds one line per
    /// target.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut line = |name: &str, field: &dyn Render| {
            out.push(format!("{name} = {}", field.render_dyn()));
        };
        line("memory.host_total_bytes", &self.memory.host_total_bytes);
        line(
            "memory.host_available_bytes",
            &self.memory.host_available_bytes,
        );
        line("memory.cgroup_limit", &self.memory.cgroup_limit);
        line("memory.cgroup_used_bytes", &self.memory.cgroup_used_bytes);
        line("memory.cgroup_stat", &self.memory.cgroup_stat);
        line("memory.available_bytes", &self.memory.available_bytes);
        line("cpu.host_cpus", &self.cpu.host_cpus);
        line("cpu.affinity_list", &self.cpu.affinity_list);
        line("cpu.affinity_cpus", &self.cpu.affinity_cpus);
        line("cpu.quota", &self.cpu.quota);
        line("cpu.cpuset_list", &self.cpu.cpuset_list);
        line("cpu.cpuset_cpus", &self.cpu.cpuset_cpus);
        line("cpu.capacity_milli", &self.cpu.capacity_milli);
        line("pressure.cpu", &self.pressure.cpu);
        line("pressure.memory", &self.pressure.memory);
        line("pressure.io", &self.pressure.io);
        for fs in &self.filesystems {
            line(&format!("fs.{}.stat", fs.name), &fs.stat);
        }
        out
    }

    /// [`lines`](Self::lines) as one string, with the snapshot's own identity on
    /// the first line.
    pub fn report(&self) -> String {
        let mut out = format!(
            "sampled_at = {:?}\nroot = {}\ncgroup_dir = {}",
            self.sampled_at,
            self.root.display(),
            self.cgroup_dir
        );
        out.push('\n');
        for line in self.lines() {
            out.push_str(&line);
            out.push('\n');
        }
        out
    }
}

/// Object-safe rendering, so [`HostSnapshot::lines`] can take any field whatever
/// its value type.
trait Render {
    fn render_dyn(&self) -> String;
}

impl<T: fmt::Display> Render for Field<T> {
    fn render_dyn(&self) -> String {
        self.render()
    }
}
