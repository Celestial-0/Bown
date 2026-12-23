use std::process::Command;

fn native_launch() -> Command {
    Command::new(env!("CARGO_BIN_EXE_native-launch"))
}

#[test]
fn requires_three_paths_and_rejects_unrecognized_options() {
    for args in [
        vec![],
        vec!["fixture.exe", "."],
        vec!["fixture.exe", ".", "evidence", "--unknown"],
        vec!["fixture.exe", ".", "evidence", "extra"],
    ] {
        let output = native_launch().args(args).output().unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("Usage: native-launch"), "{stderr}");
    }
}

#[test]
fn invalid_inputs_do_not_create_evidence() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("test fixture.exe"), b"inert").unwrap();
    for (exe, working, reason) in [
        ("missing.exe", ".", "executable"),
        (".", ".", "executable"),
        ("test fixture.exe", "missing", "working directory"),
        ("test fixture.exe", "test fixture.exe", "working directory"),
    ] {
        let output = native_launch()
            .current_dir(temp.path())
            .args([exe, working, "new evidence", "--expect-missing-resource"])
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(reason), "{stderr}");
        assert!(!temp.path().join("new evidence").exists());
    }
}

#[cfg(windows)]
#[test]
fn refuses_to_reuse_an_evidence_directory() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("fixture.exe"), b"inert").unwrap();
    let evidence = temp.path().join("prior run");
    std::fs::create_dir(&evidence).unwrap();
    let record = evidence.join("launch.json");
    std::fs::write(&record, b"previous evidence").unwrap();

    let output = native_launch()
        .current_dir(temp.path())
        .args(["fixture.exe", ".", "prior run"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("new evidence directory"), "{stderr}");
    assert_eq!(std::fs::read(&record).unwrap(), b"previous evidence");
    assert_eq!(std::fs::read_dir(evidence).unwrap().count(), 1);
}
