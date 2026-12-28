use super::EXPECTED_BOWN_VERSION;
use crate::support::{
    assert_no_owned_staging_dirs, create_junction, fixture, run_init, run_package, sparse_file,
};
use std::fs;
use std::process::Command;

#[test]
fn init_rejects_an_oversized_executable_before_publishing_config() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    let file = sparse_file(&fixture.source, 2 * 1024 * 1024 * 1024 + 1);
    std::io::Write::write_all(&mut &file, &fixture.executable).unwrap();
    drop(file);
    let result = run_init(&fixture, &[]);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("2 GiB"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!fixture.config.exists());
    assert_no_owned_staging_dirs(&fixture.project);
}

#[test]
fn init_rejects_output_locators_with_a_trailing_separator_or_dot_without_repair() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    for suffix in ["/", "/.", "/.."] {
        let config = format!("{}{suffix}", fixture.config.display());
        let result = run_init(&fixture, &["--config", &config]);
        assert!(!result.status.success(), "silently repaired {config}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("configuration file"));
        assert!(!fixture.config.exists());
    }
    for config in [
        fixture.project.join("release build.").join("config.toml"),
        fixture.project.join("release build ").join("config.toml"),
    ] {
        let result = run_init(&fixture, &["--config", config.to_str().unwrap()]);
        assert!(
            !result.status.success(),
            "silently repaired {}",
            config.display()
        );
        assert!(!fixture.project.join("release build/config.toml").exists());
    }
}

#[test]
fn init_never_overwrites_existing_valid_malformed_empty_directory_or_reparse_config() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    assert!(run_init(&fixture, &[]).status.success());
    let valid = fs::read(&fixture.config).unwrap();
    for bytes in [valid, b"not a TOML config".to_vec(), Vec::new()] {
        fs::write(&fixture.config, &bytes).unwrap();
        let result = run_init(&fixture, &[]);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("configuration file already exists")
        );
        assert_eq!(fs::read(&fixture.config).unwrap(), bytes);
        assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
        assert_no_owned_staging_dirs(&fixture.project);
    }
    fs::remove_file(&fixture.config).unwrap();
    fs::create_dir(&fixture.config).unwrap();
    fs::write(fixture.config.join("keep"), b"directory content").unwrap();
    assert!(!run_init(&fixture, &[]).status.success());
    assert_eq!(
        fs::read(fixture.config.join("keep")).unwrap(),
        b"directory content"
    );
    fs::remove_file(fixture.config.join("keep")).unwrap();
    fs::remove_dir(&fixture.config).unwrap();
    let external = fixture.area.path().join("existing target");
    fs::create_dir(&external).unwrap();
    fs::write(external.join("keep"), b"reparse target content").unwrap();
    create_junction(&fixture.config, &external);
    assert!(!run_init(&fixture, &[]).status.success());
    assert_eq!(
        fs::read(external.join("keep")).unwrap(),
        b"reparse target content"
    );
    assert_eq!(fs::read_dir(&external).unwrap().count(), 1);
    assert_no_owned_staging_dirs(&fixture.project);
}

#[test]
fn init_rejects_invalid_identity_target_and_mapping_inputs_without_creating_config() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    let long_source = (0..7)
        .map(|_| "a".repeat(150))
        .collect::<Vec<_>>()
        .join("/");
    let long_destination = format!("{}/{}", "a".repeat(120), "b".repeat(120));
    let long_component = "a".repeat(181);
    let long_version = format!("1.2.3+{}", "a".repeat(129));
    let long_name = "a".repeat(65);
    let cases = [
        ("--name", "", "application name"),
        ("--name", " Demo", "application name"),
        ("--name", "Demo ", "application name"),
        ("--name", "café", "application name"),
        ("--name", "...", "application name"),
        ("--name", &long_name, "application name"),
        ("--app-version", "release-next", "application version"),
        ("--app-version", &long_version, "128 bytes"),
        ("--target", "aarch64-pc-windows-msvc", "unsupported target"),
        ("--executable", "", "source path must not be empty"),
        ("--executable", "../outside.exe", "'..'"),
        ("--executable", "release build/../fixture.exe", "'..'"),
        ("--executable", "release build/./fixture.exe", "'.'"),
        ("--executable", "/absolute.exe", "relative path"),
        ("--executable", "C:/absolute.exe", "relative path"),
        ("--executable", "C:relative.exe", "relative path"),
        ("--executable", "//server/share/file.exe", "relative path"),
        (
            "--executable",
            r"release build\fixture café.exe",
            "relative path",
        ),
        ("--executable", "release build//fixture café.exe", "empty"),
        (
            "--executable",
            "release build/fixture café.exe:stream",
            "invalid executable source",
        ),
        ("--executable", "CON.exe", "reserved Windows"),
        ("--executable", "trailing.", "dot or space"),
        ("--executable", "trailing ", "dot or space"),
        ("--executable", "bad?file", "Windows naming"),
        ("--executable", &long_source, "1024 UTF-8"),
        ("--destination", "../escape.exe", "'..'"),
        ("--destination", "C:/escape.exe", "relative path"),
        ("--destination", "café.exe", "ASCII"),
        ("--destination", "NUL.exe", "reserved Windows"),
        ("--destination", "a//file.exe", "empty"),
        ("--destination", "file.exe:stream", "relative path"),
        ("--destination", &long_component, "180 UTF-8"),
        ("--destination", &long_destination, "240 UTF-8"),
    ];
    fs::write(fixture.project.join("keep.txt"), b"unrelated file").unwrap();
    for (flag, value, expected) in cases {
        let result = run_init(&fixture, &[flag, value]);
        assert!(!result.status.success(), "accepted {flag} {value:?}");
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(message.contains(expected), "{flag} {value:?}: {message}");
        assert!(!fixture.config.exists());
        assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
        assert_eq!(
            fs::read(fixture.project.join("keep.txt")).unwrap(),
            b"unrelated file"
        );
        assert_no_owned_staging_dirs(&fixture.project);
    }
    let invalid_source = run_init(
        &fixture,
        &["--executable", "release build/fixture café.exe:stream"],
    );
    let message = String::from_utf8_lossy(&invalid_source.stderr);
    assert!(message.contains("invalid executable source"), "{message}");
    assert!(
        message.contains("source path must be a relative"),
        "{message}"
    );
    let invalid_destination = run_init(&fixture, &["--destination", "café.exe"]);
    let message = String::from_utf8_lossy(&invalid_destination.stderr);
    assert!(
        message.contains("invalid executable archive destination"),
        "{message}"
    );
    assert!(message.contains("--destination"), "{message}");
}

#[test]
fn init_rejects_missing_nonregular_reparse_and_invalid_pe_executables() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    fs::create_dir(fixture.project.join("directory.exe")).unwrap();
    let external = fixture.area.path().join("external inputs");
    fs::create_dir(&external).unwrap();
    fs::write(external.join("app.exe"), &fixture.executable).unwrap();
    create_junction(&fixture.project.join("linked"), &external);
    for (source, expected) in [
        ("missing.exe", "cannot read declared input"),
        ("directory.exe", "not a regular file"),
        ("linked/app.exe", "reparse point"),
    ] {
        let result = run_init(&fixture, &["--executable", source]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(expected));
        assert!(!fixture.config.exists());
    }
    for bytes in [b"not a PE".to_vec(), {
        let mut x86 = fixture.executable.clone();
        x86[132..134].copy_from_slice(&0x014c_u16.to_le_bytes());
        x86
    }] {
        fs::write(&fixture.source, &bytes).unwrap();
        let result = run_init(&fixture, &[]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("invalid prebuilt executable"));
        assert!(!fixture.config.exists());
        assert_eq!(fs::read(&fixture.source).unwrap(), bytes);
    }
    assert_eq!(
        fs::read(external.join("app.exe")).unwrap(),
        fixture.executable
    );
    assert_no_owned_staging_dirs(&fixture.project);
}

#[test]
fn init_rejects_missing_file_and_reparse_configuration_parents() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    fs::write(fixture.project.join("parent-file"), b"not a directory").unwrap();
    let alias = fixture.area.path().join("config junction");
    create_junction(&alias, &fixture.project);
    for config in [
        fixture.project.join("missing/bown.toml"),
        fixture.project.join("parent-file/bown.toml"),
        alias.join("bown-release.toml"),
        fixture.project.join("NUL.toml"),
        fixture.project.join("trailing.toml "),
    ] {
        let result = run_init(&fixture, &["--config", config.to_str().unwrap()]);
        assert!(!result.status.success(), "accepted {}", config.display());
        assert!(!fixture.config.exists());
        assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
        assert_eq!(
            fs::read(fixture.project.join("parent-file")).unwrap(),
            b"not a directory"
        );
        assert_no_owned_staging_dirs(&fixture.project);
    }
}

#[test]
fn init_leaves_no_config_or_owned_material_when_staging_is_denied() {
    assert_init_denied(
        "(AD)",
        "cannot create private configuration staging directory beside output",
        |project| {
            // Adding a file still works. Only adding a subdirectory must fail.
            let file = project.join("control.txt");
            fs::write(&file, b"control").unwrap();
            fs::remove_file(file).unwrap();
            fs::create_dir(project.join("control"))
        },
    );
}

#[test]
fn init_leaves_no_config_or_owned_material_when_publication_is_denied() {
    assert_init_denied("(WD)", "cannot publish configuration file", |project| {
        // The staging directory and its contents must still be writable.
        let stage = tempfile::tempdir_in(project).unwrap();
        let file = stage.path().join("control.txt");
        fs::write(&file, b"control").unwrap();
        fs::rename(file, project.join("control.toml"))
    });
}

fn assert_init_denied(
    rights: &str,
    expected: &str,
    probe: impl FnOnce(&std::path::Path) -> std::io::Result<()>,
) {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    let other_stage = fixture.project.join(".bown-stage-another-owner");
    fs::create_dir(&other_stage).unwrap();
    fs::write(other_stage.join("keep"), b"other owner's file").unwrap();

    // Give the test and CLI user a known set of rights on this disposable project.
    // Only the parent gets the denial. Staging must be able to write its files.
    let user = Command::new("whoami.exe")
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .unwrap();
    assert!(user.status.success(), "{user:?}");
    let row = String::from_utf8_lossy(&user.stdout);
    let (_, sid) = row.trim().rsplit_once(',').expect("whoami user and SID");
    let sid = sid.trim_matches('"');
    assert!(sid.starts_with("S-1-"), "expected a Windows user SID");
    let deny = Command::new("icacls.exe")
        .arg(&fixture.project)
        .args(["/inheritance:r", "/grant:r", &format!("*{sid}:(OI)(CI)(F)")])
        .args(["/deny", &format!("*{sid}:{rights}")])
        .output()
        .unwrap();
    assert!(deny.status.success(), "{deny:?}");
    let Err(denial) = probe(&fixture.project) else {
        panic!("fixture still permits the operation denied by {rights}: {deny:?}");
    };
    assert_eq!(denial.raw_os_error(), Some(5), "{rights}: {denial}");

    let result = run_init(&fixture, &[]);
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let message = String::from_utf8_lossy(&result.stderr);
    assert!(message.contains(expected), "{message}");
    assert!(message.contains("(os error 5)"), "{message}");
    assert!(
        !message.contains("temporary material may remain"),
        "{message}"
    );
    assert!(!fixture.config.try_exists().unwrap());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_eq!(
        fs::read(other_stage.join("keep")).unwrap(),
        b"other owner's file"
    );
    assert_eq!(fs::read_dir(&fixture.project).unwrap().count(), 2);
    fixture.area.close().unwrap();
}

#[test]
fn concurrent_initializations_preserve_the_single_complete_winning_config() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let workers = (0..8)
        .map(|index| {
            let config = fixture.config.clone();
            let cwd = fixture.unrelated.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let result = Command::new(crate::support::executable())
                    .args([
                        "init",
                        "--name",
                        &format!("Winner {index}"),
                        "--app-version",
                        "1.2.3",
                        "--executable",
                        "release build/fixture café.exe",
                        "--destination",
                        "Demo App.exe",
                        "--config",
                        config.to_str().unwrap(),
                    ])
                    .current_dir(cwd)
                    .output()
                    .unwrap();
                (index, result)
            })
        })
        .collect::<Vec<_>>();
    let results = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    let winners = results
        .iter()
        .filter(|(_, result)| result.status.success())
        .collect::<Vec<_>>();
    assert_eq!(winners.len(), 1);
    for (_, result) in results
        .iter()
        .filter(|(_, result)| !result.status.success())
    {
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(
            message.contains("already exists") || message.contains("without replacing"),
            "{message}"
        );
    }
    let config_bytes = fs::read(&fixture.config).unwrap();
    let result = run_package(&fixture);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.output.join("inventory.json")).unwrap()).unwrap();
    assert_eq!(
        inventory["application"]["name"],
        format!("Winner {}", winners[0].0)
    );
    assert!(!run_init(&fixture, &[]).status.success());
    assert_eq!(fs::read(&fixture.config).unwrap(), config_bytes);
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(&fixture.project);
}

#[test]
fn init_defaults_target_and_archive_filename_without_cargo_discovery_or_builds() {
    let mut fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    fixture.config = fixture.project.join("release café 日本語.toml");
    fs::rename(
        &fixture.source,
        fixture.project.join("release build/Demo.exe"),
    )
    .unwrap();
    fs::write(
        fixture.project.join("Cargo.toml"),
        b"intentionally invalid Cargo metadata",
    )
    .unwrap();
    fs::write(
        fixture.project.join("build.rs"),
        b"compile_error!(\"must not build\");",
    )
    .unwrap();
    let result = Command::new(crate::support::executable())
        .args([
            "init",
            "--name",
            "Demo App",
            "--app-version",
            "2.0.0-beta.1+local",
            "--executable",
            "release build/Demo.exe",
            "--config",
            "../Project café with spaces/release café 日本語.toml",
        ])
        .env("PATH", "")
        .current_dir(&fixture.unrelated)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = Command::new(crate::support::executable())
        .args([
            "package",
            "--config",
            fixture.config.to_str().unwrap(),
            "--output",
            fixture.output.to_str().unwrap(),
        ])
        .env("PATH", "")
        .current_dir(fixture.area.path())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.output.join("inventory.json")).unwrap()).unwrap();
    assert_eq!(inventory["target"], "x86_64-pc-windows-msvc");
    assert_eq!(inventory["executable"], "Demo.exe");
    assert_eq!(inventory["application"]["version"], "2.0.0-beta.1+local");
    assert_eq!(inventory["producer"]["name"], "bown");
    assert_eq!(inventory["producer"]["version"], EXPECTED_BOWN_VERSION);
    assert_eq!(
        fs::read(fixture.project.join("Cargo.toml")).unwrap(),
        b"intentionally invalid Cargo metadata"
    );
    assert_eq!(fs::read_dir(&fixture.project).unwrap().count(), 4);
    assert_eq!(
        fs::read(fixture.project.join("release build/Demo.exe")).unwrap(),
        fixture.executable
    );
}

#[test]
fn init_serializes_literal_source_punctuation_and_requires_explicit_ascii_destination() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    let source = "release build/literal'''#café.exe";
    fs::rename(&fixture.source, fixture.project.join(source)).unwrap();
    let without_destination = Command::new(crate::support::executable())
        .args([
            "init",
            "--name",
            "Demo App",
            "--app-version",
            "1.2.3",
            "--executable",
            source,
            "--config",
            fixture.config.to_str().unwrap(),
        ])
        .current_dir(&fixture.unrelated)
        .output()
        .unwrap();
    assert!(!without_destination.status.success());
    assert!(String::from_utf8_lossy(&without_destination.stderr).contains("--destination"));
    assert!(!fixture.config.exists());
    let result = run_init(
        &fixture,
        &["--executable", source, "--destination", "bin/Demo.exe"],
    );
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = run_package(&fixture);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut zip =
        zip::ZipArchive::new(fs::File::open(fixture.output.join("candidate.zip")).unwrap())
            .unwrap();
    let mut entry = zip.by_index(0).unwrap();
    assert_eq!(entry.name(), "bin/Demo.exe");
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
    assert_eq!(bytes, fixture.executable);
    assert_eq!(
        fs::read(fixture.project.join(source)).unwrap(),
        fixture.executable
    );
}
