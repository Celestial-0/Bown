use std::fs;
use std::path::Path;
use std::process::Command;

pub(crate) fn create_junction(link: &Path, target: &Path) {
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
