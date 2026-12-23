use super::release_input::PackageFixture;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::LazyLock;

// Cargo only sets CARGO_BIN_EXE_* for binaries in the test's own package.
// Resolve the artifact once, including when the target directory is customized.
pub(crate) fn executable() -> &'static Path {
    static BOWN: LazyLock<PathBuf> = LazyLock::new(|| {
        if let Some(path) = std::env::var_os("BOWN_EXE") {
            let path = PathBuf::from(path);
            assert!(
                path.is_absolute() && path.is_file(),
                "BOWN_EXE must be an absolute file path: {path:?}"
            );
            return path;
        }
        let mut build = Command::new(env!("CARGO"));
        build.args([
            "build",
            "--locked",
            "-p",
            "bown",
            "--bin",
            "bown",
            "--message-format=json-render-diagnostics",
        ]);
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        let output = build.output().expect("build the Bown CLI");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
            .stdout
            .split(|&byte| byte == b'\n')
            .find_map(|line| {
                let message: serde_json::Value = serde_json::from_slice(line).ok()?;
                if message["reason"] == "compiler-artifact" && message["target"]["name"] == "bown" {
                    message["executable"].as_str().map(PathBuf::from)
                } else {
                    None
                }
            })
            .expect("Cargo reported no Bown executable")
    });
    &BOWN
}

pub(crate) fn bown(arguments: &[&str]) -> Output {
    Command::new(executable())
        .args(arguments)
        .output()
        .expect("run compiled bown executable")
}

pub(crate) fn run_command(arguments: &[&str], current_dir: &Path) -> Output {
    Command::new(executable())
        .args(arguments)
        .current_dir(current_dir)
        .output()
        .expect("run bown command")
}

pub(crate) fn run_init(fixture: &PackageFixture, options: &[&str]) -> Output {
    let mut arguments = vec![
        "init",
        "--name",
        "Demo App",
        "--app-version",
        "1.2.3",
        "--executable",
        "release build/fixture café.exe",
        "--destination",
        "Demo App.exe",
        "--config",
        fixture.config.to_str().unwrap(),
    ];
    for pair in options.chunks_exact(2) {
        if let Some(index) = arguments.iter().position(|argument| *argument == pair[0]) {
            arguments[index + 1] = pair[1];
        } else {
            arguments.extend_from_slice(pair);
        }
    }
    run_command(&arguments, &fixture.unrelated)
}

pub(crate) fn run_package(fixture: &PackageFixture) -> Output {
    run_command(
        &[
            "package",
            "--config",
            fixture.config.to_str().unwrap(),
            "--output",
            fixture.output.to_str().unwrap(),
        ],
        &fixture.unrelated,
    )
}
