use super::*;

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
    let mut executable = vec![0_u8; 512];
    executable[..2].copy_from_slice(b"MZ");
    executable[0x3c..0x40].copy_from_slice(&128_u32.to_le_bytes());
    executable[128..132].copy_from_slice(b"PE\0\0");
    executable[132..134].copy_from_slice(&0x8664_u16.to_le_bytes());
    executable[134..136].copy_from_slice(&1_u16.to_le_bytes());
    executable[148..150].copy_from_slice(&240_u16.to_le_bytes());
    executable[150..152].copy_from_slice(&2_u16.to_le_bytes());
    executable[152..154].copy_from_slice(&0x20b_u16.to_le_bytes());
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

#[test]
fn real_failed_commit_preserves_independent_primary_and_cleanup_causes() {
    use crate::OperationFailure;
    use std::cell::RefCell;
    use std::error::Error;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::rc::Rc;

    let fixture = fixture();
    let prepared = prepare(&fixture.config, &fixture.output).unwrap();
    let obstruction = Rc::new(RefCell::new(None));
    let held = obstruction.clone();
    let error = prepared
        .commit_with(move |owned| {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(0x0200_0000)
                .share_mode(0x0000_0003)
                .open(owned)
                .unwrap();
            *held.borrow_mut() = Some((owned.to_path_buf(), file));
        })
        .unwrap_err();

    let failure = error
        .downcast_ref::<OperationFailure>()
        .expect("structured dual failure");
    let owned = obstruction.borrow().as_ref().unwrap().0.clone();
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
    drop(obstruction.borrow_mut().take());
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
