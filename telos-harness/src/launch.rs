//! The launch record: what the worker spawn writes so a tool inside the lane
//! can know which fleet task it belongs to without an environment variable.
//!
//! The problem this closes: the harness key wants a task id, and the documented
//! bridge is `TELOS_TASK_ID` in the environment that launches the agent. No
//! launch path in this repository exported it, and a live dispatch carries
//! none, so a lane fell back to its session id and the coordinator's status
//! pass (which looks up the fleet task id) never found its vents.
//!
//! The record is written by the launch, keyed by the agent's **work
//! directory** - the one fact a tool inside the lane already knows - and read
//! by the vent tool before it falls back to the environment or the session id.
//! It lives in the keyed harness store, never in a repository.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use telos_pure_core::hash::sha256;

/// One lane's launch identity, as the spawn wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchRecord {
    /// The fleet task id (`fleet.toml`'s `[[task]] id`).
    pub task_id: String,
    /// The dispatch the spawn returned, when it returned one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_id: Option<String>,
    /// The deployed session, when the route has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// The canonical work directory this record is for. A record found by hash
    /// but naming another directory is not ours.
    pub directory: String,
    pub at_unix: i64,
}

/// The canonical spelling of a work directory: resolved when it exists, taken
/// as given otherwise (a spawn may write the record before the directory is
/// visible to another process).
pub fn canonical(work_dir: &Path) -> String {
    work_dir
        .canonicalize()
        .unwrap_or_else(|_| work_dir.to_path_buf())
        .display()
        .to_string()
}

/// The record file for one work directory: `<store>/launch/<hash8>.json`. The
/// hash is over the canonical directory, so the writer and the reader agree
/// without either knowing the other's path spelling.
pub fn record_path(store: &Path, work_dir: &Path) -> PathBuf {
    let digest = sha256(canonical(work_dir).as_bytes());
    let hex: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    store.join("launch").join(format!("{hex}.json"))
}

/// Write (or replace) the record for one lane. Atomic: a temp file in the same
/// directory, then a rename, so a concurrent reader sees the old record or the
/// new one, never a half-written one.
pub fn record(
    store: &Path,
    work_dir: &Path,
    task_id: &str,
    dispatch_id: Option<&str>,
    session_id: Option<&str>,
) -> Result<PathBuf, String> {
    let path = record_path(store, work_dir);
    let parent = path
        .parent()
        .ok_or_else(|| format!("launch record path {} has no parent", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("create {}: {error}", parent.display()))?;
    let record = LaunchRecord {
        task_id: task_id.to_string(),
        dispatch_id: dispatch_id.map(str::to_string),
        session_id: session_id.map(str::to_string),
        directory: canonical(work_dir),
        at_unix: crate::store::now_unix(),
    };
    let bytes = serde_json::to_vec_pretty(&record)
        .map_err(|error| format!("encode launch record: {error}"))?;
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    std::fs::write(&temp, &bytes).map_err(|error| format!("write {}: {error}", temp.display()))?;
    std::fs::rename(&temp, &path).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!("rename {} -> {}: {error}", temp.display(), path.display())
    })?;
    Ok(path)
}

/// Read the record for one lane, if the spawn wrote one. A malformed record or
/// one naming another directory is `None`, never a guessed identity.
pub fn read(store: &Path, work_dir: &Path) -> Option<LaunchRecord> {
    let bytes = std::fs::read(record_path(store, work_dir)).ok()?;
    let record: LaunchRecord = serde_json::from_slice(&bytes).ok()?;
    if record.directory != canonical(work_dir) || record.task_id.is_empty() {
        return None;
    }
    Some(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_round_trips_by_canonical_directory_and_replaces_atomically() {
        let store = std::env::temp_dir().join(format!("telos-launch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store);
        let work = store.join("worktree");
        std::fs::create_dir_all(&work).unwrap();

        assert!(read(&store, &work).is_none(), "absent until written");
        let path = record(&store, &work, "task-a", Some("ctx_1"), None).unwrap();
        assert_eq!(read(&store, &work).unwrap().task_id, "task-a");
        assert_eq!(
            read(&store, &work).unwrap().dispatch_id.as_deref(),
            Some("ctx_1")
        );

        // A second launch in the same directory replaces, never appends.
        record(&store, &work, "task-b", None, Some("ses_1")).unwrap();
        let found = read(&store, &work).unwrap();
        assert_eq!(found.task_id, "task-b");
        assert_eq!(found.session_id.as_deref(), Some("ses_1"));
        assert!(path.is_file());

        // Another directory is another record.
        let other = store.join("other");
        std::fs::create_dir_all(&other).unwrap();
        assert!(read(&store, &other).is_none());

        let _ = std::fs::remove_dir_all(&store);
    }

    #[test]
    fn a_record_naming_another_directory_is_not_read_back() {
        let store = std::env::temp_dir().join(format!("telos-launch-x-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store);
        let work = store.join("worktree");
        std::fs::create_dir_all(&work).unwrap();
        record(&store, &work, "task-a", None, None).unwrap();
        let path = record_path(&store, &work);
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        value["directory"] = serde_json::json!("/somewhere/else");
        std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(
            read(&store, &work).is_none(),
            "a mismatched record is refused"
        );
        let _ = std::fs::remove_dir_all(&store);
    }
}
