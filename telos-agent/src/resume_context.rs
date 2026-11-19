//! resume reloads the workspace from the filesystem.
//!
//! A summariser's memory is a witness of what not to trust. On resume the
//! permissions, the applicable instructions and the source state are re-read
//! from the filesystem under the work dir; a [`ResumeSummary`] is carried
//! only to be discarded.

use std::path::{Path, PathBuf};

/// What a summariser remembered. A witness of what NOT to trust: reload MUST ignore every field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResumeSummary {
    pub permissions: Vec<String>,
    pub instructions: Option<(String, Vec<u8>)>,
    pub source_digests: Vec<(String, String)>,
}

/// The workspace context rebuilt from the filesystem at resume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceReload {
    pub permissions: Vec<String>,
    pub instructions: Option<(PathBuf, Vec<u8>)>,
    pub source_digests: Vec<(String, String)>,
    pub from_filesystem: bool,
}

/// Rebuild the workspace context from the filesystem.
///
/// Every field is read from disk: permissions from
/// `<work_dir>/.intent/permissions.json` (a JSON array of strings, defaulting
/// to the work-dir grant), instructions from
/// [`crate::prompt::instructions::discover_instructions`], and one SHA-256
/// digest per readable path in `source_paths`. `summary` is a witness only:
/// it is consumed and discarded, so a remembered value that disagrees with
/// the filesystem loses.
pub fn reload_workspace(
    work_dir: &Path,
    home: Option<&Path>,
    source_paths: &[String],
    summary: Option<&ResumeSummary>,
) -> WorkspaceReload {
    // The witness is consumed and dropped, never consulted.
    let _witness: Option<&ResumeSummary> = summary;

    let permissions = read_permissions(work_dir);
    let instructions = crate::prompt::instructions::discover_instructions(work_dir, home);
    let source_digests = source_paths
        .iter()
        .filter_map(|path| {
            std::fs::read(work_dir.join(path))
                .ok()
                .map(|bytes| (path.clone(), telos_core::store::sha256_hex(&bytes)))
        })
        .collect();

    WorkspaceReload {
        permissions,
        instructions,
        source_digests,
        from_filesystem: true,
    }
}

/// `<work_dir>/.intent/permissions.json` as a JSON array of strings, or the
/// work-dir grant when the file is absent or unreadable.
fn read_permissions(work_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(work_dir.join(".intent").join("permissions.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok())
        .unwrap_or_else(|| vec![format!("work_dir={}", work_dir.display())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    /// A unique `std::env::temp_dir()` directory, removed on drop.
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_dir(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("intent-resume-{label}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&p).expect("create tempdir");
        TempDir(p)
    }

    /// A work dir with `.intent/` and an empty home dir beside it.
    fn workspace(label: &str) -> (TempDir, PathBuf, PathBuf) {
        let temp = test_dir(label);
        let work = temp.0.join("work");
        let home = temp.0.join("home");
        std::fs::create_dir_all(work.join(".intent")).expect("create .intent");
        std::fs::create_dir_all(&home).expect("create home");
        (temp, work, home)
    }

    #[test]
    fn reload_reads_permissions_instructions_and_source_from_the_filesystem() {
        let (temp, work, home) = workspace("fs-read");
        std::fs::write(
            work.join(".intent").join("permissions.json"),
            r#"["grant:a", "grant:b"]"#,
        )
        .expect("write permissions");
        std::fs::write(work.join("AGENTS.md"), b"agents bytes").expect("write agents");
        std::fs::create_dir_all(work.join("src")).expect("create src");
        let source = b"source bytes";
        std::fs::write(work.join("src").join("lib.rs"), source).expect("write source");

        let reloaded = reload_workspace(&work, Some(&home), &["src/lib.rs".to_string()], None);

        assert_eq!(
            reloaded.permissions,
            vec!["grant:a".to_string(), "grant:b".to_string()]
        );
        assert_eq!(
            reloaded.instructions,
            Some((work.join("AGENTS.md"), b"agents bytes".to_vec()))
        );
        assert_eq!(
            reloaded.source_digests,
            vec![(
                "src/lib.rs".to_string(),
                telos_core::store::sha256_hex(source)
            )]
        );
        assert!(reloaded.from_filesystem);

        // An absent permissions file yields the work-dir grant from the
        // filesystem too.
        let bare = temp.0.join("bare");
        std::fs::create_dir_all(&bare).expect("create bare");
        let defaults = reload_workspace(&bare, Some(&home), &[], None);
        assert_eq!(
            defaults.permissions,
            vec![format!("work_dir={}", bare.display())]
        );
        assert_eq!(defaults.source_digests, Vec::<(String, String)>::new());
        drop(temp);
    }

    #[test]
    fn reload_ignores_a_summarisers_remembered_values() {
        let (temp, work, home) = workspace("ignore-summary");
        std::fs::write(
            work.join(".intent").join("permissions.json"),
            r#"["real:permission"]"#,
        )
        .expect("write permissions");
        std::fs::write(work.join("AGENTS.md"), b"real agents").expect("write agents");
        let source = b"real source";
        std::fs::write(work.join("real.rs"), source).expect("write source");

        let filesystem = WorkspaceReload {
            permissions: vec!["real:permission".to_string()],
            instructions: Some((work.join("AGENTS.md"), b"real agents".to_vec())),
            source_digests: vec![(
                "real.rs".to_string(),
                telos_core::store::sha256_hex(source),
            )],
            from_filesystem: true,
        };
        let remembered = ResumeSummary {
            permissions: vec!["remembered:permission".to_string()],
            instructions: Some(("remembered.md".to_string(), b"remembered agents".to_vec())),
            source_digests: vec![("real.rs".to_string(), "remembered-digest".to_string())],
        };

        let reloaded = reload_workspace(
            &work,
            Some(&home),
            &["real.rs".to_string()],
            Some(&remembered),
        );

        assert_eq!(reloaded, filesystem);
        assert_ne!(reloaded.permissions, remembered.permissions);
        assert_ne!(
            reloaded.instructions,
            remembered
                .instructions
                .map(|(path, bytes)| (PathBuf::from(path), bytes))
        );
        assert_ne!(reloaded.source_digests, remembered.source_digests);
        drop(temp);
    }

    #[test]
    fn a_changed_source_file_changes_the_reloaded_digest() {
        let (temp, work, home) = workspace("changed-source");
        let path = "changed.rs".to_string();
        std::fs::write(work.join(&path), b"first version").expect("write first");

        let first = reload_workspace(&work, Some(&home), std::slice::from_ref(&path), None);
        std::fs::write(work.join(&path), b"second version").expect("write second");
        let second = reload_workspace(&work, Some(&home), std::slice::from_ref(&path), None);

        assert_eq!(first.source_digests.len(), 1);
        assert_eq!(second.source_digests.len(), 1);
        assert_ne!(first.source_digests[0].1, second.source_digests[0].1);
        assert_eq!(
            second.source_digests[0].1,
            telos_core::store::sha256_hex(b"second version")
        );
        drop(temp);
    }
}
