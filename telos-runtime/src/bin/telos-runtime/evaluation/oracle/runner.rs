//! Per-case process runner: the candidate worker, the trusted evaluator,
//! the framed relay between them, and the bounded pipe helpers `run_case` owns.
//! Split from `oracle.rs` for the 1200-line per-file cap (`telos-runtime check`, `budget`);
//! the split relocates lines and adds no behaviour.

use std::io::{self, ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::{
    oracle_rpc, CaseFault, CheckFailure, Expected, OracleCase, ProcessEnd, Stage, WorkerLoss,
    ANY_EXCEPTION_ARG, PYTHON,
};
#[cfg(test)]
use super::{TEST_EVALUATOR_SCRIPT, TEST_WORKER_COMMAND};

pub(super) fn run_case(
    work: &Path,
    task: &str,
    case: OracleCase,
    budget: Duration,
    max_output: usize,
) -> Result<(), CaseFault> {
    const MAX_FRAME: usize = 16 * 1024 * 1024;
    let case_started = Instant::now();
    // The graded source is bound read-only: the candidate runs in the same
    // writable scratch and temp mounts, but cannot rewrite the bytes it is
    // being graded against between cases.
    #[cfg(test)]
    let worker_override = TEST_WORKER_COMMAND.with(|slot| *slot.borrow());
    #[cfg(not(test))]
    let worker_override: Option<(&str, &[&str])> = None;
    let mut worker = match worker_override {
        Some((program, args)) => {
            let mut command = Command::new(program);
            command.args(args).current_dir(work);
            command
        }
        None => telos_agent::tools::sandbox::grading_command(
            work,
            PYTHON,
            // The TRUSTED RELAY: it owns the framing and spawns the untrusted
            // `SOLUTION_HOST` with `close_fds=True` and private pipes, so the
            // candidate holds no descriptor of this channel.
            &[
                "-I",
                "-u",
                "-c",
                oracle_rpc::candidate_worker_script(),
                task,
            ],
        )
        .map_err(|e| CaseFault::Grader(CheckFailure::Spawn(e)))?,
    };
    worker
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        worker.process_group(0);
    }
    let mut worker = worker
        .spawn()
        .map_err(|e| CaseFault::Grader(CheckFailure::Spawn(e.to_string())))?;

    #[cfg(test)]
    let evaluator_script =
        TEST_EVALUATOR_SCRIPT.with(|slot| slot.borrow().unwrap_or(oracle_rpc::EVALUATOR));
    #[cfg(not(test))]
    let evaluator_script = oracle_rpc::EVALUATOR;

    let mut evaluator = Command::new(PYTHON);
    evaluator
        .args([
            "-I",
            "-u",
            "-c",
            evaluator_script,
            task,
            case.expression(),
            expected_arg(case.expected),
        ])
        .current_dir("/")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        evaluator.process_group(0);
    }
    let mut evaluator = match evaluator.spawn() {
        Ok(child) => child,
        Err(error) => {
            kill_group(&worker);
            let _ = worker.kill();
            let _ = worker.wait();
            return Err(CaseFault::Grader(CheckFailure::Spawn(error.to_string())));
        }
    };

    let outcome = (|| {
        let mut worker_in = worker.stdin.take().expect("worker stdin is piped");
        let mut worker_out = worker.stdout.take().expect("worker stdout is piped");
        let mut worker_err = worker.stderr.take().expect("worker stderr is piped");
        let mut evaluator_in = evaluator.stdin.take().expect("evaluator stdin is piped");
        let mut evaluator_out = evaluator.stdout.take().expect("evaluator stdout is piped");
        let mut evaluator_err = evaluator.stderr.take().expect("evaluator stderr is piped");
        #[cfg(unix)]
        {
            set_nonblocking(&worker_in)
                .and_then(|()| set_nonblocking(&worker_out))
                .and_then(|()| set_nonblocking(&worker_err))
                .and_then(|()| set_nonblocking(&evaluator_in))
                .and_then(|()| set_nonblocking(&evaluator_out))
                .and_then(|()| set_nonblocking(&evaluator_err))
                .map_err(|e| CaseFault::Grader(CheckFailure::Spawn(e.to_string())))?;
        }

        let mut worker_out_buf = Vec::new();
        let mut evaluator_out_buf = Vec::new();
        let mut worker_err_capture = BoundedOutput::default();
        let mut evaluator_err_capture = BoundedOutput::default();
        let mut worker_out_closed = false;
        let mut evaluator_out_closed = false;
        let mut worker_err_closed = false;
        let mut evaluator_err_closed = false;
        let mut worker_ready = false;
        // Lifecycle stage of the WORKER pipeline, advanced only by frames the
        // trusted relay emitted. It names how far the pipeline actually got, so
        // a later loss is attributable to a phase and not to the candidate.
        let mut stage = Stage::PreBootstrap;
        let mut inflight: Option<u64> = None;
        let mut to_worker = Vec::new();
        let mut to_evaluator = Vec::new();
        let mut grade = None;
        let start = case_started;
        let mut worker_status = None;
        let mut evaluator_status = None;
        let mut worker_output_len = 0usize;
        let mut worker_gone_checks = 0u32;

        loop {
            if start.elapsed() >= budget {
                return Err(CaseFault::Candidate(CheckFailure::Timeout));
            }
            let mut truncated = false;
            read_buffered(
                &mut worker_out,
                &mut worker_out_buf,
                &mut worker_out_closed,
                max_output,
                Some(&mut worker_output_len),
                &mut truncated,
            );
            read_buffered(
                &mut evaluator_out,
                &mut evaluator_out_buf,
                &mut evaluator_out_closed,
                MAX_FRAME,
                None,
                &mut truncated,
            );
            read_capture(
                &mut worker_err,
                &mut worker_err_capture,
                &mut worker_err_closed,
                max_output,
                &mut worker_output_len,
                &mut truncated,
            );
            read_capture(
                &mut evaluator_err,
                &mut evaluator_err_capture,
                &mut evaluator_err_closed,
                max_output,
                &mut worker_output_len,
                &mut truncated,
            );
            if truncated || worker_output_len > max_output {
                return Err(CaseFault::Candidate(CheckFailure::OutputLimit));
            }

            while let Some(line) = take_line(&mut worker_out_buf) {
                let value: serde_json::Value = serde_json::from_slice(&line)
                    .map_err(|_| CaseFault::Candidate(CheckFailure::MissingProtocol))?;
                if !worker_ready {
                    let kind = value.get("type").and_then(|v| v.as_str());
                    if kind == Some("bootstrapped") && value.as_object().map(|o| o.len()) == Some(1)
                    {
                        // A READINESS/LIFECYCLE event, never a terminal candidate
                        // result: the relay reached its own code after namespace
                        // entry, before importing any candidate byte.
                        stage = Stage::Sandbox;
                    } else if kind == Some("ready") && value.as_object().map(|o| o.len()) == Some(1)
                    {
                        // The leaf entered the namespace and imported the
                        // candidate; its execution is now in flight.
                        worker_ready = true;
                        stage = Stage::Execute;
                    } else if kind == Some("startup_error") {
                        // The candidate worker ran and refused its own import:
                        // an OBSERVED candidate failure (import/syntax error).
                        return Err(CaseFault::Candidate(CheckFailure::NonZeroExit));
                    } else {
                        // The embedded worker is trusted code; an unexpected
                        // first frame is an instrument fault, not a verdict.
                        return Err(CaseFault::Grader(CheckFailure::MissingProtocol));
                    }
                } else {
                    // Ring-0 admission (crates/intent-cli/src/evaluation/frame_admission.rs,
                    // docs/TRUST.md #16): a frame is admitted only as the
                    // authenticated response to the outstanding request. The
                    // id/outstanding policy is the proved-able pure core; the
                    // Ring-2 authentication tag is an encoding boundary wired
                    // when the nonce ring lands (currently `true`).
                    let frame_id = value.get("id").and_then(|v| v.as_u64());
                    let verdict = match frame_id {
                        Some(id) => super::super::frame_admission::admit_frame(inflight, id, true),
                        None => super::super::frame_admission::FrameVerdict::StaleId,
                    };
                    if verdict != super::super::frame_admission::FrameVerdict::Admitted {
                        return Err(CaseFault::Candidate(CheckFailure::MissingProtocol));
                    }
                    let valid = value.get("jsonrpc").and_then(|v| v.as_str()) == Some("2.0")
                        && value.as_object().is_some_and(|o| {
                            (o.len() == 3 && o.contains_key("result"))
                                || (o.len() == 3
                                    && o.get("error")
                                        .and_then(serde_json::Value::as_object)
                                        .is_some_and(|error| {
                                            error.len() == 2
                                                && error
                                                    .get("code")
                                                    .and_then(serde_json::Value::as_i64)
                                                    .is_some()
                                                && error
                                                    .get("message")
                                                    .and_then(serde_json::Value::as_str)
                                                    .is_some()
                                        }))
                        });
                    if !valid {
                        return Err(CaseFault::Candidate(CheckFailure::MissingProtocol));
                    }
                    to_evaluator.extend_from_slice(&line);
                    to_evaluator.push(b'\n');
                    inflight = None;
                }
            }

            while let Some(line) = take_line(&mut evaluator_out_buf) {
                let value: serde_json::Value = serde_json::from_slice(&line)
                    .map_err(|_| CaseFault::Grader(CheckFailure::MissingProtocol))?;
                match value.get("method").and_then(|v| v.as_str()) {
                    Some("invoke") if grade.is_none() && inflight.is_none() => {
                        let object = value
                            .as_object()
                            .ok_or(CaseFault::Grader(CheckFailure::MissingProtocol))?;
                        let params = object
                            .get("params")
                            .and_then(serde_json::Value::as_object)
                            .ok_or(CaseFault::Grader(CheckFailure::MissingProtocol))?;
                        if object.len() != 4
                            || value.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0")
                            || params.len() != 4
                            || !params.get("args").is_some_and(serde_json::Value::is_array)
                            || !(params.get("path").is_some_and(serde_json::Value::is_null)
                                || params.get("path").is_some_and(serde_json::Value::is_array))
                            || !(params.get("object").is_some_and(serde_json::Value::is_null)
                                || params.get("object").is_some_and(serde_json::Value::is_u64))
                            || !(params.get("member").is_some_and(serde_json::Value::is_null)
                                || params
                                    .get("member")
                                    .is_some_and(serde_json::Value::is_string))
                        {
                            return Err(CaseFault::Grader(CheckFailure::MissingProtocol));
                        }
                        let id = object
                            .get("id")
                            .and_then(|v| v.as_u64())
                            .ok_or(CaseFault::Grader(CheckFailure::MissingProtocol))?;
                        if id == 0 {
                            return Err(CaseFault::Grader(CheckFailure::MissingProtocol));
                        }
                        to_worker.extend_from_slice(&line);
                        to_worker.push(b'\n');
                        inflight = Some(id);
                    }
                    Some("grade") if inflight.is_none() && grade.is_none() => {
                        let object = value
                            .as_object()
                            .ok_or(CaseFault::Grader(CheckFailure::MissingProtocol))?;
                        if object.len() != 2 {
                            return Err(CaseFault::Grader(CheckFailure::MissingProtocol));
                        }
                        grade = Some(
                            object
                                .get("passed")
                                .and_then(|v| v.as_bool())
                                .ok_or(CaseFault::Grader(CheckFailure::MissingProtocol))?,
                        );
                    }
                    _ => return Err(CaseFault::Grader(CheckFailure::MissingProtocol)),
                }
            }

            // A broken pipe to the worker is the WORKER's channel closing, not a
            // verdict about the submission: the trusted pipeline died, and this
            // process never established that the candidate failed. Retain it as
            // worker loss with the stage reached so far.
            write_available(&mut worker_in, &mut to_worker).map_err(|_| {
                CaseFault::Grader(worker_lost(
                    "relay",
                    stage,
                    "broken_pipe",
                    worker_status,
                    &worker_err_capture,
                ))
            })?;
            write_available(&mut evaluator_in, &mut to_evaluator)
                .map_err(|_| CaseFault::Grader(CheckFailure::NonZeroExit))?;

            if worker_status.is_none() {
                worker_status = worker.try_wait().ok().flatten();
            }
            if evaluator_status.is_none() {
                evaluator_status = evaluator.try_wait().ok().flatten();
            }
            if worker_status.is_some() && (inflight.is_some() || !worker_ready) {
                if stage != Stage::PreBootstrap {
                    // The worker reached its own code (a sandbox/readiness frame
                    // was observed) and then died. Whether that is the
                    // CANDIDATE failing or the HOST losing the pipeline is NOT
                    // decided by the bootstrap frame: under load the sandbox
                    // teardown, the relay's exit and the leaf's exit race the
                    // harness's own kill, and `bwrap` folds a signal into
                    // `128+signal`.
                    //
                    // The discriminator is the TRUSTED relay's own terminal
                    // disposition, not the frame history. `LEAF_PROTOCOL_FAULT`
                    // (3) is the relay reporting that the leaf broke its
                    // protocol — an empty `ready`, a missing frame — which the
                    // trusted supervisor observed while the channel was healthy,
                    // so it is a candidate-attributable execution failure. Every
                    // other terminal (a signal, a folded `128+n`, success, or an
                    // unobserved status) is worker loss whose cause this path
                    // cannot establish.
                    return match relay_disposition(worker_status) {
                        RelayDisposition::CandidateProtocolFault => {
                            Err(CaseFault::Candidate(CheckFailure::NonZeroExit))
                        }
                        RelayDisposition::WorkerLoss => Err(CaseFault::Grader(worker_lost(
                            "relay",
                            stage,
                            "post_bootstrap_death",
                            worker_status,
                            &worker_err_capture,
                        ))),
                    };
                }
                // No bootstrap frame: the host refused the namespace before the
                // worker reached its own code. A bootstrap or startup frame may
                // still be in flight, so drain one more iteration before
                // attributing the silent exit to host sandbox refusal.
                if worker_out_closed || worker_gone_checks >= 1 {
                    return Err(CaseFault::Grader(CheckFailure::SandboxRefused));
                }
                worker_gone_checks += 1;
            }
            if let Some(status) = evaluator_status {
                if !status.success() || grade.is_none() || inflight.is_some() {
                    return Err(CaseFault::Grader(CheckFailure::NonZeroExit));
                }
                if !to_worker.is_empty() || !to_evaluator.is_empty() {
                    return Err(CaseFault::Grader(CheckFailure::MissingProtocol));
                }
                drop(worker_in);
                // END-OF-CASE DRAIN. The trusted evaluator has already exited 0
                // and framed its verdict, the pipes are drained and nothing is
                // in flight (all checked above). From here on the worker is
                // TORN DOWN, not judged.
                let stop_wait = Instant::now() + Duration::from_millis(100);
                // Did the worker exit on its own, or did the harness have to kill
                // it? This distinction is the whole of shape (b) and it is NOT a
                // retuned constant: it is a fact about who sent the signal.
                let mut killed_by_harness = false;
                let final_worker_success = loop {
                    if let Some(status) = worker.try_wait().ok().flatten() {
                        break status.success();
                    }
                    if Instant::now() >= stop_wait {
                        // The HARNESS'S OWN grace kill. This status is the
                        // harness reading back its own SIGKILL, so it is evidence
                        // of nothing about the submission — it is exactly the
                        // misattribution this shape removes.
                        killed_by_harness = true;
                        kill_group(&worker);
                        let _ = worker.kill();
                        let _ = worker.wait();
                        break false;
                    }
                    threadless_pause();
                };
                kill_group(&worker);
                // The trusted evaluator's certified verdict is the case verdict,
                // and it survives the harness's own teardown kill: under load the
                // sandbox teardown routinely exceeds the grace, and reading that
                // kill back as `Candidate(NonZeroExit)` turned correct candidates
                // into failures.
                //
                // It does NOT survive a worker that exited on its own with a
                // nonzero status. A candidate that dies after the evaluator has
                // graded it — the MAX-PAYLOAD-FORGE control does exactly this —
                // is a real candidate failure. Only the harness's own kill is
                // exempted; a self-declared death still counts against the
                // candidate.
                return if grade == Some(true) && (final_worker_success || killed_by_harness) {
                    Ok(())
                } else {
                    Err(CaseFault::Candidate(CheckFailure::NonZeroExit))
                };
            }
            if evaluator_out_closed && grade.is_none() {
                return Err(CaseFault::Grader(CheckFailure::MissingProtocol));
            }
            threadless_pause();
        }
    })();

    kill_group(&worker);
    kill_group(&evaluator);
    let _ = worker.kill();
    let _ = evaluator.kill();
    let _ = worker.wait();
    let _ = evaluator.wait();
    outcome
}

/// Bound on retained stderr for a lost process. A worker loss is reported with
/// the diagnostics that accompanied it, but the evidence is bounded so a noisy
/// dying process cannot grow the trial's memory without limit.
const WORKER_LOSS_STDERR_BYTES: usize = 8192;

/// The trusted relay's own terminal disposition, read from its exit status.
/// This — not the frame history and not the shape of the death — is what makes
/// a post-bootstrap death attributable to the candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RelayDisposition {
    /// The relay reported that the leaf broke its protocol: a forged or
    /// malformed payload, or a leaf that never produced its readiness frame.
    /// The relay holds the only channel to the leaf, so it observed this itself
    /// while the channel was healthy: candidate-attributable.
    CandidateProtocolFault,
    /// Any other terminal — a signal, a `bwrap`-folded `128+n`, success, or an
    /// unobserved status. The cause is not established here, so it stays
    /// infrastructure/unknown rather than becoming a candidate verdict.
    WorkerLoss,
}

/// The relay's exit code for a leaf protocol fault (`LEAF_PROTOCOL_FAULT` in
/// `oracle_rpc.rs`). Pinned here because it is the trusted supervisor's own
/// disposition and the attribution hinge.
const RELAY_LEAF_PROTOCOL_FAULT: i32 = 3;

fn relay_disposition(status: Option<std::process::ExitStatus>) -> RelayDisposition {
    match status.and_then(|status| status.code()) {
        Some(code) if code == RELAY_LEAF_PROTOCOL_FAULT => RelayDisposition::CandidateProtocolFault,
        _ => RelayDisposition::WorkerLoss,
    }
}

/// Build the retained worker-loss record for a process lost at `stage`, detected
/// via `path`. The exit/signal and bounded stderr are the evidence; the cause
/// itself is deliberately NOT concluded here — a loss whose cause the trusted
/// process path cannot establish stays infrastructure/unknown rather than
/// becoming a candidate verdict.
fn worker_lost(
    process: &'static str,
    stage: Stage,
    path: &'static str,
    status: Option<std::process::ExitStatus>,
    stderr: &BoundedOutput,
) -> CheckFailure {
    // `bwrap` folds a signal into `128+signal`, so a signal-shaped exit code
    // names the termination without claiming candidate causation from it.
    #[cfg(unix)]
    let signal_of =
        |status: &std::process::ExitStatus| std::os::unix::process::ExitStatusExt::signal(status);
    #[cfg(not(unix))]
    let signal_of = |_status: &std::process::ExitStatus| None;
    let end = match status {
        Some(status) => match (status.code(), signal_of(&status)) {
            (Some(code), _) => ProcessEnd::Exit(code),
            (None, Some(signal)) => ProcessEnd::Signal(signal),
            (None, None) => ProcessEnd::Unknown,
        },
        None => ProcessEnd::Unknown,
    };
    let kept = stderr.bytes.len().min(WORKER_LOSS_STDERR_BYTES);
    CheckFailure::WorkerLost(Box::new(WorkerLoss {
        process,
        stage,
        path,
        end,
        stderr: String::from_utf8_lossy(&stderr.bytes[..kept]).into_owned(),
        stderr_truncated: stderr.bytes.len() > WORKER_LOSS_STDERR_BYTES,
    }))
}

fn take_line(buffer: &mut Vec<u8>) -> Option<Vec<u8>> {
    let index = buffer.iter().position(|byte| *byte == b'\n')?;
    Some(buffer.drain(..=index).take(index).collect())
}

fn read_buffered(
    reader: &mut impl Read,
    buffer: &mut Vec<u8>,
    closed: &mut bool,
    limit: usize,
    mut total_output: Option<&mut usize>,
    truncated: &mut bool,
) {
    let mut bytes = [0_u8; 8192];
    loop {
        match reader.read(&mut bytes) {
            Ok(0) => {
                *closed = true;
                return;
            }
            Ok(n) => {
                if let Some(total) = total_output.as_deref_mut() {
                    *total = total.saturating_add(n);
                    if *total > limit {
                        *truncated = true;
                    }
                }
                if buffer.len().saturating_add(n) > limit {
                    *truncated = true;
                    return;
                }
                buffer.extend_from_slice(&bytes[..n]);
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => return,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => {
                *closed = true;
                return;
            }
        }
    }
}

fn read_capture(
    reader: &mut impl Read,
    capture: &mut BoundedOutput,
    closed: &mut bool,
    limit: usize,
    total: &mut usize,
    truncated: &mut bool,
) {
    let mut bytes = [0_u8; 4096];
    loop {
        match reader.read(&mut bytes) {
            Ok(0) => {
                *closed = true;
                return;
            }
            Ok(n) => {
                *total = total.saturating_add(n);
                let room = limit.saturating_sub(capture.bytes.len());
                let keep = room.min(n);
                capture.bytes.extend_from_slice(&bytes[..keep]);
                if keep != n {
                    *truncated = true;
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => return,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => {
                *closed = true;
                return;
            }
        }
    }
}

fn write_available(writer: &mut impl Write, buffer: &mut Vec<u8>) -> io::Result<()> {
    while !buffer.is_empty() {
        match writer.write(buffer) {
            Ok(0) => return Err(io::Error::new(ErrorKind::WriteZero, "oracle pipe closed")),
            Ok(n) => {
                buffer.drain(..n);
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn expected_arg(expected: Expected) -> &'static str {
    match expected {
        Expected::True => "TRUE",
        Expected::Raises(class) => class,
        Expected::RaisesAnyException => ANY_EXCEPTION_ARG,
    }
}

#[derive(Default)]
struct BoundedOutput {
    bytes: Vec<u8>,
}

#[cfg(unix)]
fn set_nonblocking(file: &impl AsRawFd) -> io::Result<()> {
    unsafe extern "C" {
        fn fcntl(fd: i32, command: i32, ...) -> i32;
    }
    const F_SETFL: i32 = 4;
    #[cfg(target_os = "linux")]
    const O_NONBLOCK: i32 = 0x800;
    #[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd"))]
    const O_NONBLOCK: i32 = 0x4;
    let result = unsafe { fcntl(file.as_raw_fd(), F_SETFL, O_NONBLOCK) };
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn threadless_pause() {
    std::thread::sleep(Duration::from_millis(2));
}

#[cfg(unix)]
fn kill_group(child: &Child) {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    const SIGKILL: i32 = 9;
    let _ = unsafe { kill(-(child.id() as i32), SIGKILL) };
}

#[cfg(not(unix))]
fn kill_group(child: &Child) {
    let _ = child.kill();
}
