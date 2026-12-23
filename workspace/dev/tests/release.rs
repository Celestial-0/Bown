use std::{fs, process::Command};

#[test]
fn refuses_to_reuse_a_release_directory() {
    let output = tempfile::tempdir().unwrap();
    let marker = output.path().join("prior.crate");
    fs::write(&marker, b"previous package").unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_release-check"))
        .arg(output.path())
        .output()
        .unwrap();

    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("new release directory"));
    assert_eq!(fs::read(marker).unwrap(), b"previous package");
    assert_eq!(fs::read_dir(output.path()).unwrap().count(), 1);
}
