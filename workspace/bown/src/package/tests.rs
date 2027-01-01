use super::*;

#[test]
fn configuration_stream_checks_utf8_in_the_probe_before_size() {
    use std::io;

    let full = || io::repeat(b' ').take(CONFIG_MAX_BYTES);
    let text = read_config_text(full()).unwrap();
    assert_eq!(text.len() as u64, CONFIG_MAX_BYTES);

    let error = read_config_text(full().chain(&b" "[..])).unwrap_err();
    assert_eq!(error.to_string(), "configuration exceeds 1 MiB");

    // The single probe byte splits an otherwise valid UTF-8 character.
    let error = read_config_text(full().chain("é".as_bytes())).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::InvalidData
    );
}

struct Fixture {
    area: tempfile::TempDir,
    source: PathBuf,
    config: PathBuf,
    output: PathBuf,
    executable: Vec<u8>,
}

fn fixture() -> Fixture {
    let area = tempfile::tempdir().unwrap();
    let input = area.path().join("input");
    fs::create_dir(&input).unwrap();
    let executable = crate::test_pe::executable();
    let source = input.join("app.exe");
    fs::write(&source, &executable).unwrap();
    let config = input.join("release.toml");
    fs::write(
        &config,
        r#"schema_version = 1
target = "x86_64-pc-windows-msvc"
[application]
name = "Demo App"
version = "1.2.3"
[executable]
source = "app.exe"
destination = "Demo App.exe"
"#,
    )
    .unwrap();
    let output = area.path().join("candidate");
    Fixture {
        area,
        source,
        config,
        output,
        executable,
    }
}

#[test]
fn real_commit_preserves_a_late_winner_and_cleans_only_owned_staging() {
    let fixture = fixture();
    let unrelated = fixture.area.path().join(".bown-stage-another-owner");
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("keep"), b"unrelated bytes").unwrap();
    let prepared = prepare(&fixture.config, &fixture.output).unwrap();
    let winner = fixture.output.clone();
    let error = prepared
        .commit_with(move |_| {
            fs::create_dir(&winner).unwrap();
            fs::write(winner.join("winner"), b"late winner").unwrap();
        })
        .unwrap_err();

    assert!(
        error
            .downcast_ref::<std::io::Error>()
            .unwrap()
            .raw_os_error()
            .is_some()
    );
    assert_eq!(
        fs::read(fixture.output.join("winner")).unwrap(),
        b"late winner"
    );
    assert_eq!(fs::read_dir(&fixture.output).unwrap().count(), 1);
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_eq!(
        fs::read(unrelated.join("keep")).unwrap(),
        b"unrelated bytes"
    );
    assert_eq!(fs::read_dir(fixture.area.path()).unwrap().count(), 3);
}

#[cfg(windows)]
#[test]
fn real_failed_commit_preserves_independent_primary_and_cleanup_causes() {
    use crate::OperationFailure;
    use crate::native::hold_directory_against_deletion;
    use std::error::Error;

    let fixture = fixture();
    let prepared = prepare(&fixture.config, &fixture.output).unwrap();
    let mut obstruction = None;
    let error = prepared
        .commit_with(|owned| {
            obstruction = Some((owned.to_path_buf(), hold_directory_against_deletion(owned)));
        })
        .unwrap_err();

    let failure = error
        .downcast_ref::<OperationFailure>()
        .expect("structured dual failure");
    let (owned, held) = obstruction.unwrap();
    let primary = failure
        .primary
        .downcast_ref::<std::io::Error>()
        .expect("native move IO cause");
    assert!(matches!(primary.raw_os_error(), Some(5 | 32)));
    let cleanup = failure
        .cleanup
        .source()
        .unwrap()
        .downcast_ref::<std::io::Error>()
        .expect("independent cleanup IO cause");
    assert!(matches!(cleanup.raw_os_error(), Some(5 | 32)));
    assert_eq!(failure.cleanup.path, owned);
    assert_eq!(failure.cleanup.action, "remove staging directory");
    let diagnostic = format!("{error:#}");
    assert!(diagnostic.contains(&owned.display().to_string()));
    assert!(diagnostic.contains("temporary material may remain"));
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert!(owned.is_dir());
    drop(held);
    fs::remove_dir_all(owned).unwrap();
}

#[test]
fn abandoning_prepared_output_cleans_staging_and_receipt_drop_preserves_committed_bytes() {
    let fixture = fixture();
    let prepared = prepare(&fixture.config, &fixture.output).unwrap();
    assert!(!fixture.output.exists());
    drop(prepared);
    assert_eq!(fs::read_dir(fixture.area.path()).unwrap().count(), 1);
    let receipt = package(&fixture.config, &fixture.output).unwrap();
    let archive = fs::read(&receipt.archive_path).unwrap();
    let inventory = fs::read(&receipt.inventory_path).unwrap();
    drop(receipt);
    assert_eq!(
        fs::read(fixture.output.join(ARCHIVE_FILE)).unwrap(),
        archive
    );
    assert_eq!(
        fs::read(fixture.output.join(INVENTORY_FILE)).unwrap(),
        inventory
    );
    assert_eq!(fs::read_dir(&fixture.output).unwrap().count(), 2);
    assert_eq!(fs::read_dir(fixture.area.path()).unwrap().count(), 2);
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
}

#[test]
fn even_an_empty_late_directory_wins_and_staging_is_removed() {
    let fixture = fixture();
    let error = prepare(&fixture.config, &fixture.output)
        .unwrap()
        .commit_with(|_| fs::create_dir(&fixture.output).unwrap())
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_dir(fixture.output).unwrap().count(), 0);
    assert_eq!(fs::read_dir(fixture.area.path()).unwrap().count(), 2);
}
