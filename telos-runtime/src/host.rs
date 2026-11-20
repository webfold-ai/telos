//! Typed host snapshots for one admission path.
//!
//! One sampler, parameterised by a **root**, reads what the kernel itself
//! reports about the machine this process is on and turns it into a snapshot in
//! which every field carries the path it came from, the instant it was read and
//! how much of its derivation that reading rests on. Nothing here is inferred
//! from a tool, a `PATH` lookup or a constant: each field names a file under the
//! root, a `statvfs(2)` call on a path, or the files it was derived from. A
//! number without a source is not printed and not admitted
//! (`docs/DIAGNOSTICS.md` §0 principle 3).
//!
//! Two rules carry the design.
//!
//! 1. **Unknown is not zero.** A field is [`Field::Known`] or
//!    [`Field::Unknown`]. There is no default and no `unwrap_or(0)`: an
//!    unreadable `/proc/meminfo` is [`Unknown::Unreadable`], never 0 available
//!    bytes, and admission refuses it instead of reading an unconstrained
//!    machine (the `unknown ≠ zero` convention of `docs/DIAGNOSTICS.md` §2).
//! 2. **`Absent` and `Unreadable` are different facts.** `Absent` is the root
//!    not reporting a layer that does not exist here — no cgroup v2 memory
//!    controller, no `/proc/pressure`, `memory.max` = `max` — and it is a
//!    reading: the derivation proceeds over the layers that do exist and the
//!    result is [`Completeness::Partial`] unless every layer was there.
//!    `Unreadable`, `Malformed` and `Unsupported` are a layer that exists and
//!    could not be read: the derivation stops and the field is `Unknown`, which
//!    [`admit`] refuses. The rule is applied in exactly two places — the
//!    derivations below and [`admit`] — so a field cannot be generous in one and
//!    strict in the other.
//!
//! A zero reading is a reading. No load, no memory pressure and `memory.max` =
//! `max` are all legitimate values, and every test here treats them as such
//! rather than as a hole in the sample.
//!
//! What this module does not hold. A view of other processes. It reads
//! `proc/self/status` for the *calling* process's CPU affinity, which is a
//! measurement of this process, and it reads no process table at all. Which
//! build lane is owned is the supervisor's durable record
//! (`docs/SWARM.md` §8), not an observation this probe makes and does not act
//! on.
//!
//! [`admit`] is not a reservation authority. It is the *host capacity* check of
//! `docs/DIAGNOSTICS.md` §7.5 evaluated over one snapshot: a pure function that
//! launches nothing, reserves nothing and stops nothing. What refuses a launch is
//! the reserve-then-launch path in [`crate::fleet`] over the supervisor's durable
//! record, and this module's refusal is one named input to it.
//!
//! Per-function cost (none of this is O(1) in the machine, and the sampler is
//! invoked once per admission, not once per unit of work):
//!
//! * `host_cpus` — O(P) lines for P processors, one pass, no allocation.
//! * `count_cpu_list` — O(L) tokens in the list text, one pass.
//! * `parse_pressure` — O(lines) of one PSI file, two classes.
//! * `parse_memory_stat` — O(lines) of `memory.stat`, one pass.
//! * `meminfo_value` — O(lines) of `/proc/meminfo`, one pass, per key asked.
// The snapshot, the sampler that reads it and the `statvfs(2)`-backed
// filesystem reads are `host::sample`; the admission policy, the refusal
// set and the `admit` decision core are `host::admit`. Both children's
// public items are re-exported here, so every path above is unchanged by
// the split.
//
// The two `mod` paths are spelled out because this file is `#[path]`-
// included whole — by `tests/host_snapshot.rs` and by the W36 leg harness —
// and a `#[path]` include resolves a child module against the included
// file's directory rather than against its own name. `host/admit.rs` and
// `host/sample.rs` are the same two paths either way.

#[path = "host/admit.rs"]
mod admit;
#[path = "host/sample.rs"]
mod sample;

pub use admit::*;
pub use sample::*;

use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

// ---------------------------------------------------------------------------
// Provenance and completeness
// ---------------------------------------------------------------------------

/// Where a reading came from. This is the provenance label; it is rendered into
/// every line of [`HostSnapshot::lines`] and into a refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A file read under the sampler root, named by its path within the root.
    File(String),
    /// A `statvfs(2)` call on this path, resolved under the sampler root.
    StatVfs(PathBuf),
    /// Arithmetic over the named files, each spelled as in `File`.
    Derived(Vec<String>),
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => f.write_str(path),
            Self::StatVfs(path) => write!(f, "statvfs({})", path.display()),
            Self::Derived(parts) => write!(f, "derived({})", parts.join(" + ")),
        }
    }
}

/// Why a field has no value. `Absent` is a layer the root does not report;
/// every other variant is a layer that exists and could not be read, and only
/// those stop a derivation or refuse an admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unknown {
    /// The file is not present under this root: the layer does not exist here.
    /// A complete reading of absence, and no constraint on admission.
    Absent,
    /// The file is present and the read failed. `code` is the OS error number.
    Unreadable {
        /// `errno` from the failed read.
        code: i32,
    },
    /// The bytes are not the format this reader accepts; `detail` says where.
    Malformed {
        /// What the reader expected and what it found.
        detail: String,
    },
    /// This build cannot read the source at all (no `statvfs(2)` layout for the
    /// target), which is a hole rather than an absent layer.
    #[allow(
        dead_code,
        reason = "constructed only by the provider for a target with no statvfs(2) layout"
    )]
    Unsupported {
        /// What the build cannot do.
        detail: String,
    },
}

impl Unknown {
    /// Whether this reason stops a derivation and refuses an admission. Only
    /// [`Unknown::Absent`] does not.
    pub const fn blocks_admission(&self) -> bool {
        !matches!(self, Self::Absent)
    }
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str("absent"),
            Self::Unreadable { code } => write!(f, "unreadable (os error {code})"),
            Self::Malformed { detail } => write!(f, "malformed: {detail}"),
            Self::Unsupported { detail } => write!(f, "unsupported: {detail}"),
        }
    }
}

/// How much of its declared inputs a value rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completeness {
    /// Every input the field names was read.
    Complete,
    /// At least one named input was `Absent` under this root, so the value is
    /// what the layers that do exist give. Not a hole: the missing layer is a
    /// complete reading of its absence.
    Partial,
}

impl fmt::Display for Completeness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Complete => f.write_str("complete"),
            Self::Partial => f.write_str("partial"),
        }
    }
}

/// A reading and its evidence. There is no third state: a caller that wants a
/// number asks [`value`](Self::value) and matches on `None`, or prints the field
/// through [`render`](Self::render), which names the reason and the source for
/// the missing case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field<T> {
    /// The value, how complete the derivation was, where it came from and when.
    Known {
        /// What was read.
        value: T,
        /// Whether every named input was read.
        completeness: Completeness,
        /// The file, `statvfs(2)` call or input set.
        source: Source,
        /// When the read happened.
        sampled_at: SystemTime,
    },
    /// No value, the reason and the same two facts.
    Unknown {
        /// Why there is no value.
        reason: Unknown,
        /// What was tried.
        source: Source,
        /// When the read was attempted.
        sampled_at: SystemTime,
    },
}

impl<T> Field<T> {
    /// A reading.
    pub fn known(
        value: T,
        completeness: Completeness,
        source: Source,
        sampled_at: SystemTime,
    ) -> Self {
        Self::Known {
            value,
            completeness,
            source,
            sampled_at,
        }
    }

    /// The absence of a reading.
    pub fn unknown(reason: Unknown, source: Source, sampled_at: SystemTime) -> Self {
        Self::Unknown {
            reason,
            source,
            sampled_at,
        }
    }

    /// The value, or `None`. `None` is never a substitute for a zero the reader
    /// did not observe.
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Known { value, .. } => Some(value),
            Self::Unknown { .. } => None,
        }
    }

    /// Whether a value was read.
    pub const fn is_known(&self) -> bool {
        matches!(self, Self::Known { .. })
    }

    /// What was tried, known or not.
    pub fn source(&self) -> &Source {
        match self {
            Self::Known { source, .. } | Self::Unknown { source, .. } => source,
        }
    }

    /// When the read was attempted.
    pub fn sampled_at(&self) -> SystemTime {
        match self {
            Self::Known { sampled_at, .. } | Self::Unknown { sampled_at, .. } => *sampled_at,
        }
    }

    /// The completeness, when there is a value.
    pub fn completeness(&self) -> Option<Completeness> {
        match self {
            Self::Known { completeness, .. } => Some(*completeness),
            Self::Unknown { .. } => None,
        }
    }

    /// The reason, when there is no value.
    pub fn reason(&self) -> Option<&Unknown> {
        match self {
            Self::Known { .. } => None,
            Self::Unknown { reason, .. } => Some(reason),
        }
    }
}

impl<T: fmt::Display> Field<T> {
    /// `value (source, complete)` or `unknown: <reason> (source)`. Never an
    /// unlabelled number.
    pub fn render(&self) -> String {
        match self {
            Self::Known {
                value,
                completeness,
                source,
                ..
            } => format!("{value} ({source}, {completeness})"),
            Self::Unknown { reason, source, .. } => format!("unknown: {reason} ({source})"),
        }
    }
}

// ---------------------------------------------------------------------------
// Reading the root
// ---------------------------------------------------------------------------

/// A `/proc`-shaped root. Every path in a `Source` is relative to it, so a
/// fixture shaped like `/proc` and `/sys/fs/cgroup` is sampled by the identical
/// code that samples the live machine.
struct Reader<'a> {
    root: &'a Path,
    at: SystemTime,
}

/// `root` joined with a `/`-separated relative path. Split component-wise so the
/// path means the same thing on any target.
fn at_path(root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// An absolute host path resolved under `root`: the `/` of `/tmp` is the root of
/// the fixture, not a directory inside it.
fn resolve(root: &Path, host_path: &Path) -> PathBuf {
    host_path
        .components()
        .filter(|part| !matches!(part, Component::RootDir))
        .fold(root.to_path_buf(), |path, part| path.join(part.as_os_str()))
}

impl<'a> Reader<'a> {
    fn source(&self, rel: &str) -> Source {
        Source::File(rel.to_string())
    }

    /// The whole text of one file, with the two failure kinds the derivations
    /// distinguish: not present, or present and unreadable.
    fn text(&self, rel: &str) -> Result<String, Unknown> {
        match fs::read_to_string(at_path(self.root, rel)) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(Unknown::Absent),
            Err(error) => Err(Unknown::Unreadable {
                code: error.raw_os_error().unwrap_or(-1),
            }),
        }
    }

    /// Read `rel` and hand its text to `parse`, or carry the failure as the
    /// field's reason. A parse failure is `Malformed` under the same source, so
    /// a field never loses the path it was read from.
    fn field<T>(&self, rel: &str, parse: impl FnOnce(&str) -> Result<T, String>) -> Field<T> {
        let source = self.source(rel);
        match self.text(rel) {
            Err(reason) => Field::unknown(reason, source, self.at),
            Ok(text) => match parse(&text) {
                Ok(value) => Field::known(value, Completeness::Complete, source, self.at),
                Err(detail) => Field::unknown(Unknown::Malformed { detail }, source, self.at),
            },
        }
    }
}

/// The value of a named input, or `None` when the root does not report that
/// layer. `Unreadable`, `Malformed` and `Unsupported` are returned for the
/// derivation to stop on — rule 2, in the one place it is applied to inputs.
fn layer<T>(field: &Field<T>) -> Result<Option<&T>, (Source, Unknown)> {
    match field {
        Field::Known { value, .. } => Ok(Some(value)),
        Field::Unknown {
            reason: Unknown::Absent,
            ..
        } => Ok(None),
        Field::Unknown { reason, source, .. } => Err((source.clone(), reason.clone())),
    }
}

// ---------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------

/// `memory.max` read as a limit: the kernel's `max` sentinel is a limit of no
/// finite size, which is a value and not a missing reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryLimit {
    /// `memory.max` names a byte count.
    Bounded(u64),
    /// `memory.max` reads `max`.
    Unbounded,
}

impl fmt::Display for MemoryLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bounded(bytes) => write!(f, "bounded {bytes} B"),
            Self::Unbounded => f.write_str("unbounded"),
        }
    }
}

/// The `memory.stat` rows this sampler names. The kernel writes ~100 rows; four
/// are read, and a file that does not carry all four is `Partial` rather than
/// refused, because the rows are additive by definition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryStat {
    /// Anonymous and swap-backed memory in the cgroup, in bytes.
    pub anon: Option<u64>,
    /// Page cache attributable to the cgroup, in bytes.
    pub file: Option<u64>,
    /// Kernel slab, reclaimable plus unreclaimable, in bytes.
    pub slab: Option<u64>,
    /// Socket buffers, in bytes.
    pub sock: Option<u64>,
}

/// The number of `memory.stat` rows [`MemoryStat`] names.
pub const MEMORY_STAT_ROWS: usize = 4;

impl MemoryStat {
    /// How many of the named rows were read.
    pub fn present(&self) -> usize {
        usize::from(self.anon.is_some())
            + usize::from(self.file.is_some())
            + usize::from(self.slab.is_some())
            + usize::from(self.sock.is_some())
    }
}

impl fmt::Display for MemoryStat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let row = |name: &str, value: Option<u64>| match value {
            Some(value) => format!("{name}={value}"),
            None => format!("{name}=unknown"),
        };
        write!(
            f,
            "{} {} {} {}",
            row("anon", self.anon),
            row("file", self.file),
            row("slab", self.slab),
            row("sock", self.sock)
        )
    }
}

/// `/proc/meminfo` reports kibibytes; the snapshot reports bytes.
const KIB: u64 = 1024;

/// One `/proc/meminfo` row in bytes, by exact key.
///
/// Cost: O(lines) of the file, one pass, per key asked. The key must be
/// followed by `:`, so `Mem` never matches `MemTotal`.
fn meminfo_value(text: &str, key: &str) -> Option<u64> {
    for line in text.lines() {
        let Some(rest) = line.strip_prefix(key) else {
            continue;
        };
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        let kib: u64 = rest.trim().strip_suffix(" kB")?.trim().parse().ok()?;
        return kib.checked_mul(KIB);
    }
    None
}

fn meminfo_field(reader: &Reader<'_>, key: &str) -> Field<u64> {
    reader.field("proc/meminfo", |text| match meminfo_value(text, key) {
        Some(bytes) => Ok(bytes),
        None => Err(format!(
            "no `{key}` row in kibibytes, or its value overflows a u64"
        )),
    })
}

/// `memory.max`: one word, either a byte count or the `max` sentinel.
fn parse_memory_limit(text: &str) -> Result<MemoryLimit, String> {
    match text.trim() {
        "max" => Ok(MemoryLimit::Unbounded),
        other => other
            .parse::<u64>()
            .map(MemoryLimit::Bounded)
            .map_err(|_| format!("`{other}` is neither `max` nor a byte count")),
    }
}

/// `memory.stat`: four named rows out of the kernel's full set.
///
/// Cost: O(lines) of the file, one pass, no allocation per row.
fn parse_memory_stat(text: &str) -> Result<MemoryStat, String> {
    let mut stat = MemoryStat::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(' ') else {
            continue;
        };
        let Ok(value) = value.trim().parse::<u64>() else {
            continue;
        };
        match key.trim_end() {
            "anon" => stat.anon = Some(value),
            "file" => stat.file = Some(value),
            "slab" => stat.slab = Some(value),
            "sock" => stat.sock = Some(value),
            _ => {}
        }
    }
    if stat.present() == 0 {
        return Err("none of `anon`, `file`, `slab`, `sock` is present".to_string());
    }
    Ok(stat)
}

/// Read `memory.stat` outside [`Reader::field`], because this file's
/// completeness depends on the row count rather than on the read succeeding.
fn memory_stat_field(reader: &Reader<'_>, rel: &str) -> Field<MemoryStat> {
    let source = reader.source(rel);
    match reader.text(rel) {
        Err(reason) => Field::unknown(reason, source, reader.at),
        Ok(text) => match parse_memory_stat(&text) {
            Err(detail) => Field::unknown(Unknown::Malformed { detail }, source, reader.at),
            Ok(stat) => {
                let completeness = if stat.present() == MEMORY_STAT_ROWS {
                    Completeness::Complete
                } else {
                    Completeness::Partial
                };
                Field::known(stat, completeness, source, reader.at)
            }
        },
    }
}

/// Effective available memory: the cgroup headroom and the host headroom, and
/// the smaller of the two. With no finite cgroup limit the host is the whole
/// story; with no cgroup layer at all it is `Partial`, because the layer that
/// would have bounded this is the one that is not here.
///
/// A finite limit with no usage reading is `Malformed`, not `Absent`: the layer
/// exists (it named a number) and half of it is unreadable, and reading the
/// missing half as zero is exactly the substitution rule 1 forbids.
fn available_memory(
    at: SystemTime,
    host_available: &Field<u64>,
    limit: &Field<MemoryLimit>,
    used: &Field<u64>,
) -> Field<u64> {
    let source = Source::Derived(vec![
        "proc/meminfo".to_string(),
        "memory.max".to_string(),
        "memory.current".to_string(),
    ]);
    let host = match layer(host_available) {
        Ok(value) => value,
        Err((source, reason)) => return Field::unknown(reason, source, at),
    };
    let limit = match layer(limit) {
        Ok(value) => value,
        Err((source, reason)) => return Field::unknown(reason, source, at),
    };
    let used = match layer(used) {
        Ok(value) => value,
        Err((source, reason)) => return Field::unknown(reason, source, at),
    };
    let holed = || {
        Field::unknown(
            Unknown::Malformed {
                detail: "the memory derivation is missing a required input".to_string(),
            },
            source.clone(),
            at,
        )
    };
    match limit {
        Some(MemoryLimit::Bounded(max)) => match (used, host) {
            (Some(used), Some(host)) => {
                let headroom = max.saturating_sub(*used);
                Field::known(headroom.min(*host), Completeness::Complete, source, at)
            }
            (None, _) => Field::unknown(
                Unknown::Malformed {
                    detail: "memory.max is bounded but memory.current is absent".to_string(),
                },
                source,
                at,
            ),
            (_, None) => holed(),
        },
        Some(MemoryLimit::Unbounded) => match host {
            Some(host) => Field::known(*host, Completeness::Complete, source, at),
            None => Field::unknown(
                Unknown::Malformed {
                    detail: "memory.max reads `max` but /proc/meminfo names no MemAvailable"
                        .to_string(),
                },
                source,
                at,
            ),
        },
        None => match host {
            Some(host) => Field::known(*host, Completeness::Partial, source, at),
            None => Field::unknown(Unknown::Absent, source, at),
        },
    }
}

// ---------------------------------------------------------------------------
// CPU
// ---------------------------------------------------------------------------

/// `cpu.max` read as a limit. The period is kept because the quota is a rate and
/// a rate without its period is not a capacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuLimit {
    /// `cpu.max` names a quota and a period in microseconds.
    Bounded {
        /// Allowed microseconds per `period`.
        quota: u64,
        /// The period the quota is measured over.
        period: u64,
    },
    /// `cpu.max` reads `max`.
    Unbounded,
}

impl CpuLimit {
    /// The limit in milli-CPU (1000 = one whole CPU). `None` when the limit
    /// constrains nothing: an unbounded quota, or a bounded one with a zero
    /// period, which the CPU derivation refuses rather than divides by. Floor
    /// division, so a limit below 1 milli-CPU reads as 0 rather than wrapping.
    pub fn milli(&self) -> Option<u64> {
        match self {
            Self::Bounded { quota, period } if *period == 0 => None,
            Self::Bounded { quota, period } => Some(quota.saturating_mul(1000) / period),
            Self::Unbounded => None,
        }
    }
}

impl fmt::Display for CpuLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bounded { quota, period } => write!(f, "{quota}/{period} us"),
            Self::Unbounded => f.write_str("unbounded"),
        }
    }
}

/// The number of CPUs in a list such as `0-3,8`. An empty list is `Ok(0)`: an
/// empty set is a reading, not a missing one.
///
/// Cost: O(tokens) in the list text, one pass, no allocation.
fn count_cpu_list(text: &str) -> Result<u32, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(0);
    }
    let one = |part: &str| -> Result<u64, String> {
        part.trim()
            .parse::<u32>()
            .map(u64::from)
            .map_err(|_| format!("`{part}` is not a CPU index"))
    };
    let mut total: u64 = 0;
    for item in text.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return Err(format!("`{text}` has an empty entry"));
        }
        let span = match item.split_once('-') {
            None => {
                // A bare index names one CPU; the index is not a count.
                one(item)?;
                1
            }
            Some((lo, hi)) => {
                let (lo, hi) = (one(lo)?, one(hi)?);
                if hi < lo {
                    return Err(format!("`{item}` is a descending range"));
                }
                hi - lo + 1
            }
        };
        total = total
            .checked_add(span)
            .ok_or_else(|| format!("`{text}` overflows a u64 of CPUs"))?;
    }
    u32::try_from(total).map_err(|_| format!("`{text}` names more than a u32 of CPUs"))
}

/// The `processor` rows of `/proc/cpuinfo`.
///
/// Cost: O(P) lines for P processors, one pass, counting only. A file that
/// parses but names no processor is `Malformed`, not 0: zero CPUs is a
/// saturation the admission check should name, and this is not it.
fn parse_host_cpus(text: &str) -> Result<u32, String> {
    let count = text
        .lines()
        .filter(|line| line.split_whitespace().next() == Some("processor"))
        .count();
    if count == 0 {
        return Err("no `processor` row".to_string());
    }
    u32::try_from(count).map_err(|_| "more than a u32 of processors".to_string())
}

/// The count a list field implies, under the same source and stamp. A list that
/// does not parse is `Malformed` and does not become a count of 0.
fn count_of(list: &Field<String>, source: Source) -> Field<u32> {
    match list {
        Field::Known {
            value, sampled_at, ..
        } => match count_cpu_list(value) {
            Ok(count) => Field::known(count, Completeness::Complete, source, *sampled_at),
            Err(detail) => Field::unknown(Unknown::Malformed { detail }, source, *sampled_at),
        },
        Field::Unknown {
            reason, sampled_at, ..
        } => Field::unknown(reason.clone(), source, *sampled_at),
    }
}

/// A `Key: 0-3` row (`proc/self/status`), as the text and the count of it.
fn keyed_list_field(reader: &Reader<'_>, rel: &str, key: &str) -> (Field<String>, Field<u32>) {
    let list = reader.field(rel, |text| {
        text.lines()
            .find_map(|line| {
                let rest = line.strip_prefix(key)?.strip_prefix(':')?;
                Some(rest.trim().to_string())
            })
            .ok_or_else(|| format!("no `{key}` row"))
    });
    let count = count_of(&list, reader.source(rel));
    (list, count)
}

/// A file that *is* the list (`cpuset.cpus.effective`), as the text and the
/// count of it. An empty file is the empty set, which `count_cpu_list` reads as
/// zero: a cgroup with no CPUs allowed is a reading, not a missing file.
fn bare_list_field(reader: &Reader<'_>, rel: &str) -> (Field<String>, Field<u32>) {
    let list = reader.field(rel, |text| Ok(text.trim().to_string()));
    let count = count_of(&list, reader.source(rel));
    (list, count)
}

/// Effective CPU capacity in milli-CPU: the minimum over every layer that
/// reports one. `host_cpus` is the base and its absence stops the derivation,
/// because a machine whose processor count is unknown is not one whose capacity
/// is 0.
///
/// A zero from any present layer is a reading and propagates: a cpuset of `""` or
/// a quota below one milli-CPU both read 0 milli-CPU, and admission refuses them
/// by that number rather than by a hole.
fn cpu_capacity_milli(
    at: SystemTime,
    host: &Field<u32>,
    affinity: &Field<u32>,
    cpuset: &Field<u32>,
    quota: &Field<CpuLimit>,
) -> Field<u64> {
    let source = Source::Derived(vec![
        "proc/cpuinfo".to_string(),
        "proc/self/status".to_string(),
        "cpuset.cpus.effective".to_string(),
        "cpu.max".to_string(),
    ]);
    let host = match layer(host) {
        Ok(Some(host)) => host,
        Ok(None) => return Field::unknown(Unknown::Absent, source, at),
        Err((source, reason)) => return Field::unknown(reason, source, at),
    };
    let mut milli = u64::from(*host).saturating_mul(1000);
    let mut partial = false;
    for field in [affinity, cpuset] {
        match layer(field) {
            Ok(Some(count)) => milli = milli.min(u64::from(*count).saturating_mul(1000)),
            Ok(None) => partial = true,
            Err((source, reason)) => return Field::unknown(reason, source, at),
        }
    }
    match layer(quota) {
        Ok(Some(limit)) => match limit {
            // `max <period>` is a reading of no constraint: the layer was read
            // and reports that it does not bind, so this is not `Partial`.
            CpuLimit::Unbounded => {}
            CpuLimit::Bounded { quota, period } => {
                if *period == 0 {
                    return Field::unknown(
                        Unknown::Malformed {
                            detail: "cpu.max is bounded with period 0".to_string(),
                        },
                        source,
                        at,
                    );
                }
                milli = milli.min(quota.saturating_mul(1000) / period);
            }
        },
        Ok(None) => partial = true,
        Err((source, reason)) => return Field::unknown(reason, source, at),
    }
    let completeness = if partial {
        Completeness::Partial
    } else {
        Completeness::Complete
    };
    Field::known(milli, completeness, source, at)
}

// ---------------------------------------------------------------------------
// Pressure
// ---------------------------------------------------------------------------

/// One PSI class line. Averages are in **hundredths of a percent** as an
/// integer, so the field stays `Eq` and no float reaches the admission
/// comparison; the kernel prints two decimals, and a longer fraction is
/// truncated toward zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressureLine {
    /// Ten-second average, hundredths of a percent.
    pub avg10: u32,
    /// Sixty-second average, hundredths of a percent.
    pub avg60: u32,
    /// Three-hundred-second average, hundredths of a percent.
    pub avg300: u32,
    /// Accumulated stall time in microseconds.
    pub total_us: u64,
}

impl fmt::Display for PressureLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "avg10={}/100% avg60={}/100% avg300={}/100% total_us={}",
            self.avg10, self.avg60, self.avg300, self.total_us
        )
    }
}

/// A resource's pressure: the `some` class is mandatory, `full` is whatever the
/// kernel reports for that resource and is absent otherwise. A file with no
/// `full` line is complete about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pressure {
    /// Some fraction of the wall clock was stalled on this resource.
    pub some: PressureLine,
    /// Every task stalled at once, where the kernel reports it.
    pub full: Option<PressureLine>,
}

impl fmt::Display for Pressure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.full {
            Some(full) => write!(f, "some({}) full({})", self.some, full),
            None => write!(f, "some({}) full(unreported)", self.some),
        }
    }
}

/// `avg10=2.81` to `281`. Two decimals are the kernel's format; a third digit
/// is truncated, not rounded, and the field stays an integer.
fn hundredths(text: &str) -> Option<u32> {
    let (whole, frac) = text.split_once('.').unwrap_or((text, ""));
    let whole: u32 = whole.parse().ok()?;
    let mut digits = frac.chars();
    let tenths = digits
        .next()
        .and_then(|digit| digit.to_digit(10))
        .unwrap_or(0);
    let hundredths = digits
        .next()
        .and_then(|digit| digit.to_digit(10))
        .unwrap_or(0);
    whole
        .checked_mul(100)?
        .checked_add(tenths * 10)?
        .checked_add(hundredths)
}

/// One class line of a PSI file, by exact class name.
///
/// Cost: O(lines) of the file, one pass, four keys kept.
fn pressure_line(text: &str, class: &str) -> Option<PressureLine> {
    let line = text
        .lines()
        .find(|line| line.split_whitespace().next() == Some(class))?;
    let mut avg10 = None;
    let mut avg60 = None;
    let mut avg300 = None;
    let mut total_us = None;
    for token in line.split_whitespace().skip(1) {
        let Some((key, value)) = token.split_once('=') else {
            continue;
        };
        match key {
            "avg10" => avg10 = Some(hundredths(value)?),
            "avg60" => avg60 = Some(hundredths(value)?),
            "avg300" => avg300 = Some(hundredths(value)?),
            "total" => total_us = Some(value.parse::<u64>().ok()?),
            _ => {}
        }
    }
    Some(PressureLine {
        avg10: avg10?,
        avg60: avg60?,
        avg300: avg300?,
        total_us: total_us?,
    })
}

fn parse_pressure(text: &str) -> Result<Pressure, String> {
    let some = pressure_line(text, "some").ok_or("no `some` line with four named keys")?;
    Ok(Pressure {
        some,
        full: pressure_line(text, "full"),
    })
}

fn pressure_field(reader: &Reader<'_>, rel: &str) -> Field<Pressure> {
    reader.field(rel, parse_pressure)
}

// ---------------------------------------------------------------------------
// Filesystems
// ---------------------------------------------------------------------------

/// What `statvfs(2)` reported about one filesystem, in bytes and inodes. A zero
/// inode total is a real reading on a filesystem that does not count them
/// (`f_files == 0`), and it is recorded as the number it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FsStat {
    /// `f_frsize`: the fragment size every byte figure is counted in.
    pub block_size: u64,
    /// `f_frsize * f_blocks`.
    pub total_bytes: u64,
    /// `f_frsize * f_bavail`: what an unprivileged process may use.
    pub available_bytes: u64,
    /// `f_files`.
    pub total_inodes: u64,
    /// `f_favail`.
    pub available_inodes: u64,
}

impl fmt::Display for FsStat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "block={} B total={} B available={} B inodes={} inodes_available={}",
            self.block_size,
            self.total_bytes,
            self.available_bytes,
            self.total_inodes,
            self.available_inodes
        )
    }
}

/// The `statvfs(2)` provider, a parameter of the sampler so a fixture supplies
/// numbers without a filesystem that answers with them. Every implementation
/// returns a reason in the same closed set the file readers use.
pub trait StatVfs {
    /// Bytes and inodes for `path`.
    fn statvfs(&self, path: &Path) -> Result<FsStat, Unknown>;
}

/// glibc's `struct statvfs` for LP64 Linux, mirrored field for field from
/// `/usr/include/bits/statvfs.h` (sha256 b8d0498e…cd5e2). This is the one layout the
/// module trusts that it cannot check by reading the file, so the mirror is
/// complete — every field including `f_type` and `__f_spare` — and every offset
/// and the total size are asserted at compile time below. A toolchain whose
/// header differs fails the build instead of returning a wrong number. The
/// fields this module reads (`f_frsize`, `f_blocks`, `f_bavail`, `f_files`,
/// `f_favail`) are all `f_blocks`-or-earlier, so their offsets follow from the
/// field order alone.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod raw {
    #[repr(C)]
    pub struct StatVfs {
        pub f_bsize: u64,
        pub f_frsize: u64,
        pub f_blocks: i64,
        pub f_bfree: i64,
        pub f_bavail: i64,
        pub f_files: i64,
        pub f_ffree: i64,
        pub f_favail: i64,
        pub f_fsid: u64,
        pub f_flag: u64,
        pub f_namemax: u64,
        pub f_type: u32,
        pub f_spare: [i32; 5],
    }

    extern "C" {
        pub fn statvfs(path: *const std::ffi::c_char, buf: *mut StatVfs) -> i32;
    }

    /// An empty struct to write into; every field is overwritten by the call.
    pub const ZERO: StatVfs = StatVfs {
        f_bsize: 0,
        f_frsize: 0,
        f_blocks: 0,
        f_bfree: 0,
        f_bavail: 0,
        f_files: 0,
        f_ffree: 0,
        f_favail: 0,
        f_fsid: 0,
        f_flag: 0,
        f_namemax: 0,
        f_type: 0,
        f_spare: [0; 5],
    };

    const _: () = {
        use core::mem::{align_of, offset_of, size_of};
        assert!(size_of::<StatVfs>() == 112);
        assert!(align_of::<StatVfs>() == 8);
        assert!(offset_of!(StatVfs, f_bsize) == 0);
        assert!(offset_of!(StatVfs, f_frsize) == 8);
        assert!(offset_of!(StatVfs, f_blocks) == 16);
        assert!(offset_of!(StatVfs, f_bfree) == 24);
        assert!(offset_of!(StatVfs, f_bavail) == 32);
        assert!(offset_of!(StatVfs, f_files) == 40);
        assert!(offset_of!(StatVfs, f_ffree) == 48);
        assert!(offset_of!(StatVfs, f_favail) == 56);
        assert!(offset_of!(StatVfs, f_fsid) == 64);
        assert!(offset_of!(StatVfs, f_flag) == 72);
        assert!(offset_of!(StatVfs, f_namemax) == 80);
        assert!(offset_of!(StatVfs, f_type) == 88);
        assert!(offset_of!(StatVfs, f_spare) == 92);
    };
}

/// The real `statvfs(2)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostStatVfs;

#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
impl StatVfs for HostStatVfs {
    fn statvfs(&self, path: &Path) -> Result<FsStat, Unknown> {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;

        let text = CString::new(path.as_os_str().as_bytes()).map_err(|_| Unknown::Malformed {
            detail: format!("{} contains a NUL byte", path.display()),
        })?;
        let mut buf = raw::ZERO;
        // SAFETY: `text` is a NUL-terminated path that outlives the call, and
        // `buf` is a live `struct statvfs` for the same target the layout
        // assertions above are checked against. The call writes only through
        // `buf`.
        let rc = unsafe { raw::statvfs(text.as_ptr(), &mut buf) };
        if rc != 0 {
            return Err(Unknown::Unreadable {
                code: std::io::Error::last_os_error().raw_os_error().unwrap_or(-1),
            });
        }
        // glibc's counts are signed. A negative count is not a number this
        // module passes on as an unsigned figure.
        let count = |name: &str, value: i64| -> Result<u64, Unknown> {
            u64::try_from(value).map_err(|_| Unknown::Malformed {
                detail: format!("statvfs({}) reports {name} = {value}", path.display()),
            })
        };
        Ok(FsStat {
            block_size: buf.f_frsize,
            total_bytes: buf
                .f_frsize
                .saturating_mul(count("f_blocks", buf.f_blocks)?),
            available_bytes: buf
                .f_frsize
                .saturating_mul(count("f_bavail", buf.f_bavail)?),
            total_inodes: count("f_files", buf.f_files)?,
            available_inodes: count("f_favail", buf.f_favail)?,
        })
    }
}

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
impl StatVfs for HostStatVfs {
    fn statvfs(&self, path: &Path) -> Result<FsStat, Unknown> {
        Err(Unknown::Unsupported {
            detail: format!(
                "no statvfs(2) layout for this target; {} is unreadable here",
                path.display()
            ),
        })
    }
}

/// What a filesystem figure is for. A report, not a policy: the floors belong to
/// [`AdmissionPolicy`] and this enum only says which sample a reading came from.
/// The admission path thresholds memory, CPU and pressure **and the sampled
/// filesystem's free bytes and free inodes** — [`admit`]'s two disk floors, set
/// for the launch path by [`crate::fleet::launch_policy`] — and what a disk floor
/// is worth on a given scratch root is the policy owner's call, not this module's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsKind {
    /// Durable storage.
    Disk,
    /// A memory-backed filesystem.
    Tmpfs,
}

impl fmt::Display for FsKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disk => f.write_str("disk"),
            Self::Tmpfs => f.write_str("tmpfs"),
        }
    }
}

/// One named filesystem to sample.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsTarget {
    /// The name the snapshot reports it under.
    pub name: String,
    /// What the figure is for.
    pub kind: FsKind,
    /// The absolute path on the real host, resolved under the sampler root.
    pub path: PathBuf,
}

/// One sampled filesystem: the target it was, and the reading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesystemSample {
    /// The name from the target.
    pub name: String,
    /// The kind from the target.
    pub kind: FsKind,
    /// The host path, before it was resolved under the root.
    pub path: PathBuf,
    /// The resolved path the `statvfs(2)` call was made on.
    pub resolved: PathBuf,
    /// The reading.
    pub stat: Field<FsStat>,
}
