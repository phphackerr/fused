//! Detects file changes by polling. Projects have few source files, so a scan
//! costs little and behaves the same on every platform.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub type Snapshot = BTreeMap<PathBuf, (Option<SystemTime>, u64)>;

#[derive(Default)]
pub struct Watcher(BTreeSet<PathBuf>);

impl Watcher {
    /// Watch files or whole directories. The result describes the paths that
    /// were not watched before.
    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> Snapshot {
        let mut snapshot = Snapshot::new();
        for path in paths {
            if !self.0.iter().any(|root| path.starts_with(root)) {
                scan(&path, &mut snapshot);
                self.0.insert(path);
            }
        }
        snapshot
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot::new();
        for root in &self.0 {
            scan(root, &mut snapshot);
        }
        snapshot
    }
}

fn scan(path: &Path, snapshot: &mut Snapshot) {
    let Ok(meta) = fs::metadata(path) else {
        return;
    };
    if meta.is_dir() {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            // Editors keep swap files and state in hidden entries.
            if !entry.file_name().to_string_lossy().starts_with('.') {
                scan(&entry.path(), snapshot);
            }
        }
    } else {
        snapshot.insert(path.to_owned(), (meta.modified().ok(), meta.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_additions_and_removals_change_the_snapshot() {
        let root = std::env::temp_dir().join(format!("fused-watch-{}", std::process::id()));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/a"), "1").unwrap();
        let mut watcher = Watcher::default();
        let first = watcher.add([root.join("src")]);
        assert_eq!(first.len(), 1);
        assert_eq!(watcher.snapshot(), first);
        assert!(watcher.add([root.join("src/a")]).is_empty());
        fs::write(root.join("src/a"), "22").unwrap();
        let edited = watcher.snapshot();
        assert_ne!(edited, first);
        fs::write(root.join("src/b"), "").unwrap();
        fs::write(root.join("src/.b.swp"), "").unwrap();
        assert_eq!(watcher.snapshot().len(), 2);
        fs::remove_file(root.join("src/b")).unwrap();
        assert_eq!(watcher.snapshot(), edited);
        fs::remove_dir_all(root).unwrap();
    }
}
