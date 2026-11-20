//! process_deadline — deadline-bounded shell execution for `ToolRunner`'s
//! `Bash` arm.
//!
//! `#[path]`-included from `action.rs` as `mod process_deadline`. It is its own
//! file because `action.rs` is already at its size budget and because the
//! spawn-gate / drain / reap invariants are one self-contained concern with
//! their own gates.
//!
//! **Covered population.** The bounded executor is Linux-only
//! (`target_os = "linux"`): it relies on the asm-generic/Linux `O_NONBLOCK`
//! value (`0o4000`) and a `kill(-pgid)` that reaches this call's own group. On
//! any other target a `Some(deadline)` request is REFUSED with the typed
//! [`super::BASH_DEADLINE_REFUSED`] cause rather than run unbounded.
//!
//! Invariants, each gated in `mod tests` below:
//!
//! 1. **Spawn gate.** An already-expired deadline returns before `spawn`, so no
//!    process is created and no command side effect can run.
//! 2. **Deadline-independent drain.** stdout/stderr are drained with
//!    non-blocking reads on this thread, so a writer that never closes the pipe
//!    including a `setsid` descendant that escaped the process group — cannot
//!    make the call block past the deadline. A pipe that cannot be made
//!    non-blocking is refused, never read blocking. No reader thread is spawned,
//!    so there is no detached reader to leak; our read ends close on return.
//! 3. **Bounded retention at the read.** At most [`MAX_RETAINED_PER_STREAM`]
//!    bytes per stream are ever accumulated; the rest is counted and dropped
//!    while still being drained (so a writer is never blocked). The reported
//!    output bound is therefore a real memory bound, not a post-hoc truncation
//!    of an unbounded `read_to_end`.
//! 4. **Owned reaping on every exit path — with an explicit exclusion.**
//!    Success, deadline, and error exits all `kill(-pgid)` this call's own
//!    process group and reap the direct child. Reaping is by owned PID and owned
//!    group only — never a name match (`pkill -f`), which could kill an
//!    unrelated process that happens to share a name. A descendant that
//!    deliberately detached with `setsid` is DRAINED but NOT killed: it left
//!    this call's process group, so NO all-descendants claim is made. A fixture
//!    that creates one must clean it up by its OWN recorded PID.
//! 5. **Typed refusal, never a silent fallback.** A platform or pipe that cannot
//!    enforce the deadline is refused, and a genuine read error is reported as
//!    an error — never reinterpreted as a clock cause.

#[cfg(target_os = "linux")]
use std::io::Read;
#[cfg(target_os = "linux")]
use std::process::{Child, Command, ExitStatus, Stdio};
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::Instant;

use super::{failed, ActionResult, BASH_DEADLINE_EXCEEDED, BASH_DEADLINE_REFUSED};

#[cfg(target_os = "linux")]
use super::{bash_result, truncate};

/// Hard cap on bytes accumulated from either stream. Anything past it is
/// drained but only counted — never stored.
pub(crate) const MAX_RETAINED_PER_STREAM: usize = 16 * 1024;

/// The display bound applied to the combined retained output (`bash_result`
/// truncates to the same figure). Retention is already capped, so the printed
/// bound is true.
#[cfg(target_os = "linux")]
const MAX_REPORTED: usize = 16_000;

/// Upper bound on the bytes one stream may deliver before the poll loop
/// re-checks the deadline. Without it a writer faster than the reader could keep
/// a tick busy forever and starve the deadline check.
#[cfg(target_os = "linux")]
const MAX_DRAIN_BYTES_PER_TICK: usize = 64 * 1024;

/// Upper bound on `read(2)` ATTEMPTS one stream may make before the poll loop
/// re-checks the deadline. `EINTR` (`Interrupted`) is retried and delivers no
/// bytes, so a byte-only bound lets a signal storm spin one tick forever without
/// ever returning to the outer deadline check. Counting attempts — including
/// `Interrupted` — keeps every tick finite.
#[cfg(target_os = "linux")]
const MAX_READ_ATTEMPTS_PER_TICK: usize = 1024;

/// One `read(2)` per iteration.
#[cfg(target_os = "linux")]
const READ_CHUNK: usize = 8 * 1024;

/// Poll granularity between deadline checks.
#[cfg(target_os = "linux")]
const POLL_INTERVAL: Duration = Duration::from_millis(2);

/// A byte sink that retains at most `cap` bytes but counts every byte pushed.
/// This is the read-time bound: memory does not grow with the command's output.
#[derive(Debug)]
pub(crate) struct BoundedBuf {
    retained: Vec<u8>,
    total: u64,
    cap: usize,
}

impl BoundedBuf {
    fn with_cap(cap: usize) -> Self {
        Self {
            retained: Vec::new(),
            total: 0,
            cap,
        }
    }

    /// Append `chunk`, retaining at most `cap` bytes in total but counting all.
    fn push(&mut self, chunk: &[u8]) {
        self.total = self.total.saturating_add(chunk.len() as u64);
        let room = self.cap.saturating_sub(self.retained.len());
        if room > 0 {
            let take = room.min(chunk.len());
            self.retained.extend_from_slice(&chunk[..take]);
        }
    }

    fn retained(&self) -> &[u8] {
        &self.retained
    }

    fn total(&self) -> u64 {
        self.total
    }

    fn truncated(&self) -> bool {
        self.total > self.cap as u64
    }
}

/// Run `command` under an absolute `deadline`. See the module docs for the
/// invariants; this function is the spawn gate plus dispatch.
pub(super) fn bash_bounded(command: &str, deadline: Instant) -> ActionResult {
    let started = Instant::now();

    // (1) SPAWN GATE — an expired deadline must not create a process at all.
    if Instant::now() >= deadline {
        return failed(format!(
            "bash {BASH_DEADLINE_EXCEEDED}: deadline already expired before spawn"
        ));
    }

    // No deadline-bounded executor on this target: the non-blocking read below
    // is Linux-only (`O_NONBLOCK` is the asm-generic/Linux 0o4000; other systems
    // differ) and there is no portable process-group kill. Rather than claim a
    // deadline this platform cannot enforce, and NEVER fall back to an unbounded
    // `bash`, refuse with a typed cause. The spawn gate above still held.
    #[cfg(not(target_os = "linux"))]
    {
        let _ = command;
        let _ = started;
        return failed(format!(
            "bash {BASH_DEADLINE_REFUSED}: deadline-bounded execution is Linux-only \
             (this build targets neither linux nor a supported bounded executor)"
        ));
    }

    #[cfg(target_os = "linux")]
    {
        let mut cmd = Command::new("sh");
        cmd.arg("-lc")
            .arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        use std::os::unix::process::CommandExt;
        // Own process group: `kill(-pgid)` then reaches descendants that stayed
        // in this group. A `setsid`-detached descendant leaves the group and is
        // therefore NOT killed (it is drained, not reaped) — no all-descendants
        // claim is made for it.
        cmd.process_group(0);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => return failed(format!("bash failed: {err}")),
        };
        let pgid = child.id() as i32;
        drain_bounded(&mut child, pgid, started, deadline)
    }
}

/// (2) Non-blocking, deadline-checked drain of both pipes on this thread.
/// (1)/(5) A pipe that cannot be made non-blocking is REFUSED (never read
/// blocking, which the deadline could not interrupt); a genuine read error is
/// surfaced rather than swallowed and later mislabelled a clock cause.
/// (4) Every return path reaps the owned child and process group.
#[cfg(target_os = "linux")]
fn drain_bounded(
    child: &mut Child,
    pgid: i32,
    started: Instant,
    deadline: Instant,
) -> ActionResult {
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    if let Some(pipe) = stdout.as_ref() {
        if let Err(err) = set_nonblocking(pipe) {
            reap_owned(child, pgid);
            return failed(format!(
                "bash {BASH_DEADLINE_REFUSED}: cannot make stdout non-blocking ({err}); \
                 refusing to read it blocking under a deadline"
            ));
        }
    }
    if let Some(pipe) = stderr.as_ref() {
        if let Err(err) = set_nonblocking(pipe) {
            reap_owned(child, pgid);
            return failed(format!(
                "bash {BASH_DEADLINE_REFUSED}: cannot make stderr non-blocking ({err}); \
                 refusing to read it blocking under a deadline"
            ));
        }
    }

    let mut out = BoundedBuf::with_cap(MAX_RETAINED_PER_STREAM);
    let mut err = BoundedBuf::with_cap(MAX_RETAINED_PER_STREAM);
    let mut chunk = [0u8; READ_CHUNK];
    let mut out_eof = stdout.is_none();
    let mut err_eof = stderr.is_none();
    let mut status: Option<ExitStatus> = None;

    loop {
        if Instant::now() >= deadline {
            reap_owned(child, pgid);
            return deadline_exceeded(started, pgid, &out, &err);
        }

        let mut progressed = false;
        if !out_eof {
            if let Some(pipe) = stdout.as_mut() {
                match drain_tick(pipe, &mut out, &mut chunk, &mut out_eof) {
                    Ok(n) => progressed |= n > 0,
                    Err(read_err) => {
                        reap_owned(child, pgid);
                        return failed(format!("bash failed: read stdout: {read_err}"));
                    }
                }
            }
        }
        if !err_eof {
            if let Some(pipe) = stderr.as_mut() {
                match drain_tick(pipe, &mut err, &mut chunk, &mut err_eof) {
                    Ok(n) => progressed |= n > 0,
                    Err(read_err) => {
                        reap_owned(child, pgid);
                        return failed(format!("bash failed: read stderr: {read_err}"));
                    }
                }
            }
        }

        if status.is_none() {
            match child.try_wait() {
                Ok(Some(exit)) => status = Some(exit),
                Ok(None) => {}
                Err(err) => {
                    reap_owned(child, pgid);
                    return failed(format!("bash failed: {err}"));
                }
            }
        }

        // Success requires the child to have exited AND both streams to have
        // reached EOF. A stream still open after the child exits means a
        // descendant is holding the pipe; that is not a completed call, so it
        // waits for the deadline rather than reporting the early `sh` exit.
        if let Some(exit) = status.as_ref() {
            if out_eof && err_eof {
                reap_owned(child, pgid);
                return bash_result(exit, out.retained(), err.retained());
            }
        }

        if !progressed {
            std::thread::sleep(POLL_INTERVAL);
        }
    }
}

/// Read up to one tick's budget from `pipe`, retaining through `buf`. Returns
/// the number of bytes read (0 when the stream is quiet or at EOF). `WouldBlock`
/// ends the tick — that is the expected state for a non-blocking pipe with no
/// data; `Interrupted` retries; any OTHER error is returned so a genuine read
/// failure is reported as an error rather than swallowed and later mislabelled
/// a clock (`deadline_exceeded`) cause.
///
/// The tick is bounded on BOTH axes: delivered bytes AND read attempts. The
/// attempt bound is what makes `Interrupted` safe to retry — an `EINTR` delivers
/// no bytes, so a byte-only bound could never be reached and one tick could spin
/// forever, never returning to the outer deadline check.
#[cfg(target_os = "linux")]
fn drain_tick(
    pipe: &mut impl Read,
    buf: &mut BoundedBuf,
    chunk: &mut [u8],
    eof: &mut bool,
) -> std::io::Result<usize> {
    let mut read_bytes = 0usize;
    let mut attempts = 0usize;
    while attempts < MAX_READ_ATTEMPTS_PER_TICK && read_bytes < MAX_DRAIN_BYTES_PER_TICK {
        attempts += 1;
        match pipe.read(chunk) {
            Ok(0) => {
                *eof = true;
                break;
            }
            Ok(n) => {
                buf.push(&chunk[..n]);
                read_bytes += n;
            }
            Err(ref err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(ref err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(err) => return Err(err),
        }
    }
    Ok(read_bytes)
}

/// Put an owned pipe read end into non-blocking mode. Returns an error if
/// `fcntl` fails, so the caller REFUSES and reaps instead of proceeding to a
/// blocking read the deadline could not interrupt.
///
/// `O_NONBLOCK` is the asm-generic/Linux value (`0o4000`); the bounded executor
/// is therefore compiled only for `target_os = "linux"` (see the module docs)
/// and never for another Unix whose flag value differs.
#[cfg(target_os = "linux")]
fn set_nonblocking(pipe: &impl std::os::unix::io::AsRawFd) -> std::io::Result<()> {
    extern "C" {
        fn fcntl(fd: i32, cmd: i32, arg: i32) -> i32;
    }
    const F_GETFL: i32 = 3;
    const F_SETFL: i32 = 4;
    const O_NONBLOCK: i32 = 0o4000;
    // SAFETY: `fcntl` on an open, owned fd; no memory effects.
    unsafe {
        let flags = fcntl(pipe.as_raw_fd(), F_GETFL, 0);
        if flags < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if fcntl(pipe.as_raw_fd(), F_SETFL, flags | O_NONBLOCK) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// (3) Build the deadline diagnostic from what was actually retained. The
/// `truncated` note is included only when a cap was hit, so it never lies about
/// a dropped byte count.
#[cfg(target_os = "linux")]
fn deadline_exceeded(
    started: Instant,
    pgid: i32,
    out: &BoundedBuf,
    err: &BoundedBuf,
) -> ActionResult {
    let mut data = String::new();
    data.push_str(&String::from_utf8_lossy(out.retained()));
    data.push_str(&String::from_utf8_lossy(err.retained()));
    if out.truncated() || err.truncated() {
        data.push_str(&format!(
            "\n[output truncated: retained {} stdout + {} stderr of {} + {} bytes]\n",
            out.retained().len(),
            err.retained().len(),
            out.total(),
            err.total()
        ));
    }
    failed(format!(
        "bash {BASH_DEADLINE_EXCEEDED}: killed owned process group {pgid} after {}ms \
         (setsid-detached descendants are drained but not killed):\n{}",
        started.elapsed().as_millis(),
        truncate(&data, MAX_REPORTED)
    ))
}

/// (4) Signal this call's own process group, then the direct child, then reap
/// it. Safe after `try_wait` already reaped the child: `kill`/`wait` on a reaped
/// child return an error that is intentionally ignored. The group kill reaches
/// descendants still IN this call's group; a process that detached with
/// `setsid` is deliberately NOT reached and is left running (see the module
/// docs — no all-descendants claim).
#[cfg(target_os = "linux")]
fn reap_owned(child: &mut Child, pgid: i32) {
    kill_process_group(pgid);
    let _ = child.kill();
    let _ = child.wait();
}

/// SIGKILL the whole process group `pgid` (a negative pid targets the group).
/// The C runtime is already linked by `std`; declaring `kill` here avoids
/// pulling `libc` into the zero-required-dep core crate.
#[cfg(target_os = "linux")]
fn kill_process_group(pgid: i32) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const SIGKILL: i32 = 9;
    // SAFETY: `kill` is a process-wide syscall with no memory effects. A
    // non-existent group returns -1, which is ignored.
    unsafe {
        kill(-pgid, SIGKILL);
    }
}

#[cfg(test)]
mod tests {
    use super::BoundedBuf;
    use crate::action::{
        ActionResult, CodeAction, Permissions, ToolRunner, BASH_DEADLINE_EXCEEDED,
    };
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[cfg(target_os = "linux")]
    use super::{drain_tick, set_nonblocking, MAX_READ_ATTEMPTS_PER_TICK, READ_CHUNK};
    #[cfg(target_os = "linux")]
    use std::io::{ErrorKind, Read};

    fn bash(command: &str, budget: Duration) -> (ActionResult, Duration) {
        let start = Instant::now();
        let result = ToolRunner::run_with_deadline(
            &CodeAction::Bash {
                command: command.to_string(),
            },
            &Permissions::allow_all(),
            Some(Instant::now() + budget),
        );
        (result, start.elapsed())
    }

    /// Gate 1: an expired deadline returns without spawning. The marker file is
    /// the falsifier: if the gate let the spawn through, `touch` would create it.
    #[test]
    fn expired_deadline_does_not_spawn() {
        let dir = std::env::temp_dir().join(format!("agent-loop-spawngate-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let marker = dir.join("spawned");
        let _ = std::fs::remove_file(&marker);

        let start = Instant::now();
        let result = ToolRunner::run_with_deadline(
            &CodeAction::Bash {
                command: format!("touch {}; sleep 30", marker.display()),
            },
            &Permissions::allow_all(),
            Some(Instant::now() - Duration::from_millis(1)),
        );
        let elapsed = start.elapsed();

        assert!(
            elapsed < Duration::from_millis(500),
            "the spawn gate must return immediately, took {elapsed:?}"
        );
        assert!(!result.ok, "an expired deadline must not report ok");
        assert!(
            result
                .error
                .unwrap_or_default()
                .contains(BASH_DEADLINE_EXCEEDED),
            "the typed cause must be {BASH_DEADLINE_EXCEEDED}"
        );
        assert!(
            !marker.exists(),
            "the expired-deadline path spawned the command (marker exists)"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Gate 2 (THE RED): `sleep 2 & exit 0` under a 30 ms deadline once returned
    /// `ok=true` after 2.024 s because the drain joined on EOF held open by the
    /// background `sleep`. It must now cut at the deadline.
    #[test]
    fn background_pipe_holder_cannot_outlive_the_deadline() {
        let (result, elapsed) = bash("sleep 2 & exit 0", Duration::from_millis(30));
        assert!(
            elapsed < Duration::from_millis(500),
            "red: the drain waited for EOF past the deadline, took {elapsed:?}"
        );
        assert!(
            !result.ok,
            "red: a deadline-exceeded call reported ok=true: {:?}",
            result.error
        );
        assert!(
            result
                .error
                .unwrap_or_default()
                .contains(BASH_DEADLINE_EXCEEDED),
            "red: the cut must carry the typed {BASH_DEADLINE_EXCEEDED} cause"
        );
    }

    /// Gate 3: a descendant that escaped the process group with `setsid` keeps
    /// the pipe write end open past the parent's exit. The non-blocking drain
    /// must still return at the deadline; a blocking read would hang until the
    /// escaped sleeper exited.
    ///
    /// The escaped process is deliberately OUTSIDE this call's process group, so
    /// `reap_owned` cannot and does not kill it — it is only drained. The fixture
    /// therefore records the child's OWN pid and cleans up by that exact pid
    /// (never `pkill -f`, which could match an unrelated process).
    ///
    /// **The fixture is established, not raced.** The outer shell does not exit
    /// until the escaped child has recorded its pid. Otherwise the deadline cut
    /// below can be taken for a reason that is not the one under test: the
    /// harness's own `kill(-pgid)` fires at the deadline, so a fixture that has
    /// not been scheduled yet is killed in the group it was supposed to escape,
    /// no escaped holder ever exists, and the drain cuts on a group that was
    /// still assembling. Establishing the holder first is what makes the
    /// remaining assertions about an escaped descendant at all.
    ///
    /// That precondition spends the deadline, so the deadline must exceed the
    /// measured cost of building the fixture (`sh -lc` → `setsid -f` → `sh -c` →
    /// record) on a loaded box: with 960 busy threads on 32 cores that cost
    /// measured 25 ms–867 ms, median 269 ms over 15 runs, so 3 s leaves more
    /// than 3x the observed worst case. The holder then outlives the deadline by
    /// 10x (`sleep 30` against a 3 s deadline), which keeps the gate
    /// discriminating: a drain that joined on the holder's EOF would return at
    /// ~30 s with `ok=true` and fail both the bound and the `!ok` assertion by
    /// name, while a correct cut returns at ~3 s.
    #[test]
    fn escaped_setsid_pipe_holder_returns_within_the_deadline() {
        let dir = std::env::temp_dir().join(format!("agent-loop-setsid-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let pid_file = dir.join("escaped.pid");
        let _ = std::fs::remove_file(&pid_file);

        // `exec` keeps the recorded `$$` equal to the long-lived sleeper's pid.
        // The wait loop is a shell builtin test against the recorded file, so the
        // parent exits only once the escaped child is up and holding the pipe;
        // the deadline's `kill(-pgid)` bounds the loop if the fixture never
        // starts, so the wait cannot run unbounded.
        let command = format!(
            "setsid -f sh -c 'echo $$ > {}; exec sleep 30' & \
             while [ ! -s {} ]; do sleep 0.05; done; exit 0",
            pid_file.display(),
            pid_file.display()
        );
        let (result, elapsed) = bash(&command, Duration::from_secs(3));

        assert!(
            elapsed < Duration::from_secs(15),
            "an escaped pipe-holder held the drain past the deadline, took {elapsed:?}"
        );
        assert!(
            !result.ok,
            "a pipe held open past the deadline must not report ok"
        );
        assert!(
            result
                .error
                .as_deref()
                .unwrap_or_default()
                .contains(BASH_DEADLINE_EXCEEDED),
            "the cut must carry the typed {BASH_DEADLINE_EXCEEDED} cause; got {:?}",
            result.error
        );

        let escaped_pid = read_recorded_pid(&pid_file);
        // Clean up by the OWNED, recorded pid — never a name/pattern match.
        let _ = Command::new("kill").arg(escaped_pid.to_string()).status();
        let limit = Instant::now() + Duration::from_secs(3);
        while pid_alive(escaped_pid) {
            assert!(
                Instant::now() < limit,
                "escaped child {escaped_pid} must be cleaned up by its recorded pid"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Read the fixture child's OWN recorded pid, waiting for the COMPLETE record.
    /// `echo` writes `pid\n` in one write, so requiring the terminator rejects a
    /// torn read of a bare prefix (`"4"` of `"4321"`), which would otherwise name
    /// the wrong process to clean up — a window the command's own
    /// `while [ ! -s … ]` wait opens, since `-s` is true at the first byte. A
    /// missing pid is a test error, never a pass.
    fn read_recorded_pid(path: &std::path::Path) -> i32 {
        let limit = Instant::now() + Duration::from_secs(3);
        loop {
            if let Ok(text) = std::fs::read_to_string(path) {
                if let Some((pid, rest)) = text.split_once('\n') {
                    if rest.is_empty() {
                        if let Ok(pid) = pid.trim().parse::<i32>() {
                            return pid;
                        }
                    }
                }
            }
            assert!(
                Instant::now() < limit,
                "the escaped child never recorded its pid at {}",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// `kill -0 <pid>` liveness probe. A missing `kill` is a test error, never a
    /// pass.
    fn pid_alive(pid: i32) -> bool {
        Command::new("kill")
            .arg("-0")
            .arg(pid.to_string())
            .status()
            .expect("kill must be installed for this probe")
            .success()
    }

    /// Gate 4: a normal command under a generous deadline still succeeds with
    /// exactly its bounded output.
    #[test]
    fn generous_deadline_still_returns_bounded_output() {
        let (result, elapsed) = bash("printf hi", Duration::from_secs(30));
        assert!(result.ok, "normal command failed: {:?}", result.error);
        assert_eq!(result.data, "hi");
        assert!(
            elapsed < Duration::from_secs(5),
            "a normal command must not wait for the deadline, took {elapsed:?}"
        );
    }

    /// Gate 5: retention is bounded at the read, not by truncating an unbounded
    /// buffer. A fixed, small cap keeps the push count constant, so seeding the
    /// sink's retention to keep everything (the pre-fix `read_to_end` shape)
    /// makes this fail with a 5 MiB retained length.
    #[test]
    fn retention_is_bounded_at_the_read() {
        let mut buf = BoundedBuf::with_cap(64);
        let chunk = vec![b'a'; 1024];
        for _ in 0..5_000 {
            buf.push(&chunk);
        }
        let pushed = 5_000u64 * 1024;
        assert_eq!(buf.retained().len(), 64, "retention must stop at the cap");
        assert_eq!(buf.total(), pushed, "every byte must still be counted");
        assert!(buf.truncated(), "overflow must be reported as truncated");
        assert!(!BoundedBuf::with_cap(64).truncated());
    }

    /// Gate 6: a fast producer pumping far more than the cap is drained to
    /// completion (retention bounded, child not block-held) well inside a
    /// generous deadline.
    #[test]
    fn oversized_output_is_drained_and_reported_bounded() {
        let (result, elapsed) = bash(
            "head -c 2000000 /dev/zero | tr '\\0' a",
            Duration::from_secs(30),
        );
        assert!(result.ok, "oversized producer failed: {:?}", result.error);
        assert!(
            result.data.len() <= 16_000 + 3,
            "reported output must respect the bound (16000 + ellipsis), got {}",
            result.data.len()
        );
        assert!(
            elapsed < Duration::from_secs(10),
            "a bounded drain must not wait for the deadline, took {elapsed:?}"
        );
    }

    /// Gate 7 (THE RED for the EINTR spin): a synthetic `Read` that ALWAYS
    /// returns `Interrupted` must not be retried without bound. The mock panics
    /// once `read` has been called more than `MAX_READ_ATTEMPTS_PER_TICK`; a
    /// byte-only tick bound (the pre-fix `Interrupted => continue` shape, where
    /// an interrupt delivers no bytes and so can never reach the byte cap) calls
    /// `read` forever and trips the panic instead of returning to the outer poll.
    #[cfg(target_os = "linux")]
    struct AlwaysInterrupted {
        calls: usize,
    }

    #[cfg(target_os = "linux")]
    impl Read for AlwaysInterrupted {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            self.calls += 1;
            assert!(
                self.calls <= MAX_READ_ATTEMPTS_PER_TICK,
                "read called {} times; an always-Interrupted stream must return \
                 to the poll after at most {MAX_READ_ATTEMPTS_PER_TICK} attempts",
                self.calls
            );
            Err(std::io::Error::new(
                ErrorKind::Interrupted,
                "synthetic EINTR",
            ))
        }
    }

    /// Gate 7: `Interrupted` is retried but the tick is FINITE, returns `Ok(0)`
    /// (no bytes, not EOF), and the attempt count is exactly the bound.
    #[cfg(target_os = "linux")]
    #[test]
    fn interrupted_reads_are_bounded_and_return_to_the_poll() {
        let mut reader = AlwaysInterrupted { calls: 0 };
        let mut buf = BoundedBuf::with_cap(64);
        let mut chunk = [0u8; READ_CHUNK];
        let mut eof = false;

        let n = drain_tick(&mut reader, &mut buf, &mut chunk, &mut eof)
            .expect("a retryable Interrupted must not surface as an error");

        assert_eq!(n, 0, "an always-Interrupted stream delivers no bytes");
        assert!(!eof, "Interrupted is a retry, not EOF");
        assert_eq!(
            reader.calls, MAX_READ_ATTEMPTS_PER_TICK,
            "the tick must stop at (not past) the attempt bound"
        );
    }

    /// Gate 8: a genuine `Other` error stays DISTINCT — returned to the caller,
    /// neither retried like `Interrupted` nor swallowed as `WouldBlock`/EOF.
    #[cfg(target_os = "linux")]
    struct OtherError;

    #[cfg(target_os = "linux")]
    impl Read for OtherError {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("synthetic hard error"))
        }
    }

    /// Gate 8: `Other` is surfaced verbatim with its kind intact.
    #[cfg(target_os = "linux")]
    #[test]
    fn other_read_error_is_distinct_not_retried_or_eof() {
        let mut reader = OtherError;
        let mut buf = BoundedBuf::with_cap(64);
        let mut chunk = [0u8; READ_CHUNK];
        let mut eof = false;

        let err = drain_tick(&mut reader, &mut buf, &mut chunk, &mut eof)
            .expect_err("a genuine read error must be reported, never retried");
        assert_eq!(err.kind(), ErrorKind::Other, "the kind must survive intact");
        assert!(!eof, "a hard error is not EOF");
    }

    /// Gate 9: an invalid fd makes `set_nonblocking` fail, so the caller can
    /// REFUSE instead of proceeding to a blocking read the deadline cannot cut.
    #[cfg(target_os = "linux")]
    struct NegativeFd;

    #[cfg(target_os = "linux")]
    impl std::os::unix::io::AsRawFd for NegativeFd {
        fn as_raw_fd(&self) -> std::os::unix::io::RawFd {
            -1
        }
    }

    /// Gate 9: `fcntl` on fd `-1` carries an OS error rather than an `Ok`.
    #[cfg(target_os = "linux")]
    #[test]
    fn invalid_fd_is_refused_by_set_nonblocking() {
        let err = set_nonblocking(&NegativeFd).expect_err("fcntl(-1, F_GETFL) must fail");
        assert!(
            err.raw_os_error().is_some(),
            "the refusal must carry the OS errno, got {err:?}"
        );
    }

    /// Gate 10: the surrounding taxonomy is unchanged — `WouldBlock` ends the
    /// tick without EOF or an error, and `Ok(0)` is EOF.
    #[cfg(target_os = "linux")]
    struct WouldBlockThenEof {
        calls: usize,
    }

    #[cfg(target_os = "linux")]
    impl Read for WouldBlockThenEof {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            self.calls += 1;
            if self.calls == 1 {
                Err(std::io::Error::new(ErrorKind::WouldBlock, "no data yet"))
            } else {
                Ok(0)
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wouldblock_ends_the_tick_and_eof_is_reported() {
        let mut reader = WouldBlockThenEof { calls: 0 };
        let mut buf = BoundedBuf::with_cap(64);
        let mut chunk = [0u8; READ_CHUNK];
        let mut eof = false;

        let n = drain_tick(&mut reader, &mut buf, &mut chunk, &mut eof)
            .expect("WouldBlock must end the tick cleanly");
        assert_eq!(n, 0, "WouldBlock delivers no bytes");
        assert!(!eof, "WouldBlock is not EOF");
        assert_eq!(
            reader.calls, 1,
            "WouldBlock must end the tick on first sight"
        );

        let mut eof = false;
        let n = drain_tick(&mut reader, &mut buf, &mut chunk, &mut eof)
            .expect("a later Ok(0) must be EOF, not an error");
        assert_eq!(n, 0);
        assert!(eof, "Ok(0) must set EOF");
    }
}
