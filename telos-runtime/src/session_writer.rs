//! Process-scoped exclusion for managed admission and the native MCP driver.
//! Do not unlink the lock inode: a second process may already have opened it.
use std::fs::{File, OpenOptions};
use std::path::Path;

pub const WRITER_LOCK: &str = ".writer.lock";

#[derive(Debug)]
pub struct SessionWriter {
    _file: File,
}

impl SessionWriter {
    #[cfg(unix)]
    pub fn take(dir: &Path) -> Result<Self, String> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::OpenOptionsExt;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(dir.join(WRITER_LOCK))
            .map_err(|e| format!("session_locked: {e}"))?;
        // SAFETY: the open File owns this valid descriptor until the guard drops.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(format!(
                "session_locked: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self { _file: file })
    }

    #[cfg(not(unix))]
    pub fn take(_dir: &Path) -> Result<Self, String> {
        Err("session_locked: managed writer exclusion unavailable on this platform".into())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn lock_child() {
        let Some(dir) = std::env::var_os("TELOS_LOCK_TEST_CHILD") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        let _guard = SessionWriter::take(&dir).unwrap();
        std::fs::write(dir.join("ready"), b"1").unwrap();
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    #[test]
    fn writer_lock_recovers_after_process_exit() {
        let dir = std::env::temp_dir().join(format!("telos-writer-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "session_writer::tests::lock_child",
                "--nocapture",
            ])
            .env("TELOS_LOCK_TEST_CHILD", &dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while !dir.join("ready").is_file() && Instant::now() < until {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let ready = dir.join("ready").is_file();
        let locked = SessionWriter::take(&dir).is_err();
        let _ = child.kill();
        let _ = child.wait();
        let reopened = SessionWriter::take(&dir).is_ok();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(ready && locked && reopened);
    }
}
