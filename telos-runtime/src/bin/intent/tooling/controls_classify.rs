//! Test accounting and stage classification for the control runner.
//!
//! Split out of `controls.rs` so each file stays under the project line cap.
//! The policy lives here: zero executed tests are refused before any non-zero
//! exit is considered, and a mutation is red only when the acceptance command
//! named the expected test or diagnostic, that signal was observed, AND the
//! process ended with a nonzero *normal* exit. A named diagnostic on a zero exit
//! is a warning that never rejected the defect; a missing exit status is an
//! infrastructure fault. Neither can be red or certify a control.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use super::Stage;

/// Bytes of a stage's combined log kept for classification.
const MAX_OUTPUT_BYTES: usize = 64 * 1024;
/// Hard ceiling on how many bytes of a single capture file are read back into
/// memory. Reads seek to the tail so the final cargo summary is preserved.
pub const MAX_READ_BYTES: usize = 1024 * 1024;

/// Read the tail of both capture files, never loading more than
/// [`MAX_READ_BYTES`] from either. Seeking to the end preserves cargo's final
/// `test result` summary while bounding memory regardless of how much a stage
/// printed.
pub fn read_logs(out_path: &Path, err_path: &Path) -> String {
    let mut output = String::new();
    for path in [out_path, err_path] {
        let mut file = match fs::File::open(path) {
            Ok(file) => file,
            Err(_) => continue,
        };
        let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        if len > MAX_READ_BYTES as u64 {
            let back = MAX_READ_BYTES as i64;
            if file.seek(SeekFrom::End(-back)).is_err() {
                continue;
            }
        }
        let mut buffer = Vec::new();
        if file
            .take(MAX_READ_BYTES as u64)
            .read_to_end(&mut buffer)
            .is_err()
        {
            continue;
        }
        output.push_str(&String::from_utf8_lossy(&buffer));
        if !output.ends_with('\n') {
            output.push('\n');
        }
    }
    output
}

pub fn tail(output: &str) -> String {
    if output.len() <= MAX_OUTPUT_BYTES {
        return output.to_owned();
    }
    let mut start = output.len() - MAX_OUTPUT_BYTES;
    while start < output.len() && !output.is_char_boundary(start) {
        start += 1;
    }
    output[start..].to_owned()
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TestCounts {
    pub running: usize,
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub measured: usize,
    pub filtered_out: usize,
}

impl TestCounts {
    #[must_use]
    pub fn executed(&self) -> usize {
        self.passed + self.failed
    }
}

fn parse_number_before(part: &str, suffix: &str) -> Option<usize> {
    let head = part.strip_suffix(suffix)?;
    head.split_whitespace().next_back()?.parse::<usize>().ok()
}

/// Parse cargo's real test accounting from captured output.
pub fn parse_test_counts(output: &str) -> TestCounts {
    let mut counts = TestCounts::default();
    for line in output.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("running ") {
            let rest = rest.trim();
            let number = rest
                .strip_suffix(" tests")
                .or_else(|| rest.strip_suffix(" test"));
            if let Some(number) = number.and_then(|value| value.parse::<usize>().ok()) {
                counts.running += number;
            }
        }
        if let Some(index) = line.find("test result:") {
            for part in line[index..].split(';') {
                let part = part.trim();
                if let Some(number) = parse_number_before(part, " passed") {
                    counts.passed += number;
                } else if let Some(number) = parse_number_before(part, " failed") {
                    counts.failed += number;
                } else if let Some(number) = parse_number_before(part, " ignored") {
                    counts.ignored += number;
                } else if let Some(number) = parse_number_before(part, " measured") {
                    counts.measured += number;
                } else if let Some(number) = parse_number_before(part, " filtered out")
                    .or_else(|| parse_number_before(part, " filtered"))
                {
                    counts.filtered_out += number;
                }
            }
        }
    }
    counts
}

/// Is the acceptance command's named signal (`expect_output` diagnostic and/or
/// an explicitly named test failing) present in the captured output?
fn named_failure_observed(
    expect_output: Option<&str>,
    expected_test: Option<&str>,
    output: &str,
) -> bool {
    if expect_output.is_some_and(|marker| output.contains(marker)) {
        return true;
    }
    let Some(test) = expected_test else {
        return false;
    };
    output.lines().any(|line| {
        let line = line.trim_end();
        line.contains("FAILED")
            && line
                .strip_prefix("test ")
                .is_some_and(|rest| rest.contains(test))
    })
}

/// The first line of `output` containing `marker`, trimmed and length-capped, so
/// the attribution recorded in a stage detail is auditable and bounded.
fn matched_span(output: &str, marker: &str) -> Option<String> {
    let line = output.lines().find(|line| line.contains(marker))?.trim();
    let mut end = line.len().min(240);
    while end < line.len() && !line.is_char_boundary(end) {
        end += 1;
    }
    Some(line[..end].to_owned())
}

/// Static-checker / arbitrary-command path.
///
/// A mutation stage is `Red` only when the checker actually REJECTED the seeded
/// defect: a nonzero *normal* process exit AND the named expected diagnostic in
/// the stage's (bounded) captured output. A checker that prints the diagnostic
/// but exits 0 has detected without rejecting — a warning cannot attribute the
/// mutation and is `Inconclusive`. A stage with no normal exit status (killed by
/// signal, exec failure or another infrastructure fault) is `Refused`. A nonzero
/// exit without the named diagnostic is an unrelated or configuration failure
/// and is refused.
fn classify_external(
    exit_code: Option<i32>,
    output: &str,
    expect_output: Option<&str>,
    expect_red: bool,
) -> (Stage, String, usize) {
    let observed = expect_output
        .filter(|marker| !marker.is_empty())
        .and_then(|marker| matched_span(output, marker));
    if expect_red {
        // No normal exit status: signal, exec failure or infrastructure fault.
        // Never mutation evidence, whatever the output says.
        let Some(code) = exit_code else {
            return (
                Stage::Refused,
                "checker ended without a normal exit status (signal or infrastructure fault); \
                 not mutation evidence"
                    .to_owned(),
                0,
            );
        };
        if code == 0 {
            return if let Some(span) = observed {
                (
                    Stage::Inconclusive,
                    format!(
                        "checker printed the named diagnostic but exited 0; a warning that never \
                         rejects cannot attribute the mutation: {span}"
                    ),
                    0,
                )
            } else {
                (
                    Stage::Inconclusive,
                    "checker exited 0 without the named diagnostic; the mutation cannot be \
                     attributed"
                        .to_owned(),
                    0,
                )
            };
        }
        if let Some(span) = observed {
            return (
                Stage::Red,
                format!(
                    "seeded mutation rejected (exit {code}; named diagnostic observed in mutation \
                     output: {span})"
                ),
                0,
            );
        }
        let named = expect_output.unwrap_or("(none declared)");
        return (
            Stage::Refused,
            format!(
                "nonzero exit {exit_code:?} without the named diagnostic `{named}`; \
                 unrelated or configuration failure"
            ),
            0,
        );
    }
    // Pristine tree: a clean normal exit with no named diagnostic is green.
    let Some(code) = exit_code else {
        return (
            Stage::Refused,
            "checker ended without a normal exit status (signal or infrastructure fault) on a \
             pristine tree"
                .to_owned(),
            0,
        );
    };
    if code == 0 && observed.is_none() {
        return (Stage::Green, "exit 0 as required".to_owned(), 0);
    }
    if let Some(span) = observed {
        return (
            Stage::Red,
            format!("unexpected named diagnostic on a pristine tree: {span}"),
            0,
        );
    }
    (
        Stage::Red,
        format!("unexpected exit {exit_code:?} on a pristine tree"),
        0,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn classify(
    program: &str,
    budget: Duration,
    timed_out: bool,
    exit_code: Option<i32>,
    output: &str,
    expect_output: Option<&str>,
    expected_test: Option<&str>,
    expect_red: bool,
) -> (Stage, String, usize) {
    if timed_out {
        return (
            Stage::Inconclusive,
            format!("command exceeded its {}s budget", budget.as_secs_f64()),
            0,
        );
    }
    if program != "cargo" {
        return classify_external(exit_code, output, expect_output, expect_red);
    }
    let counts = parse_test_counts(output);
    let executed = counts.executed();
    // A zero-executed-test invocation is never evidence, whatever its exit code.
    let zero_tests = executed == 0;
    let named_failure = named_failure_observed(expect_output, expected_test, output);
    let marker_present = expect_output.is_some_and(|marker| output.contains(marker));
    if expect_red {
        // This refusal MUST precede the named-failure and exit-code tests: a
        // cargo run that executed nothing cannot be mutation evidence even when
        // its output carries the expected diagnostic.
        if zero_tests {
            return (
                Stage::Refused,
                "cargo reported zero tests; a zero-test run cannot be a red".to_owned(),
                0,
            );
        }
        // A red requires a nonzero *normal* exit AND the named signal. Cargo
        // output carrying a named failure while exiting 0 is a diagnostic that
        // never rejected the mutation, and a missing exit status is an
        // infrastructure fault; neither may be credited red.
        match exit_code {
            Some(0) => {
                return (
                    if named_failure {
                        Stage::Inconclusive
                    } else {
                        Stage::Green
                    },
                    if named_failure {
                        "cargo exited 0 while reporting the named expected failure; a warning \
                         that never rejects cannot be a red"
                            .to_owned()
                    } else {
                        "acceptance command did not observe the named expected failure".to_owned()
                    },
                    executed,
                );
            }
            None => {
                return (
                    Stage::Refused,
                    "cargo ended without a normal exit status (signal or infrastructure fault); \
                     not a red"
                        .to_owned(),
                    executed,
                );
            }
            Some(_) => {}
        }
        // Red only when the acceptance command NAMED the expected test or
        // diagnostic and that named signal is observed alongside the nonzero
        // exit. A non-zero exit on its own may be an unrelated compiler or
        // build failure.
        if named_failure {
            return (
                Stage::Red,
                "seeded mutation detected (nonzero exit and named expected failure observed)"
                    .to_owned(),
                executed,
            );
        }
        return (
            Stage::Refused,
            format!(
                "nonzero exit {exit_code:?} without the named expected test/diagnostic; \
                 unrelated or build failure"
            ),
            executed,
        );
    }
    // Pristine tree: refuse a zero-test cargo run before treating the exit code
    // as a pass, and call an unexpected failure red rather than certifying it.
    if zero_tests {
        return (
            Stage::Refused,
            "cargo reported zero tests; refusing to call it a baseline pass".to_owned(),
            0,
        );
    }
    if exit_code == Some(0) && !marker_present {
        return (Stage::Green, "exit 0 as required".to_owned(), executed);
    }
    (
        Stage::Red,
        if marker_present {
            "unexpected output marker on a pristine tree".to_owned()
        } else {
            format!("unexpected exit {exit_code:?} on a pristine tree")
        },
        executed,
    )
}
