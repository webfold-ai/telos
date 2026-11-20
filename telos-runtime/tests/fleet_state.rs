//! `INTENT-SUP-W1-T2` (`docs/SWARM.md` §8) — the state file: read, write,
//! atomic rename, the absolute-path check and the `[[task]]` schema.
//!
//! Gate: `cargo test -p telos-runtime --test fleet_state`. Every test name
//! carries the `fleet_state` token because libtest filters on test names, not
//! module paths; a name without the token selects zero tests and the gate
//! reports green having run nothing.
//!
//! The refusals here are the negatives this module owns: a relative `--state`,
//! a byte that is not the closed schema, a temp file left behind by a failed
//! write. The controls that a doctored *population* must trip — overlapping
//! leases, a stale lease with a live writer, an unverified dependency — belong
//! to `INTENT-SUP-W1-T4` (`crates/intent-cli/tests/fleet/supervisor_controls.rs`),
//! which runs the checker this module feeds.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use telos_runtime::fleet::{FleetConfig, FleetState, FleetTask, StateError, TaskState};

static N: AtomicU64 = AtomicU64::new(0);

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(label: &str) -> Dir {
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "intent-fleet-state-{label}-{}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&path).expect("create temp dir");
    Dir(path)
}

const STATE_TEXT: &str = "\
[fleet]
target_active = 50
floor_active = 6
tick_ms = 15000
stale_after_secs = 900
refill = true

[[task]]
id = \"t-leaf\"
depends_on = []
owned_paths = [\"/w/leaf\"]
base_revision = \"af3ad9a\"
approved = true
state = \"pending\"
lease = 0

[[task]]
id = \"t-dep\"
depends_on = [\"t-leaf\"]
owned_paths = [\"/w/dep\", \"/w/dep/inner\"]
base_revision = \"af3ad9a\"
approved = true
state = \"running\"
lease = 3
receipt = \"/run/receipts/worker-001.json\"
";

fn state_path(dir: &Dir) -> PathBuf {
    dir.0.join("fleet.toml")
}

/// One task whose id carries an escaped quote and whose owned path carries a
/// space — the two shapes the canonical writer must escape.
const ESCAPED_TEXT: &str = concat!(
    "[fleet]\n\n[[task]]\n",
    "id = \"t \\\"q\\\"\"\n",
    "depends_on = []\n",
    "owned_paths = [\"/w/a b\"]\n",
    "base_revision = \"r\"\n",
    "approved = true\n",
    "state = \"pending\"\n",
    "lease = 0\n"
);

fn parse(text: &str) -> Result<FleetState, StateError> {
    FleetState::parse(text, Path::new("/run/state/fleet.toml"))
}

fn text_of(state: &FleetState, key: &str) -> Vec<String> {
    // Every value the writer emits for `key`, in file order.
    state
        .to_toml()
        .lines()
        .filter_map(|line| line.strip_prefix(&format!("{key} = ")))
        .map(|value| value.trim_matches('"').to_string())
        .collect()
}

#[test]
fn fleet_state_reads_the_documented_schema() {
    let state = parse(STATE_TEXT).expect("state parses");
    assert_eq!(state.config.target_active, 50);
    assert_eq!(state.config.floor_active, 6);
    assert_eq!(state.config.tick_ms, 15_000);
    assert_eq!(state.config.stale_after_secs, 900);
    assert!(state.config.refill, "refill defaults on");
    assert_eq!(state.tasks.len(), 2, "both `[[task]]` tables");
    let leaf = state.task("t-leaf").expect("t-leaf");
    assert!(leaf.approved);
    assert_eq!(leaf.state, TaskState::Pending);
    assert_eq!(leaf.lease, 0);
    assert!(leaf.depends_on.is_empty());
    assert_eq!(leaf.owned_paths, [PathBuf::from("/w/leaf")]);
    let dep = state.task("t-dep").expect("t-dep");
    assert_eq!(dep.depends_on, ["t-leaf"]);
    assert_eq!(dep.state, TaskState::Running);
    assert_eq!(dep.lease, 3);
    assert_eq!(
        dep.receipt,
        Some(PathBuf::from("/run/receipts/worker-001.json"))
    );
    assert_eq!(state.active(), 1, "one task holds a lease");
    assert_eq!(text_of(&state, "state"), ["pending", "running"]);
    // The example is already in canonical form, so read→write is byte-stable
    // and a receipt of the state file is comparable across runs.
    assert_eq!(state.to_toml(), STATE_TEXT);
}

#[test]
fn fleet_state_omitted_fleet_keys_take_the_documented_defaults() {
    let state = parse("[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = []\nowned_paths = [\"/w\"]\nbase_revision = \"r\"\napproved = true\nstate = \"pending\"\nlease = 0\n")
        .expect("state parses");
    assert_eq!(state.config, FleetConfig::default());
    assert_eq!(state.config.target_active, 50);
    assert_eq!(state.config.floor_active, 6);
    assert_eq!(state.config.tick_ms, 15_000);
    assert!(state.config.refill);
    assert_eq!(state.tasks[0].receipt, None, "absent receipt is not a path");
}

#[test]
fn fleet_state_round_trips_through_its_canonical_rendering() {
    let first = parse(STATE_TEXT).expect("state parses");
    let second = parse(&first.to_toml()).expect("re-parses its own bytes");
    assert_eq!(first, second, "read, write, read is the same state");
    assert_eq!(first.to_toml(), second.to_toml(), "and the same bytes");
    // A path with a space and an id carrying an escaped quote survive the
    // subset's escapes and re-render identically.
    let quoted = parse(ESCAPED_TEXT).expect("escapes parse");
    let again = parse(&quoted.to_toml()).expect("escaped bytes re-parse");
    assert_eq!(quoted, again);
    assert_eq!(quoted.tasks[0].id, "t \"q\"");
    assert_eq!(quoted.tasks[0].owned_paths, [PathBuf::from("/w/a b")]);
}

#[test]
fn fleet_state_writes_atomically_and_leaves_no_temp_file() {
    let dir = dir("write");
    let path = state_path(&dir);
    let state = parse(STATE_TEXT).expect("state parses");
    let mut written = state.clone();
    written.path = path.clone();
    written.save().expect("save");
    assert_eq!(
        std::fs::read_to_string(&path).expect("read back"),
        state.to_toml()
    );
    let leftovers: Vec<PathBuf> = std::fs::read_dir(&dir.0)
        .expect("list dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|entry| entry != &path)
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    // A second write replaces the file rather than appending to it.
    let mut shrunk = written.clone();
    shrunk.tasks.truncate(1);
    shrunk.save().expect("second save");
    assert_eq!(
        FleetState::load(&path).expect("load").tasks.len(),
        1,
        "the file is the new state, not both"
    );
    assert_eq!(FleetState::load(&path).expect("load"), shrunk);
}

#[test]
fn fleet_state_a_reader_never_sees_a_partial_file() {
    // The rename is the atomicity, and this is the check: a reader that opened
    // the old file keeps the old state, and the path yields the new one. An
    // in-place rewrite would have handed the open reader the new bytes, or a
    // truncated file.
    let dir = dir("atomic");
    let path = state_path(&dir);
    let mut state = parse(STATE_TEXT).expect("state parses");
    state.path = path.clone();
    state.save().expect("first save");
    let mut open = std::fs::File::open(&path).expect("open v1");
    let mut next = state.clone();
    next.config.target_active = 4;
    next.save().expect("second save");
    let mut held = String::new();
    std::io::Read::read_to_string(&mut open, &mut held).expect("read through the open handle");
    drop(open);
    assert_eq!(
        held, STATE_TEXT,
        "the open reader kept the pre-rename state"
    );
    let on_path = std::fs::read_to_string(&path).expect("read v2");
    assert_ne!(on_path, STATE_TEXT, "the path carries the new state");
    assert_eq!(
        FleetState::load(&path).expect("load").config.target_active,
        4
    );
}

#[test]
fn fleet_state_refuses_a_relative_state_path() {
    let relative = Path::new("fleet.toml");
    let error = FleetState::load(relative).expect_err("a relative --state is a usage error");
    assert!(matches!(error, StateError::NotAbsolute { .. }), "{error:?}");
    assert!(error.to_string().contains("absolute"), "{error}");
    // The same check guards `parse` and `save`, not only `load`.
    let error = FleetState::parse(STATE_TEXT, relative).expect_err("parse refuses");
    assert!(matches!(error, StateError::NotAbsolute { .. }), "{error:?}");
    let mut state = parse(STATE_TEXT).expect("state parses");
    state.path = PathBuf::from("state/fleet.toml");
    let error = state.save().expect_err("save refuses");
    assert!(matches!(error, StateError::NotAbsolute { .. }), "{error:?}");
}

#[test]
fn fleet_state_refuses_a_missing_file_without_inventing_one() {
    let dir = dir("missing");
    let path = state_path(&dir);
    let error = FleetState::load(&path).expect_err("no state is not an empty fleet");
    assert!(matches!(error, StateError::Io { .. }), "{error:?}");
    assert!(!path.exists(), "load MUST NOT create the state file");
}

#[test]
fn fleet_state_refuses_bytes_outside_the_closed_schema() {
    for (label, text) in [
        ("unknown section", "[fleet]\n\n[[wave]]\nid = \"t\"\n"),
        ("unknown fleet key", "[fleet]\nturbo = true\n"),
        ("unknown task key", "[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = []\nowned_paths = []\nbase_revision = \"r\"\napproved = true\nstate = \"pending\"\nlease = 0\nnote = \"x\"\n"),
        ("repeated fleet key", "[fleet]\ntick_ms = 1\ntick_ms = 2\n"),
        ("repeated fleet table", "[fleet]\n\n[fleet]\n"),
        ("repeated task key", "[fleet]\n\n[[task]]\nid = \"t\"\nid = \"u\"\ndepends_on = []\nowned_paths = []\nbase_revision = \"r\"\napproved = true\nstate = \"pending\"\nlease = 0\n"),
        ("missing required key", "[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = []\nowned_paths = []\napproved = true\nstate = \"pending\"\nlease = 0\n"),
        ("no fleet table", "[[task]]\nid = \"t\"\n"),
        ("key before any table", "tick_ms = 1\n"),
        ("wrong type", "[fleet]\ntick_ms = \"soon\"\n"),
        ("negative generation", "[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = []\nowned_paths = []\nbase_revision = \"r\"\napproved = true\nstate = \"pending\"\nlease = -1\n"),
        ("unknown state", "[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = []\nowned_paths = []\nbase_revision = \"r\"\napproved = true\nstate = \"flying\"\nlease = 0\n"),
        ("unclosed string", "[fleet]\n\n[[task]]\nid = \"t\n"),
        ("unclosed array", "[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = [\"a\"\n"),
        ("unquoted array element", "[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = [a]\n"),
        ("float value", "[fleet]\n\n[[task]]\nid = \"t\"\ndepends_on = []\nowned_paths = []\nbase_revision = \"r\"\napproved = true\nstate = \"pending\"\nlease = 0.0\n"),
        ("trailing junk", "[fleet]\n\n[[task]]\nid = \"t\" extra\n"),
        ("empty task id", "[fleet]\n\n[[task]]\nid = \"\"\ndepends_on = []\nowned_paths = []\nbase_revision = \"r\"\napproved = true\nstate = \"pending\"\nlease = 0\n"),
    ] {
        let error = parse(text).expect_err(label);
        match &error {
            StateError::Parse { line, problem, .. } => {
                assert!(*line >= 1, "{label}: line is 1-based, got {line}");
                assert!(!problem.is_empty(), "{label}: names a problem");
            }
            other => panic!("{label}: expected a parse refusal, got {other:?}"),
        }
        assert!(error.to_string().contains("fleet.toml"), "{label}: {error}");
    }
}

#[test]
fn fleet_state_reports_cross_task_invariants_without_refusing_the_read() {
    let dir = dir("validate");
    let path = state_path(&dir);
    let text = "[fleet]\nfloor_active = 50\ntick_ms = 0\n\n\
        [[task]]\nid = \"dup\"\ndepends_on = [\"absent\"]\nowned_paths = [\"crates/telos-runtime\"]\nbase_revision = \"r\"\napproved = true\nstate = \"leased\"\nlease = 0\n\n\
        [[task]]\nid = \"dup\"\ndepends_on = []\nowned_paths = [\"/w/ok\"]\nbase_revision = \"r\"\napproved = true\nstate = \"pending\"\nlease = 0\n";
    std::fs::write(&path, text).expect("write doctored state");
    let state = FleetState::load(&path).expect("a doctored file is still readable");
    assert_eq!(
        state.tasks.len(),
        2,
        "the fold must be able to name the fault"
    );
    let problems = state.validate();
    for expected in [
        "floor_active 50 >= target_active 50",
        "tick_ms is 0",
        "duplicate id `dup`",
        "depends_on `absent` names no task",
        "owned path `crates/telos-runtime` is not absolute",
        "holds a lease with generation 0",
    ] {
        assert!(
            problems.iter().any(|problem| problem.contains(expected)),
            "no problem names `{expected}` in {problems:?}"
        );
    }
    assert!(
        parse(STATE_TEXT)
            .expect("state parses")
            .validate()
            .is_empty(),
        "the shipped example is clean"
    );
}

#[test]
fn fleet_state_counts_only_lease_holding_tasks_as_active() {
    let mut state = parse(STATE_TEXT).expect("state parses");
    assert_eq!(state.active(), 1);
    state.tasks[0].state = TaskState::Integrated;
    assert_eq!(state.active(), 1, "integrated is not active");
    state.tasks[1].state = TaskState::Pending;
    assert_eq!(state.active(), 0, "pending is not active");
    state.tasks[0].state = TaskState::Leased;
    assert_eq!(
        state.active(),
        1,
        "leased is active before the writer reports"
    );
}

#[test]
fn fleet_state_constructs_a_task_without_a_lease() {
    let task = FleetTask::new("t-new", vec![PathBuf::from("/w/new")], "af3ad9a");
    assert_eq!(task.id, "t-new");
    assert!(task.approved, "a constructed task is approved work");
    assert_eq!(task.state, TaskState::Pending);
    assert_eq!(task.lease, 0);
    assert!(task.receipt.is_none());
    let mut state = parse(STATE_TEXT).expect("state parses");
    state.tasks.push(task);
    let rendered = state.to_toml();
    assert!(rendered.contains("id = \"t-new\""), "{rendered}");
    assert_eq!(parse(&rendered).expect("re-parse").tasks.len(), 3);
}
