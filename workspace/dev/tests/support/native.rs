use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

#[cfg(unix)]
pub(crate) fn create_directory_link(link: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(windows)]
pub(crate) fn create_directory_link(link: &Path, target: &Path) {
    let result = Command::new("cmd.exe")
        .args([
            "/C",
            "mklink",
            "/J",
            link.to_str().unwrap(),
            target.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

pub(crate) fn assert_no_owned_staging_dirs(parent: &Path) {
    for entry in fs::read_dir(parent).unwrap() {
        let name = entry.unwrap().file_name();
        assert!(!name.to_string_lossy().starts_with(".bown-stage-"));
    }
}

#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum SnapshotEntry {
    Directory,
    File(Vec<u8>),
    Symlink(OsString),
}

pub(crate) type Snapshot = Vec<(PathBuf, SnapshotEntry)>;

pub(crate) fn snapshot(root: &Path) -> Snapshot {
    fn visit(root: &Path, directory: &Path, entries: &mut Snapshot) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            let kind = entry.file_type().unwrap();
            let contents = if kind.is_symlink() {
                SnapshotEntry::Symlink(fs::read_link(&path).unwrap().into_os_string())
            } else if kind.is_dir() {
                visit(root, &path, entries);
                SnapshotEntry::Directory
            } else {
                assert!(kind.is_file(), "unexpected special file: {path:?}");
                SnapshotEntry::File(fs::read(&path).unwrap())
            };
            entries.push((relative, contents));
        }
    }
    let mut entries = Vec::new();
    visit(root, root, &mut entries);
    entries.sort_unstable();
    entries
}
