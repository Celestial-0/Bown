use super::EXPECTED_BOWN_VERSION;
use crate::support::bown;

fn successful_stdout(args: &[&str]) -> String {
    let output = bown(args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn help_describes_the_toolkit_platforms_and_commands() {
    let description = format!(
        "Bown is a command-line toolkit for GPUI developers.\n\n\
         Bown {EXPECTED_BOWN_VERSION} supports Windows x64 and Linux x64 release inputs. \
         It packages prebuilt applications into unsigned ZIP archives and verifies their contents offline.\n\n"
    );
    let short = successful_stdout(&["-h"]);
    let help = successful_stdout(&["--help"]);
    assert!(short.starts_with(&description), "-h: {short}");
    assert!(help.starts_with(&description), "--help: {help}");
    assert!(help.contains("List each runtime file in the configuration file"));
    assert!(!help.contains("Runtime-file mappings, initialization"));
    for command in ["init", "package", "verify"] {
        assert!(help.contains(&format!("\n  {command} ")));
        assert!(help.contains(&format!("`bown {command}`")));
    }
    assert!(!help.contains("Initialization, signing"));
    assert!(!help.contains("\n  sign "));
    assert!(!help.contains("\n  ship "));

    let init_help = successful_stdout(&["init", "--help"]);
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
    assert!(init_help.contains("x86_64-pc-windows-msvc"));
    assert!(init_help.contains("x86_64-unknown-linux-gnu"));

    assert!(successful_stdout(&["package", "--help"]).contains("--config"));

    let verify_help = successful_stdout(&["verify", "--help"]);
    for flag in [
        "--inventory",
        "--signature",
        "--allowed-signers",
        "--principal",
        "--revoked-keys",
        "--expect",
        "--imports",
    ] {
        assert!(verify_help.contains(flag), "{verify_help}");
    }
    assert!(verify_help.contains("Unavailable for Linux candidates"));
    assert!(verify_help.contains("relative to the executable"));
}

#[test]
fn version_matches_the_workspace() {
    assert_eq!(
        successful_stdout(&["--version"]),
        format!("bown {EXPECTED_BOWN_VERSION}\n")
    );
}

#[test]
fn invalid_commands_and_missing_arguments_are_usage_errors() {
    for command in ["unsupported", "sign", "ship"] {
        let unknown = bown(&[command]);
        assert_eq!(unknown.status.code(), Some(2), "{command}: {unknown:?}");
        assert!(unknown.stdout.is_empty());
        assert!(String::from_utf8_lossy(&unknown.stderr).contains("subcommand"));
    }
    let missing = bown(&["init"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(missing.stdout.is_empty());
    for required in ["--config", "--name", "--app-version", "--executable"] {
        assert!(String::from_utf8_lossy(&missing.stderr).contains(required));
    }
}
