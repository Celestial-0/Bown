use super::EXPECTED_BOWN_VERSION;
use crate::support::bown;

#[test]
fn short_and_long_help_describe_the_toolkit_and_its_supported_platform() {
    let description = format!(
        "Bown is a command-line toolkit for GPUI developers.\n\n\
         Bown {EXPECTED_BOWN_VERSION} supports Windows x64 only. \
         It packages prebuilt applications into unsigned ZIP archives and verifies their contents offline.\n\n"
    );
    for flag in ["-h", "--help"] {
        let output = bown(&[flag]);
        assert!(output.status.success());
        let help = String::from_utf8_lossy(&output.stdout);
        assert!(help.starts_with(&description), "{flag}: {help}");
    }
}

#[test]
fn version_and_help_describe_the_current_supported_commands() {
    let version = bown(&["--version"]);
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8_lossy(&version.stdout),
        format!("bown {EXPECTED_BOWN_VERSION}\n")
    );
    assert!(version.stderr.is_empty());

    let help = bown(&["--help"]);
    assert!(help.status.success());
    assert!(help.stderr.is_empty());
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(help.contains("\n  package "));
    assert!(help.contains("List each runtime file in the configuration file"));
    assert!(!help.contains("Runtime-file mappings, initialization"));
    assert!(help.contains("\n  verify "));
    assert!(help.contains("\n  init "));
    for command in ["init", "package", "verify"] {
        assert!(help.contains(&format!("`bown {command}`")));
    }
    assert!(!help.contains("Initialization, signing"));
    assert!(!help.contains("\n  sign "));
    assert!(!help.contains("\n  ship "));

    let init_help = bown(&["init", "--help"]);
    assert!(init_help.status.success());
    let init_help = String::from_utf8_lossy(&init_help.stdout);
    for flag in [
        "--config",
        "--name",
        "--app-version",
        "--executable",
        "--destination",
        "--target",
    ] {
        assert!(init_help.contains(flag));
    }
    assert!(init_help.contains("relative to the configuration directory"));
    assert!(init_help.contains("independent of the Bown version"));

    let package_help = bown(&["package", "--help"]);
    assert!(package_help.status.success());
    assert!(String::from_utf8_lossy(&package_help.stdout).contains("--config"));

    let verify_help = bown(&["verify", "--help"]);
    assert!(verify_help.status.success());
    assert!(String::from_utf8_lossy(&verify_help.stdout).contains("--inventory"));

    let unknown = bown(&["unsupported"]);
    assert!(!unknown.status.success());
    assert_eq!(unknown.status.code(), Some(2));
    assert!(unknown.stdout.is_empty());
    assert!(String::from_utf8_lossy(&unknown.stderr).contains("subcommand"));
    for unsupported in ["sign", "ship"] {
        assert!(!bown(&[unsupported]).status.success());
    }
    let missing = bown(&["init"]);
    assert!(!missing.status.success());
    assert_eq!(missing.status.code(), Some(2));
    assert!(missing.stdout.is_empty());
    for required in ["--config", "--name", "--app-version", "--executable"] {
        assert!(String::from_utf8_lossy(&missing.stderr).contains(required));
    }
}
