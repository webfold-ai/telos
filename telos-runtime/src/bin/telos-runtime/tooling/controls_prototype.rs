//! Prototype measurement harness for a warm prepared-root + shared private
//! `CARGO_TARGET_DIR` control cycle.
//!
//! # SCOPE AND ATTRIBUTION (correction V)
//!
//! **SPIKE ONLY.** This is a throwaway measurement spike, not a protocol, and
//! it is not evidence for a campaign decision.
//!
//! **The measured source is historical.** `prepare_canonical_root` builds its
//! root from `git archive HEAD`, which EXCLUDES every uncommitted change and
//! every untracked source file. The numbers this module prints therefore
//! describe the **HEAD source identity**, not the current working tree. The
//! current dirty source was NOT what was measured. Every number must carry this
//! attribution.
//!
//! **No parallel runtime.** This module is NOT a runner and must not be
//! integrated as one. It is referenced only by its measurement test; nothing in
//! the library, `tooling/mod.rs`, `main.rs` or any production path uses it.
//! Production execution must remain single-path through
//! `controls::run_control` / `controls_group`. A current-source prepared cycle
//! would require real content binding of the prepared bytes (dirty work
//! included) and is a later, separate slice.
//!
//! Two conservative controls are applied and are CHOICES, not proven
//! mechanisms:
//!
//! * `CARGO_INCREMENTAL=0` — no incremental cache is assumed to exist or be
//!   reusable across cycles;
//! * the edited file's mtime is advanced strictly forward (into the future)
//!   before every build, so mtime-based staleness detection cannot miss an
//!   edit. This was adopted as a control because a past mtime was observed to
//!   make cargo skip the rebuild entirely and run the stale binary green.
//!
//! Routes are classified, not flattened:
//!
//! * `cargo test ...` recompiles the seeded source, so the produced test-binary
//!   digest MUST change baseline -> mutation and mutation -> restore;
//! * a non-cargo static check over source text cannot change an executable, so
//!   its witness digest is expected NOT to change and the mutation signal is
//!   the checker's own output. Coverage is not reduced: the cycle still runs,
//!   the mutation must still be observed red and the restore green.

use anyhow::{bail, Context, Result};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// A prepared throwaway root carved from a fixed revision, removed on drop.
pub struct PreparedRoot {
    pub root: PathBuf,
    pub revision: String,
    /// Explicit attribution: the measured source is historical, dirty work is
    /// excluded.
    pub source_identity: String,
}

impl Drop for PreparedRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The source identity a prepared root binds: revision plus explicit
/// attribution that the measured bytes are historical HEAD, not the working
/// tree.
#[derive(Debug, Clone)]
pub struct SourceIdentity {
    pub revision: String,
    pub source_identity: String,
}

impl PreparedRoot {
    pub fn identity(&self) -> SourceIdentity {
        SourceIdentity {
            revision: self.revision.clone(),
            source_identity: self.source_identity.clone(),
        }
    }
}

/// Prepare ONE fixed canonical source root under `base` from `repo`'s HEAD.
///
/// `git archive HEAD` is used rather than a copy of the live working tree so
/// the root is a fixed, reproducible revision: the catalogue anchors are
/// checked against this root before any cycle runs.
pub fn prepare_canonical_root(base: &Path, repo: &Path) -> Result<PreparedRoot> {
    fs::create_dir_all(base).with_context(|| format!("create {}", base.display()))?;
    let root = base.join(format!("proto-{}-root", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).with_context(|| format!("create {}", root.display()))?;
    let revision = command_stdout(
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["rev-parse", "HEAD"]),
    )
    .context("git rev-parse HEAD")?
    .trim()
    .to_owned();
    let tar = base.join(format!("proto-{}.tar", std::process::id()));
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["archive", "--format=tar", "-o"])
        .arg(&tar)
        .arg("HEAD")
        .status()
        .context("spawn git archive")?;
    if !status.success() {
        bail!("git archive HEAD failed: {status}");
    }
    let status = Command::new("tar")
        .arg("-xf")
        .arg(&tar)
        .arg("-C")
        .arg(&root)
        .status()
        .context("spawn tar")?;
    let _ = fs::remove_file(&tar);
    if !status.success() {
        bail!("tar extract failed: {status}");
    }
    let source_identity = format!(
        "git-archive HEAD {revision} (historical source only; \
         excludes uncommitted and untracked sources; NOT the working tree)"
    );
    Ok(PreparedRoot {
        root,
        revision,
        source_identity,
    })
}

fn command_stdout(command: &mut Command) -> Result<String> {
    let output = command.output().context("run command")?;
    if !output.status.success() {
        bail!(
            "command failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// How a recipe's acceptance command is classified for the witness check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteClass {
    /// `cargo test`: the mutation changes compiled code, so the test binary is
    /// recompiled and its digest must change.
    CargoTestExecutable,
    /// A non-cargo static check over source text: no executable is produced
    /// from the mutated source, so its witness digest must NOT change.
    SourceTextStaticCheck,
}

/// One catalogue recipe, reduced to the fields the prototype needs.
#[derive(Debug, Clone)]
pub struct Recipe {
    pub name: String,
    pub path: String,
    pub old: String,
    pub new: String,
    pub accept: Vec<String>,
    pub expect_output: Option<String>,
    pub expected_test: Option<String>,
}

impl Recipe {
    pub fn route_class(&self) -> RouteClass {
        let cargo_test = self.accept.first().map(String::as_str) == Some("cargo")
            && self.accept.get(1).map(String::as_str) == Some("test");
        if cargo_test {
            RouteClass::CargoTestExecutable
        } else {
            RouteClass::SourceTextStaticCheck
        }
    }
}

/// One measured cycle.
#[derive(Debug, Clone)]
pub struct Cycle {
    pub index: usize,
    /// Digest of the witness before the mutation (warm-up for cycle 0, the
    /// previous cycle's restore afterwards).
    pub baseline_digest: Option<String>,
    pub mutation_digest: Option<String>,
    pub restore_digest: Option<String>,
    pub mutation_exit: Option<i32>,
    pub restore_exit: Option<i32>,
    /// The seeded mutation produced the named red signal.
    pub mutation_observed: bool,
    /// The restore produced the green signal.
    pub restore_observed: bool,
    /// Every edited path read back byte-identical to the pre-cycle snapshot.
    pub restored_byte_exact: bool,
    pub mutation_wall: Duration,
    pub restore_wall: Duration,
    /// Time spent computing the witness digests. This is measurement
    /// instrumentation, NOT protocol work, and is excluded from `wall`.
    pub witness_wall: Duration,
    /// Whole protocol cycle: mutate -> build/test -> restore -> build/test.
    /// Excludes the digest witness (`witness_wall`) and is the number to quote.
    pub wall: Duration,
}

/// The full prototype measurement.
#[derive(Debug)]
pub struct PrototypeReport {
    pub recipe: String,
    pub route: RouteClass,
    pub revision: String,
    /// Explicit attribution of the measured source (historical HEAD, dirty work
    /// excluded).
    pub source_identity: String,
    pub cycles: Vec<Cycle>,
    pub warm_up: Duration,
    pub warm_up_exit: Option<i32>,
    pub warm_up_digest: Option<String>,
    /// Tail of the warm-up command's combined output, for diagnosis.
    pub warm_up_output: String,
    pub target_footprint_warm: u64,
    pub target_footprint_final: u64,
    /// True when the route's witness behaves as its class requires.
    pub witness_route_ok: bool,
}

impl PrototypeReport {
    pub fn all_restored(&self) -> bool {
        self.cycles.iter().all(|cycle| cycle.restored_byte_exact)
    }

    pub fn all_stages_observed(&self) -> bool {
        self.cycles
            .iter()
            .all(|cycle| cycle.mutation_observed && cycle.restore_observed)
    }

    pub fn median(&self) -> Duration {
        let mut sorted = self.walls();
        sorted.sort();
        median_of(&sorted)
    }

    /// Nearest-rank p99 over N cycles: with N < 100 this is the maximum. The
    /// estimator is named so the number is not over-read.
    pub fn p99(&self) -> Duration {
        let mut sorted = self.walls();
        sorted.sort();
        nearest_rank(&sorted, 0.99)
    }

    pub fn mean(&self) -> Duration {
        let walls = self.walls();
        if walls.is_empty() {
            return Duration::ZERO;
        }
        let total: u128 = walls.iter().map(Duration::as_nanos).sum();
        Duration::from_nanos((total / walls.len() as u128) as u64)
    }

    pub fn min(&self) -> Duration {
        self.walls().into_iter().min().unwrap_or(Duration::ZERO)
    }

    pub fn max(&self) -> Duration {
        self.walls().into_iter().max().unwrap_or(Duration::ZERO)
    }

    fn walls(&self) -> Vec<Duration> {
        self.cycles.iter().map(|cycle| cycle.wall).collect()
    }

    pub fn print_evidence(&self) {
        println!(
            "PROTOTYPE route={:?} recipe={} revision={} cycles={}",
            self.route,
            self.recipe,
            self.revision,
            self.cycles.len()
        );
        println!("PROTOTYPE source_identity={}", self.source_identity);
        println!(
            "PROTOTYPE scope=SPIKE (not a protocol; not campaign evidence; current dirty \
             source NOT measured)"
        );
        println!(
            "PROTOTYPE controls=CHOICES: CARGO_INCREMENTAL=0; edited-file mtime advanced \
             strictly forward before every build (no mechanism proven)"
        );
        println!(
            "PROTOTYPE warm_up={:.3}s warm_exit={:?} warm_digest={}",
            self.warm_up.as_secs_f64(),
            self.warm_up_exit,
            short(self.warm_up_digest.as_deref())
        );
        if self.warm_up_exit != Some(0) {
            println!(
                "PROTOTYPE warm_output_tail={}",
                self.warm_up_output.trim_end().replace('\n', " | ")
            );
        }
        println!(
            "PROTOTYPE per_cycle median={:.3}s p99(nearest-rank over N)={:.3}s mean={:.3}s \
             min={:.3}s max={:.3}s",
            self.median().as_secs_f64(),
            self.p99().as_secs_f64(),
            self.mean().as_secs_f64(),
            self.min().as_secs_f64(),
            self.max().as_secs_f64()
        );
        println!(
            "PROTOTYPE footprint target_warm={:.1}MiB target_final={:.1}MiB",
            self.target_footprint_warm as f64 / (1024.0 * 1024.0),
            self.target_footprint_final as f64 / (1024.0 * 1024.0)
        );
        let witness_total: f64 = self
            .cycles
            .iter()
            .map(|cycle| cycle.witness_wall.as_secs_f64())
            .sum();
        println!(
            "PROTOTYPE witness_overhead_total={witness_total:.3}s (sha256 of the produced test \
             binary; instrumentation, excluded from wall)"
        );
        for cycle in &self.cycles {
            println!(
                "PROTOTYPE cycle={} wall={:.3}s mut={:.3}s rest={:.3}s witness={:.3}s \
                 mut_exit={:?} rest_exit={:?} obs={}/{} restored={} digests b={} m={} r={}",
                cycle.index,
                cycle.wall.as_secs_f64(),
                cycle.mutation_wall.as_secs_f64(),
                cycle.restore_wall.as_secs_f64(),
                cycle.witness_wall.as_secs_f64(),
                cycle.mutation_exit,
                cycle.restore_exit,
                cycle.mutation_observed as u8,
                cycle.restore_observed as u8,
                cycle.restored_byte_exact as u8,
                short(cycle.baseline_digest.as_deref()),
                short(cycle.mutation_digest.as_deref()),
                short(cycle.restore_digest.as_deref())
            );
        }
        println!(
            "PROTOTYPE witness_route_ok={} all_restored={} all_stages_observed={}",
            self.witness_route_ok,
            self.all_restored(),
            self.all_stages_observed()
        );
    }
}

fn short(digest: Option<&str>) -> &str {
    match digest {
        Some(value) if value.len() >= 12 => &value[..12],
        Some(value) => value,
        None => "none",
    }
}

fn median_of(sorted: &[Duration]) -> Duration {
    match sorted.len() {
        0 => Duration::ZERO,
        n if n % 2 == 1 => sorted[n / 2],
        n => {
            let low = sorted[n / 2 - 1].as_nanos();
            let high = sorted[n / 2].as_nanos();
            Duration::from_nanos(((low + high) / 2) as u64)
        }
    }
}

fn nearest_rank(sorted: &[Duration], quantile: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let rank = ((quantile * sorted.len() as f64).ceil() as usize).max(1);
    sorted[rank.min(sorted.len()) - 1]
}

struct RunResult {
    exit: Option<i32>,
    output: String,
    wall: Duration,
}

struct Harness {
    recipe: Recipe,
    root: PathBuf,
    target: PathBuf,
    scratch: PathBuf,
    program: PathBuf,
    timeout: Duration,
    runs: u64,
}

impl Harness {
    fn run_accept(&mut self) -> Result<RunResult> {
        let log = self.scratch.join(format!("run-{:04}.log", self.runs));
        self.runs += 1;
        let out = fs::File::create(&log).with_context(|| format!("create {}", log.display()))?;
        let err = out.try_clone().context("clone log handle")?;
        let mut command = Command::new(&self.program);
        command
            .args(self.recipe.accept.iter().skip(1))
            .current_dir(&self.root)
            .env("CARGO_TARGET_DIR", &self.target)
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_TERM_COLOR", "never")
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err));
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let started = Instant::now();
        let mut child = command
            .spawn()
            .with_context(|| format!("spawn `{}`", self.program.display()))?;
        let status = loop {
            match child.try_wait().context("wait on accept command")? {
                Some(status) => break Some(status),
                None => {
                    if started.elapsed() >= self.timeout {
                        kill_tree(&mut child);
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        };
        let wall = started.elapsed();
        let mut text = String::new();
        fs::File::open(&log)
            .and_then(|mut file| file.read_to_string(&mut text))
            .with_context(|| format!("read {}", log.display()))?;
        let _ = fs::remove_file(&log);
        let Some(status) = status else {
            bail!(
                "accept command `{}` timed out after {:.1}s",
                self.recipe.name,
                wall.as_secs_f64()
            );
        };
        Ok(RunResult {
            exit: status.code(),
            output: text,
            wall,
        })
    }

    /// The route's witness digest after a build.
    ///
    /// Cargo-test route: the produced test binary, discovered from cargo's own
    /// `Running ... (path)` line. Source-text route: no executable is produced
    /// from the mutated source, so the witness is the acceptance program itself
    /// (the checker), which the mutation cannot change.
    fn witness_digest(&self, output: &str) -> Result<Option<String>> {
        match self.recipe.route_class() {
            RouteClass::CargoTestExecutable => match discover_test_binary(output, &self.target) {
                Some(path) => Ok(Some(telos_core::store::sha256_hex(
                    &fs::read(&path)
                        .with_context(|| format!("read test binary {}", path.display()))?,
                ))),
                None => Ok(None),
            },
            RouteClass::SourceTextStaticCheck => Ok(Some(telos_core::store::sha256_hex(
                &fs::read(&self.program)
                    .with_context(|| format!("read program {}", self.program.display()))?,
            ))),
        }
    }

    fn apply_mutation(&self, step: u64) -> Result<()> {
        let path = self.root.join(&self.recipe.path);
        let text = fs::read_to_string(&path)
            .with_context(|| format!("read mutation target {}", path.display()))?;
        let count = text.matches(&self.recipe.old).count();
        if count != 1 {
            bail!(
                "seeded anchor matched {count} time(s) in {} (expected exactly 1)",
                self.recipe.path
            );
        }
        let mutated = text.replacen(&self.recipe.old, &self.recipe.new, 1);
        fs::write(&path, mutated).with_context(|| format!("write {}", path.display()))?;
        advance_mtime(&path, step)
    }

    fn restore_original(&self, original: &[u8], step: u64) -> Result<()> {
        let path = self.root.join(&self.recipe.path);
        fs::write(&path, original).with_context(|| format!("write {}", path.display()))?;
        advance_mtime(&path, step)
    }
}

/// Time `cycles` of `mutate -> build/test -> restore -> build/test` against ONE
/// prepared root and ONE private `CARGO_TARGET_DIR`, warming the target once.
pub fn run_prototype(
    recipe: &Recipe,
    root: &Path,
    target: &Path,
    scratch: &Path,
    identity: &SourceIdentity,
    cycles: usize,
    timeout: Duration,
) -> Result<PrototypeReport> {
    let root = root
        .canonicalize()
        .with_context(|| format!("resolve root {}", root.display()))?;
    fs::create_dir_all(target).with_context(|| format!("create target {}", target.display()))?;
    let target = target
        .canonicalize()
        .with_context(|| format!("resolve target {}", target.display()))?;
    fs::create_dir_all(scratch).with_context(|| format!("create scratch {}", scratch.display()))?;

    let program = resolve_program(
        recipe
            .accept
            .first()
            .context("accept command has no program")?,
    )?;
    let original = fs::read(root.join(&recipe.path))
        .with_context(|| format!("read mutation target {}", recipe.path))?;
    let text = std::str::from_utf8(&original).context("mutation target is not UTF-8")?;
    let count = text.matches(&recipe.old).count();
    if count != 1 {
        bail!(
            "seeded anchor matched {count} time(s) in {} in the prepared root (expected exactly 1)",
            recipe.path
        );
    }

    let mut harness = Harness {
        recipe: recipe.clone(),
        root: root.clone(),
        target: target.clone(),
        scratch: scratch.to_path_buf(),
        program,
        timeout,
        runs: 0,
    };

    // One-off warm-up: the first baseline build populates the private target.
    let warm = harness.run_accept()?;
    let warm_digest = harness.witness_digest(&warm.output)?;
    let target_footprint_warm = footprint(&target);

    let mut records = Vec::with_capacity(cycles);
    let mut baseline_digest = warm_digest.clone();
    let mut step = 0u64;
    for index in 0..cycles {
        // Protocol cycle time: source edits + the two build/test commands. The
        // witness hashing is instrumentation and is timed separately.
        let mut wall = Duration::ZERO;

        step += 1;
        let edit_start = Instant::now();
        harness.apply_mutation(step)?;
        wall += edit_start.elapsed();
        let mutation = harness.run_accept()?;
        wall += mutation.wall;
        let witness_start = Instant::now();
        let mutation_digest = harness.witness_digest(&mutation.output)?;
        let mut witness_wall = witness_start.elapsed();

        step += 1;
        let edit_start = Instant::now();
        harness.restore_original(&original, step)?;
        wall += edit_start.elapsed();
        let restore = harness.run_accept()?;
        wall += restore.wall;
        let readback_start = Instant::now();
        let restored_byte_exact = fs::read(root.join(&recipe.path))
            .with_context(|| format!("read back {}", recipe.path))?
            == original;
        wall += readback_start.elapsed();
        let witness_start = Instant::now();
        let restore_digest = harness.witness_digest(&restore.output)?;
        witness_wall += witness_start.elapsed();

        records.push(Cycle {
            index,
            baseline_digest: baseline_digest.clone(),
            mutation_digest,
            restore_digest: restore_digest.clone(),
            mutation_exit: mutation.exit,
            restore_exit: restore.exit,
            mutation_observed: observed(&harness.recipe, &mutation, true),
            restore_observed: observed(&harness.recipe, &restore, false),
            restored_byte_exact,
            mutation_wall: mutation.wall,
            restore_wall: restore.wall,
            witness_wall,
            wall,
        });
        baseline_digest = restore_digest;
    }

    let target_footprint_final = footprint(&target);
    let route = recipe.route_class();
    let witness_route_ok = match route {
        RouteClass::CargoTestExecutable => {
            warm_digest.is_some()
                && records.iter().all(|cycle| {
                    cycle.mutation_digest.is_some()
                        && cycle.mutation_digest != cycle.baseline_digest
                        && cycle.restore_digest == cycle.baseline_digest
                })
        }
        RouteClass::SourceTextStaticCheck => {
            warm_digest.is_some()
                && records.iter().all(|cycle| {
                    cycle.mutation_digest == cycle.baseline_digest
                        && cycle.restore_digest == cycle.baseline_digest
                })
        }
    };

    Ok(PrototypeReport {
        recipe: recipe.name.clone(),
        route,
        revision: identity.revision.clone(),
        source_identity: identity.source_identity.clone(),
        cycles: records,
        warm_up: warm.wall,
        warm_up_exit: warm.exit,
        warm_up_digest: warm_digest,
        warm_up_output: warm.output,
        target_footprint_warm,
        target_footprint_final,
        witness_route_ok,
    })
}

/// Did this stage produce the signal the route requires?
fn observed(recipe: &Recipe, run: &RunResult, expect_red: bool) -> bool {
    if expect_red {
        if run.exit == Some(0) {
            return false;
        }
        if let Some(marker) = &recipe.expect_output {
            return run.output.contains(marker);
        }
        if let Some(test) = &recipe.expected_test {
            return run.output.contains(test) && run.output.contains("FAILED");
        }
        true
    } else {
        run.exit == Some(0)
            && recipe
                .expect_output
                .as_ref()
                .is_none_or(|marker| !run.output.contains(marker))
    }
}

/// Advance the edited file's mtime strictly forward (future) so mtime-based
/// staleness detection cannot skip the rebuild. This is a CHOICE of control.
fn advance_mtime(path: &Path, step: u64) -> Result<()> {
    let when = SystemTime::now() + Duration::from_secs(step);
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .with_context(|| format!("open {} for mtime", path.display()))?;
    file.set_modified(when)
        .with_context(|| format!("set mtime on {}", path.display()))?;
    Ok(())
}

/// Parse cargo's `Running ... (path)` line for the built test binary.
fn discover_test_binary(output: &str, target: &Path) -> Option<PathBuf> {
    for line in output.lines() {
        let Some(open) = line.find('(') else {
            continue;
        };
        let Some(close) = line.rfind(')') else {
            continue;
        };
        if close <= open {
            continue;
        }
        let candidate = Path::new(line[open + 1..close].trim());
        if candidate.is_absolute() && candidate.starts_with(target) && candidate.is_file() {
            return Some(candidate.to_path_buf());
        }
    }
    None
}

fn resolve_program(name: &str) -> Result<PathBuf> {
    // Deliberately do NOT canonicalize: a rustup `cargo` shim dispatches on its
    // own file name, and canonicalizing turns `cargo` into `rustup`, which then
    // rejects `test -p ...` as a rustup argument.
    if name.contains('/') {
        return Ok(PathBuf::from(name));
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    bail!("cannot resolve program `{name}` on PATH")
}

fn footprint(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        match entry.metadata() {
            Ok(meta) if meta.is_dir() => total += footprint(&entry.path()),
            Ok(meta) => total += meta.len(),
            Err(_) => {}
        }
    }
    total
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}
