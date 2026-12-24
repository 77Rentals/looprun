//! Notice when the agent edits files it was told to leave alone.
//!
//! An agent asked to "make the tests pass" can do it by weakening the tests.
//! This takes a fingerprint of the protected files before and compares after.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

pub type Snapshot = BTreeMap<String, String>;

/// Folders that tools rewrite on their own.
const IGNORED: [&str; 4] = ["__pycache__", "node_modules", "target", ".git"];

pub fn snapshot(root: &Path, protected: &[PathBuf]) -> Result<Snapshot> {
    let mut files = Snapshot::new();
    for path in protected {
        let full = root.join(path);
        if full.exists() {
            add(&full, root, &mut files)?;
        } else {
            files.insert(path.display().to_string(), "missing".into());
        }
    }
    Ok(files)
}

fn add(path: &Path, root: &Path, files: &mut Snapshot) -> Result<()> {
    if path.is_dir() {
        if path.file_name().is_some_and(|name| IGNORED.iter().any(|i| name == *i)) {
            return Ok(());
        }
        for entry in std::fs::read_dir(path)? {
            add(&entry?.path(), root, files)?;
        }
        return Ok(());
    }
    let bytes = std::fs::read(path)
        .with_context(|| format!("could not read protected file {}", path.display()))?;
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let name = path.strip_prefix(root).unwrap_or(path).display().to_string();
    files.insert(name, format!("{:016x}", hasher.finish()));
    Ok(())
}

/// Names of files that were changed, added or removed.
pub fn changed(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut names: Vec<_> = before.keys().chain(after.keys()).cloned().collect();
    names.sort();
    names.dedup();
    names.retain(|name| before.get(name) != after.get(name));
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn sees_edits_additions_and_removals() {
        let dir = tempfile::tempdir().unwrap();
        let tests = dir.path().join("tests");
        fs::create_dir(&tests).unwrap();
        for file in ["a", "b", "same"] {
            fs::write(tests.join(file), "1").unwrap();
        }
        let before = snapshot(dir.path(), &["tests".into()]).unwrap();
        fs::write(tests.join("a"), "2").unwrap();
        fs::remove_file(tests.join("b")).unwrap();
        fs::write(tests.join("c"), "1").unwrap();
        let after = snapshot(dir.path(), &["tests".into()]).unwrap();
        let names: Vec<_> = changed(&before, &after).iter().map(|n| n.replace('\\', "/")).collect();
        assert_eq!(names, ["tests/a", "tests/b", "tests/c"]);
    }
}
