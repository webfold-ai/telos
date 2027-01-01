//! Pinned read-only directory on a host-managed Linux EROFS mount.
//! The host verifies the image and owns the mount namespace throughout use.
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    os::fd::AsRawFd,
    path::{Component, Path, PathBuf},
};
fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "expected a read-only EROFS tree without links or nested mounts",
    )
}
fn mount_id(f: &File) -> io::Result<u64> {
    fs::read_to_string(format!("/proc/self/fdinfo/{}", f.as_raw_fd()))?
        .lines()
        .find_map(|l| l.strip_prefix("mnt_id:")?.trim().parse().ok())
        .ok_or_else(denied)
}
fn path(f: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", f.as_raw_fd()))
}
pub struct Mount {
    root: File,
    id: u64,
}
impl Mount {
    pub fn open(root: &Path) -> io::Result<Self> {
        if !root.is_absolute() || !root.is_dir() || root.canonicalize()? != root {
            return Err(denied());
        }
        let root = File::open(root)?;
        let id = mount_id(&root)?;
        let info = fs::read_to_string("/proc/self/mountinfo")?;
        let ok = info.lines().any(|l| {
            let Some((left, right)) = l.split_once(" - ") else {
                return false;
            };
            let mut fields = left.split_ascii_whitespace();
            fields.next().and_then(|x| x.parse::<u64>().ok()) == Some(id)
                && fields
                    .nth(4)
                    .is_some_and(|v| v.split(',').any(|f| f == "ro"))
                && right.starts_with("erofs ")
        });
        if !ok {
            return Err(denied());
        }
        Ok(Self { root, id })
    }
    fn child(&self, dir: &File, name: &std::ffi::OsStr) -> io::Result<File> {
        let p = path(dir).join(name);
        let m = fs::symlink_metadata(&p)?;
        if !m.is_dir() && !m.is_file() {
            return Err(denied());
        }
        let f = File::open(p)?;
        if mount_id(&f)? != self.id {
            return Err(denied());
        }
        Ok(f)
    }
    pub fn resolve(&self, p: &str) -> io::Result<File> {
        let mut f = self.root.try_clone()?;
        for part in Path::new(p).components() {
            match part {
                Component::RootDir => {}
                Component::Normal(s) => f = self.child(&f, s)?,
                _ => return Err(denied()),
            }
        }
        Ok(f)
    }
    pub fn page(&self, p: &str, offset: u64, limit: usize, whole: bool) -> io::Result<Vec<u8>> {
        let mut f = self.resolve(p)?;
        let m = f.metadata()?;
        if !m.is_file() || limit > 16 * 1024 * 1024 || (whole && m.len() > limit as u64) {
            return Err(denied());
        }
        if offset >= m.len() {
            return Ok(vec![]);
        }
        f.seek(SeekFrom::Start(offset))?;
        let mut data = Vec::new();
        f.take(limit as u64).read_to_end(&mut data)?;
        Ok(data)
    }
    pub fn list(&self, p: &str) -> io::Result<Vec<(String, bool, u64)>> {
        let dir = self.resolve(p)?;
        let mut rows = Vec::new();
        for entry in fs::read_dir(path(&dir))? {
            if rows.len() >= 16384 {
                return Err(denied());
            }
            let name = entry?.file_name();
            let m = self.child(&dir, &name)?.metadata()?;
            rows.push((
                name.into_string().map_err(|_| denied())?,
                m.is_dir(),
                m.len(),
            ));
        }
        rows.sort_unstable();
        Ok(rows)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_other_filesystems() {
        assert!(Mount::open(Path::new("/proc")).is_err());
    }
    #[test]
    fn mounted_memory() {
        let Some(root) = std::env::var_os("TELOS_TEST_EROFS") else {
            return;
        };
        let tree = Mount::open(Path::new(&root)).unwrap();
        assert_eq!(tree.page("/facts/a", 3, 4, false).unwrap(), b"3456");
        assert!(tree.resolve("/facts/link").is_err());
        assert!(tree.resolve("/../etc").is_err());
        assert!(tree.list("/facts").is_err());
        assert!(tree.page("/facts/a", 0, 4, true).is_err());
        assert!(tree.page("/facts/a", 100, 4, false).unwrap().is_empty());
    }
}
