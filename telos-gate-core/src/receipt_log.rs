//! A durable, append-only log of decision receipts: one JSON document per line,
//! one `write_all` and one `fsync` per receipt, mode 0600.
//!
//! The service writes the receipt **before** it answers: an answer the caller acted on always
//! has a receipt on disk. If the write fails the service answers 500 and the caller fails closed.
//! The receipt body is stored verbatim (the `telos-gate` binary stores a
//! `telos_receipt::DecisionReceipt`), so this crate needs no receipt type.

#[cfg(feature = "native")]
use std::fs::{File, OpenOptions};
use std::io;
#[cfg(feature = "native")]
use std::io::Write;
#[cfg(feature = "native")]
use std::path::Path;
#[cfg(feature = "native")]
use std::sync::Mutex;

use serde_json::Value;

/// Where receipts go.
pub trait ReceiptStore: Send + Sync {
    /// Persist one receipt durably or fail.
    fn append(&self, receipt: &Value) -> io::Result<()>;
}

/// The fsynced JSON-lines file.
#[cfg(feature = "native")]
pub struct FileReceiptLog {
    file: Mutex<File>,
}

#[cfg(feature = "native")]
impl FileReceiptLog {
    /// Open (creating) `path` for append. The parent directory must exist.
    pub fn open(path: &Path) -> io::Result<FileReceiptLog> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)?;
        Ok(FileReceiptLog {
            file: Mutex::new(file),
        })
    }
}

#[cfg(feature = "native")]
impl ReceiptStore for FileReceiptLog {
    fn append(&self, receipt: &Value) -> io::Result<()> {
        let mut line = serde_json::to_vec(receipt)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        line.push(b'\n');
        let mut f = self.file.lock().unwrap_or_else(|e| e.into_inner());
        f.write_all(&line)?;
        f.sync_data()
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;

    fn dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!(
            "telos-gate-core-{}-{}",
            std::process::id(),
            crate::util::random_hex(4).unwrap()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn appends_lines_survives_reopen_and_is_private() {
        let d = dir();
        let p = d.join("r.jsonl");
        let log = FileReceiptLog::open(&p).unwrap();
        log.append(&json!({"receipt_id": "a", "n": 1})).unwrap();
        log.append(&json!({"receipt_id": "b", "n": 2})).unwrap();
        drop(log);
        let log = FileReceiptLog::open(&p).unwrap();
        log.append(&json!({"receipt_id": "c"})).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let ids: Vec<String> = text
            .lines()
            .map(|l| {
                serde_json::from_str::<Value>(l).unwrap()["receipt_id"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_parent_directory_is_an_error() {
        assert!(FileReceiptLog::open(
            &std::env::temp_dir().join("telos-gate-no-such-dir/x/r.jsonl")
        )
        .is_err());
    }
}
