use crate::support::{assert_no_owned_staging_dirs, fixture, run_command, run_package};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn closed_pipe() -> Stdio {
    let (reader, writer) = io::pipe().unwrap();
    // Close the sole reader before spawning: no child write can win a race.
    drop(reader);
    writer.into()
}

fn snapshot(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    fn visit(root: &Path, directory: &Path, entries: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if entry.file_type().unwrap().is_dir() {
                entries.push((relative, None));
                visit(root, &path, entries);
            } else {
                entries.push((relative, Some(fs::read(path).unwrap())));
            }
        }
    }
    let mut entries = Vec::new();
    visit(root, root, &mut entries);
    entries.sort();
    entries
}

#[test]
fn closed_stdout_after_verification_returns_controlled_failure_without_mutation() {
    let fixture = fixture();
    let packaged = run_package(&fixture);
    assert!(packaged.status.success(), "{packaged:?}");
    let before = snapshot(fixture.area.path());
    let result = Command::new(crate::support::executable())
        .args([
            "verify",
            "--inventory",
            fixture.output.join("inventory.json").to_str().unwrap(),
        ])
        .current_dir(&fixture.unrelated)
        .stdout(closed_pipe())
        .stderr(Stdio::piped())
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(!diagnostic.contains("panicked"), "{diagnostic}");
    assert!(
        diagnostic.contains("verification succeeded"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("could not be written"), "{diagnostic}");
    assert_eq!(snapshot(fixture.area.path()), before);
}

#[test]
fn closed_stderr_on_operation_failure_preserves_controlled_status_and_candidate() {
    let fixture = fixture();
    let packaged = run_package(&fixture);
    assert!(packaged.status.success(), "{packaged:?}");
    let before = snapshot(fixture.area.path());
    let missing = fixture.output.join("missing.json");
    let arguments = ["verify", "--inventory", missing.to_str().unwrap()];
    let control = run_command(&arguments, &fixture.unrelated);
    assert_eq!(control.status.code(), Some(2), "{control:?}");
    let diagnostic = String::from_utf8_lossy(&control.stderr);
    assert!(diagnostic.contains("inventory"), "{diagnostic}");
    assert!(diagnostic.contains("missing.json"), "{diagnostic}");

    let result = Command::new(crate::support::executable())
        .args(arguments)
        .current_dir(&fixture.unrelated)
        .stdout(Stdio::piped())
        .stderr(closed_pipe())
        .output()
        .unwrap();

    // Panic output is unavailable with stderr closed; exact status catches 101.
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert!(!String::from_utf8_lossy(&result.stdout).contains("panicked"));
    assert_eq!(snapshot(fixture.area.path()), before);
}

#[test]
fn closed_stderr_on_argument_failure_preserves_controlled_status_and_candidate() {
    let fixture = fixture();
    let packaged = run_package(&fixture);
    assert!(packaged.status.success(), "{packaged:?}");
    let before = snapshot(fixture.area.path());
    for arguments in [
        vec!["unsupported"],
        vec!["verify"],
        vec!["init"],
        Vec::new(),
    ] {
        let control = run_command(&arguments, &fixture.unrelated);
        assert_eq!(control.status.code(), Some(2), "{control:?}");
        assert!(control.stdout.is_empty(), "{control:?}");
        assert!(
            String::from_utf8_lossy(&control.stderr).contains("Usage:"),
            "{control:?}"
        );

        let result = Command::new(crate::support::executable())
            .args(&arguments)
            .current_dir(&fixture.unrelated)
            .stdout(Stdio::piped())
            .stderr(closed_pipe())
            .output()
            .unwrap();

        assert_eq!(result.status.code(), Some(2), "{arguments:?}: {result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert_eq!(snapshot(fixture.area.path()), before);
    }
}

#[test]
fn closed_stdout_on_explicit_help_and_version_returns_controlled_failure() {
    let fixture = fixture();
    let before = snapshot(fixture.area.path());
    for arguments in [
        vec!["--help"],
        vec!["-h"],
        vec!["--version"],
        vec!["-V"],
        vec!["help"],
        vec!["init", "--help"],
        vec!["package", "--help"],
        vec!["verify", "--help"],
    ] {
        let control = run_command(&arguments, &fixture.unrelated);
        assert!(control.status.success(), "{arguments:?}: {control:?}");
        assert!(!control.stdout.is_empty(), "{control:?}");
        assert!(control.stderr.is_empty(), "{control:?}");

        let result = Command::new(crate::support::executable())
            .args(&arguments)
            .current_dir(&fixture.unrelated)
            .stdout(closed_pipe())
            .stderr(Stdio::piped())
            .output()
            .unwrap();

        assert_eq!(result.status.code(), Some(2), "{arguments:?}: {result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        let diagnostic = String::from_utf8_lossy(&result.stderr);
        assert!(!diagnostic.contains("panicked"), "{diagnostic}");
        assert!(diagnostic.starts_with("error:"), "{diagnostic}");
        assert_eq!(snapshot(fixture.area.path()), before);
    }
}

#[test]
fn both_closed_streams_preserve_controlled_status_without_recursive_diagnostics() {
    let fixture = fixture();
    let packaged = run_package(&fixture);
    assert!(packaged.status.success(), "{packaged:?}");
    let before = snapshot(fixture.area.path());
    let inventory = fixture.output.join("inventory.json");
    let missing = fixture.output.join("missing.json");
    for arguments in [
        vec!["verify", "--inventory", inventory.to_str().unwrap()],
        vec!["verify", "--inventory", missing.to_str().unwrap()],
        vec!["unsupported"],
        vec!["--help"],
        vec!["--version"],
    ] {
        let result = Command::new(crate::support::executable())
            .args(&arguments)
            .current_dir(&fixture.unrelated)
            .stdout(closed_pipe())
            .stderr(closed_pipe())
            .output()
            .unwrap();

        assert_eq!(result.status.code(), Some(2), "{arguments:?}: {result:?}");
        assert_eq!(snapshot(fixture.area.path()), before);
    }
}

#[test]
fn unused_closed_stderr_does_not_fail_successful_verification_or_help() {
    let fixture = fixture();
    let packaged = run_package(&fixture);
    assert!(packaged.status.success(), "{packaged:?}");
    let before = snapshot(fixture.area.path());
    let inventory = fixture.output.join("inventory.json");
    for arguments in [
        vec!["verify", "--inventory", inventory.to_str().unwrap()],
        vec!["--help"],
        vec!["--version"],
    ] {
        let control = run_command(&arguments, &fixture.unrelated);
        assert!(control.status.success(), "{control:?}");
        let result = Command::new(crate::support::executable())
            .args(&arguments)
            .current_dir(&fixture.unrelated)
            .stdout(Stdio::piped())
            .stderr(closed_pipe())
            .output()
            .unwrap();

        assert!(result.status.success(), "{arguments:?}: {result:?}");
        assert_eq!(result.stdout, control.stdout);
        assert_eq!(snapshot(fixture.area.path()), before);
    }
}

#[test]
fn closed_stdout_after_initialization_keeps_the_usable_committed_configuration() {
    let fixture = fixture();
    let mut expected = snapshot(fixture.area.path());
    // The diagnostic names the resolved file even if the caller includes `.`.
    let config = fixture.project.join(".").join("created-release.toml");
    let result = Command::new(crate::support::executable())
        .args([
            "init",
            "--config",
            config.to_str().unwrap(),
            "--name",
            "Committed app",
            "--app-version",
            "1.2.3",
            "--executable",
            "release build/fixture café.exe",
            "--destination",
            "Committed.exe",
        ])
        .current_dir(&fixture.unrelated)
        .stdout(closed_pipe())
        .stderr(Stdio::piped())
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(!diagnostic.contains("panicked"), "{diagnostic}");
    let committed_config = fs::canonicalize(&config).unwrap();
    for expected in [
        "configuration was created",
        committed_config.to_str().unwrap(),
        "no need to retry initialization",
    ] {
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
    expected.push((
        config.strip_prefix(fixture.area.path()).unwrap().into(),
        Some(fs::read(&config).unwrap()),
    ));
    expected.sort();
    assert_eq!(snapshot(fixture.area.path()), expected);
    assert_no_owned_staging_dirs(&fixture.project);

    let packaged = run_command(
        &[
            "package",
            "--config",
            config.to_str().unwrap(),
            "--output",
            fixture.output.to_str().unwrap(),
        ],
        &fixture.unrelated,
    );
    assert!(packaged.status.success(), "{packaged:?}");
}

#[test]
fn closed_stdout_after_packaging_keeps_the_complete_verifiable_candidate() {
    let fixture = fixture();
    let mut expected = snapshot(fixture.area.path());
    let result = Command::new(crate::support::executable())
        .args([
            "package",
            "--config",
            fixture.config.to_str().unwrap(),
            "--output",
            fixture.output.to_str().unwrap(),
        ])
        .current_dir(&fixture.unrelated)
        .stdout(closed_pipe())
        .stderr(Stdio::piped())
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(2), "{result:?}");
    let diagnostic = String::from_utf8_lossy(&result.stderr);
    assert!(!diagnostic.contains("panicked"), "{diagnostic}");
    for expected in ["candidate was created", "candidate.zip", "inventory.json"] {
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
    expected.push((
        fixture
            .output
            .strip_prefix(fixture.area.path())
            .unwrap()
            .into(),
        None,
    ));
    for filename in ["candidate.zip", "inventory.json"] {
        let path = fixture.output.join(filename);
        expected.push((
            path.strip_prefix(fixture.area.path()).unwrap().into(),
            Some(fs::read(&path).unwrap()),
        ));
    }
    expected.sort();
    assert_eq!(snapshot(fixture.area.path()), expected);
    assert_no_owned_staging_dirs(fixture.area.path());
    let verified = run_command(
        &[
            "verify",
            "--inventory",
            fixture.output.join("inventory.json").to_str().unwrap(),
        ],
        &fixture.unrelated,
    );
    assert!(verified.status.success(), "{verified:?}");
    assert_eq!(snapshot(fixture.area.path()), expected);
}
