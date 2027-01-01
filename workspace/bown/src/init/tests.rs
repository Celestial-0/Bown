use super::*;
#[cfg(windows)]
use crate::native::hold_directory_against_deletion;
use std::fs;

fn options(area: &std::path::Path) -> InitOptions {
    #[cfg(not(windows))]
    fs::write(area.join("app.exe"), crate::test_pe::executable()).unwrap();
    #[cfg(windows)]
    fs::copy(std::env::current_exe().unwrap(), area.join("app.exe")).unwrap();
    InitOptions {
        config_path: area.join("release.toml"),
        name: "Committed app".into(),
        app_version: "1.2.3".into(),
        executable: "app.exe".into(),
        destination: None,
        target: "x86_64-pc-windows-msvc".into(),
    }
}

#[cfg(windows)]
#[test]
fn committed_configuration_survives_real_wrapper_cleanup_failure_and_receipt_drop() {
    let area = tempfile::tempdir().unwrap();
    let options = options(area.path());
    let final_path = fs::canonicalize(area.path()).unwrap().join("release.toml");
    let source = fs::read(area.path().join("app.exe")).unwrap();
    let mut held = None;
    let receipt = prepare(options)
        .unwrap()
        .commit_with(|wrapper| {
            held = Some(hold_directory_against_deletion(wrapper));
        })
        .expect("file commitment succeeds even when wrapper cleanup fails");
    assert_eq!(receipt.config_path, final_path);
    let warning = receipt.cleanup_warning.as_ref().expect("cleanup warning");
    assert_eq!(warning.action, "remove staging directory");
    assert!(warning.cause.raw_os_error().is_some());
    let wrapper = warning.path.clone();
    assert_eq!(wrapper.parent(), final_path.parent());
    assert!(wrapper.is_dir());
    assert_eq!(fs::read_dir(&wrapper).unwrap().count(), 0);
    let bytes = fs::read(&final_path).unwrap();
    let config = Configuration::parse_toml(&fs::read_to_string(&final_path).unwrap()).unwrap();
    assert_eq!(config.application_name(), "Committed app");
    assert_eq!(config.application_version(), "1.2.3");
    assert_eq!(config.executable().source().as_str(), "app.exe");
    drop(receipt);
    assert_eq!(fs::read(&final_path).unwrap(), bytes);
    drop(held);
    fs::remove_dir(&wrapper).unwrap();
    assert_eq!(fs::read(final_path).unwrap(), bytes);
    assert_eq!(fs::read(area.path().join("app.exe")).unwrap(), source);
}

#[cfg(windows)]
#[test]
fn late_configuration_winner_and_abort_failure_preserve_both_native_causes() {
    let area = tempfile::tempdir().unwrap();
    let options = options(area.path());
    let final_path = options.config_path.clone();
    let source = fs::read(area.path().join("app.exe")).unwrap();
    let prepared = prepare(options).unwrap();
    let other = area.path().join(".bown-stage-another-owner");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("keep"), b"other owner's bytes").unwrap();
    let mut held = None;
    let error = prepared
        .commit_with(|wrapper| {
            held = Some(hold_directory_against_deletion(wrapper));
            fs::write(&final_path, b"late competing configuration").unwrap();
        })
        .unwrap_err();
    let failure = error
        .downcast_ref::<crate::OperationFailure>()
        .expect("primary and abort failure remain structured");
    assert!(matches!(
        failure
            .primary
            .downcast_ref::<std::io::Error>()
            .unwrap()
            .raw_os_error(),
        Some(80 | 183)
    ));
    assert!(format!("{:#}", failure.primary).contains("cannot publish configuration file"));
    assert_eq!(failure.cleanup.action, "remove staging directory");
    assert!(failure.cleanup.cause.raw_os_error().is_some());
    let wrapper = failure.cleanup.path.clone();
    assert!(wrapper.is_dir());
    assert_eq!(fs::read_dir(&wrapper).unwrap().count(), 0);
    assert_eq!(
        fs::read(&final_path).unwrap(),
        b"late competing configuration"
    );
    assert_eq!(fs::read(area.path().join("app.exe")).unwrap(), source);
    assert_eq!(
        fs::read(other.join("keep")).unwrap(),
        b"other owner's bytes"
    );
    drop(error);
    drop(held);
    fs::remove_dir(wrapper).unwrap();
    assert_eq!(
        fs::read(final_path).unwrap(),
        b"late competing configuration"
    );
}

#[test]
fn late_configuration_winner_survives_and_staging_is_removed() {
    let area = tempfile::tempdir().unwrap();
    let options = options(area.path());
    let destination = options.config_path.clone();
    let error = prepare(options)
        .unwrap()
        .commit_with(|_| {
            fs::write(&destination, b"winner").unwrap();
        })
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(destination).unwrap(), b"winner");
    assert_eq!(fs::read_dir(area.path()).unwrap().count(), 2);
}
