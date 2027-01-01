//! Advisory checkout scope. The keyed Worktrunk backend still owns mutations.
//! Cone mode includes ancestor files, so this is never an access boundary.
use super::{err, Result, TaskSpec};
use std::collections::BTreeSet;

impl TaskSpec {
    /// Plan an opt-in sparse checkout from task files plus a complete list of
    /// build and read dependencies for the same pinned tree. None means full
    /// checkout. Never use a missing dependency graph as an empty graph.
    /// Returned directories can be passed to Git cone mode via stdin.
    pub fn checkout_cones(&self, dependencies: Option<&[String]>) -> Result<Option<Vec<String>>> {
        let Some(deps) = dependencies else {
            return Ok(None);
        };
        if self.files.is_empty() || self.files.len() > 100 || deps.len() > 4096 {
            return Ok(None);
        }
        let mut dirs = BTreeSet::new();
        for path in self.files.iter().chain(deps) {
            if path.len() > 1024
                || !super::super::is_relative_path(path)
                || path.chars().any(char::is_control)
                || path
                    .split('/')
                    .any(|p| matches!(p, "" | "." | "..") || p.eq_ignore_ascii_case(".git"))
            {
                return Err(err("invalid checkout file"));
            }
            // Avoid Git pattern quoting and platform path interpretation.
            if !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
            {
                return Ok(None);
            }
            if let Some((dir, _)) = path.rsplit_once('/') {
                dirs.insert(dir.to_string());
            }
        }
        let mut selected = BTreeSet::new();
        for dir in dirs {
            if !dir
                .match_indices('/')
                .any(|(i, _)| selected.contains(&dir[..i]))
            {
                selected.insert(dir);
            }
        }
        Ok((!selected.is_empty()).then(|| selected.into_iter().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_dependencies_and_refuse_ambiguous_scopes() {
        let mut task = TaskSpec {
            files: vec![
                "core/a.rs".into(),
                "core/child/b.rs".into(),
                "Cargo.lock".into(),
            ],
            ..Default::default()
        };
        assert_eq!(task.checkout_cones(None).unwrap(), None);
        assert_eq!(
            task.checkout_cones(Some(&["lib/src/x".into()]))
                .unwrap()
                .unwrap(),
            ["core", "lib/src"]
        );
        assert!(task.checkout_cones(Some(&["../oops".into()])).is_err());
        assert!(task.checkout_cones(Some(&[".git/config".into()])).is_err());
        assert!(task
            .checkout_cones(Some(&["dir with space/a".into()]))
            .unwrap()
            .is_none());
        task.files.clear();
        assert!(task.checkout_cones(Some(&[])).unwrap().is_none());
    }
}
