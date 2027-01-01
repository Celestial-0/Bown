use crate::support::{
    PackageFixture, SnapshotEntry, assert_no_owned_staging_dirs, executable, fixture, run_command,
    run_package, snapshot,
};
use std::fs;
use std::io;
use std::process::{Command, Output, Stdio};

fn closed_pipe() -> Stdio {
    let (reader, writer) = io::pipe().unwrap();
    // Closing the reader after spawn would race the first write.
    drop(reader);
    writer.into()
}

fn packaged_fixture() -> PackageFixture {
    let fixture = fixture();
    let packaged = run_package(&fixture);
    assert!(packaged.status.success(), "{packaged:?}");
    fixture
}

fn run_with_streams(
    fixture: &PackageFixture,
    args: &[&str],
    stdout: Stdio,
    stderr: Stdio,
) -> Output {
    Command::new(executable())
        .args(args)
        .current_dir(&fixture.unrelated)
        .stdout(stdout)
        .stderr(stderr)
        .output()
        .unwrap()
}

#[test]
fn closed_stdout_after_verification_returns_controlled_failure_without_mutation() {
    let fixture = packaged_fixture();
    let before = snapshot(fixture.area.path());
    let result = run_with_streams(
        &fixture,
        &[
            "verify",
            "--inventory",
            fixture.output.join("inventory.json").to_str().unwrap(),
        ],
        closed_pipe(),
        Stdio::piped(),
    );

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
    let fixture = packaged_fixture();
    let before = snapshot(fixture.area.path());
    let missing = fixture.output.join("missing.json");
    let arguments = ["verify", "--inventory", missing.to_str().unwrap()];
    let control = run_command(&arguments, &fixture.unrelated);
    assert_eq!(control.status.code(), Some(2), "{control:?}");
    let diagnostic = String::from_utf8_lossy(&control.stderr);
    assert!(diagnostic.contains("inventory"), "{diagnostic}");
    assert!(diagnostic.contains("missing.json"), "{diagnostic}");

    let result = run_with_streams(&fixture, &arguments, Stdio::piped(), closed_pipe());

    // Panic output is unavailable with stderr closed; exact status catches 101.
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    assert_eq!(snapshot(fixture.area.path()), before);
}

#[test]
fn closed_stderr_on_argument_failure_preserves_controlled_status_and_candidate() {
    let fixture = packaged_fixture();
    let before = snapshot(fixture.area.path());
    let cases: &[&[&str]] = &[&["unsupported"], &["verify"], &["init"], &[]];
    for &arguments in cases {
        let control = run_command(arguments, &fixture.unrelated);
        assert_eq!(control.status.code(), Some(2), "{control:?}");
        assert!(control.stdout.is_empty(), "{control:?}");
        assert!(
            String::from_utf8_lossy(&control.stderr).contains("Usage:"),
            "{control:?}"
        );

        let result = run_with_streams(&fixture, arguments, Stdio::piped(), closed_pipe());

        assert_eq!(result.status.code(), Some(2), "{arguments:?}: {result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        assert_eq!(snapshot(fixture.area.path()), before);
    }
}

#[test]
fn closed_stdout_on_explicit_help_and_version_returns_controlled_failure() {
    let fixture = fixture();
    let before = snapshot(fixture.area.path());
    let cases: &[&[&str]] = &[
        &["--help"],
        &["-h"],
        &["--version"],
        &["-V"],
        &["help"],
        &["init", "--help"],
        &["package", "--help"],
        &["verify", "--help"],
    ];
    for &arguments in cases {
        let control = run_command(arguments, &fixture.unrelated);
        assert!(control.status.success(), "{arguments:?}: {control:?}");
        assert!(!control.stdout.is_empty(), "{control:?}");
        assert!(control.stderr.is_empty(), "{control:?}");

        let result = run_with_streams(&fixture, arguments, closed_pipe(), Stdio::piped());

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
    let fixture = packaged_fixture();
    let before = snapshot(fixture.area.path());
    let inventory = fixture.output.join("inventory.json");
    let missing = fixture.output.join("missing.json");
    let cases: &[&[&str]] = &[
        &["verify", "--inventory", inventory.to_str().unwrap()],
        &["verify", "--inventory", missing.to_str().unwrap()],
        &["unsupported"],
        &["--help"],
        &["--version"],
    ];
    for &arguments in cases {
        let result = run_with_streams(&fixture, arguments, closed_pipe(), closed_pipe());

        assert_eq!(result.status.code(), Some(2), "{arguments:?}: {result:?}");
        assert_eq!(snapshot(fixture.area.path()), before);
    }
}

#[test]
fn unused_closed_stderr_does_not_fail_successful_verification_or_help() {
    let fixture = packaged_fixture();
    let before = snapshot(fixture.area.path());
    let inventory = fixture.output.join("inventory.json");
    let cases: &[&[&str]] = &[
        &["verify", "--inventory", inventory.to_str().unwrap()],
        &["--help"],
        &["--version"],
    ];
    for &arguments in cases {
        let control = run_command(arguments, &fixture.unrelated);
        assert!(control.status.success(), "{control:?}");
        let result = run_with_streams(&fixture, arguments, Stdio::piped(), closed_pipe());

        assert!(result.status.success(), "{arguments:?}: {result:?}");
        assert_eq!(result.stdout, control.stdout);
        assert_eq!(snapshot(fixture.area.path()), before);
    }
}

#[test]
fn closed_stdout_after_initialization_keeps_the_usable_committed_configuration() {
    let fixture = fixture();
    let mut expected = snapshot(fixture.area.path());
    let config = fixture.project.join(".").join("created-release.toml");
    let result = run_with_streams(
        &fixture,
        &[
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
        ],
        closed_pipe(),
        Stdio::piped(),
    );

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
        SnapshotEntry::File(fs::read(&config).unwrap()),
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
    let result = run_with_streams(
        &fixture,
        &[
            "package",
            "--config",
            fixture.config.to_str().unwrap(),
            "--output",
            fixture.output.to_str().unwrap(),
        ],
        closed_pipe(),
        Stdio::piped(),
    );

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
        SnapshotEntry::Directory,
    ));
    for filename in ["candidate.zip", "inventory.json"] {
        let path = fixture.output.join(filename);
        expected.push((
            path.strip_prefix(fixture.area.path()).unwrap().into(),
            SnapshotEntry::File(fs::read(&path).unwrap()),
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
