use super::release_input::PackageFixture;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::LazyLock;

// Cargo only sets CARGO_BIN_EXE_* for binaries in the test's own package.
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
    init_command(fixture, options)
        .output()
        .expect("run bown init")
}

pub(crate) fn init_command(fixture: &PackageFixture, options: &[&str]) -> Command {
    let mut arguments = vec![
        ["--name", "Demo App"],
        ["--app-version", "1.2.3"],
        ["--executable", "release build/fixture café.exe"],
        ["--destination", "Demo App.exe"],
        ["--config", fixture.config.to_str().unwrap()],
    ];
    let (pairs, trailing) = options.as_chunks::<2>();
    assert!(trailing.is_empty(), "expected init option/value pairs");
    for &pair in pairs {
        if let Some(argument) = arguments.iter_mut().find(|arg| arg[0] == pair[0]) {
            *argument = pair;
        } else {
            arguments.push(pair);
        }
    }
    let mut command = Command::new(executable());
    command
        .arg("init")
        .args(arguments.as_flattened())
        .current_dir(&fixture.unrelated);
    command
}

pub(crate) fn run_package(fixture: &PackageFixture) -> Output {
    package_command(fixture, &fixture.config)
        .output()
        .expect("run bown package")
}

pub(crate) fn package_command(fixture: &PackageFixture, config: &Path) -> Command {
    let mut command = Command::new(executable());
    command
        .args(["package", "--config"])
        .arg(config)
        .arg("--output")
        .arg(&fixture.output)
        .current_dir(&fixture.unrelated);
    command
}

pub(crate) fn assert_single_winner(prepare: impl Fn(usize) -> Command) -> usize {
    let commands: [_; 8] = std::array::from_fn(prepare);
    let start = &std::sync::Barrier::new(commands.len());
    let results = std::thread::scope(|scope| {
        commands
            .map(|mut command| {
                scope.spawn(move || {
                    start.wait();
                    command.output().unwrap()
                })
            })
            .map(|worker| worker.join().unwrap())
    });
    let mut winner = None;
    for (index, result) in results.into_iter().enumerate() {
        if result.status.success() {
            assert!(
                winner.replace(index).is_none(),
                "multiple writers succeeded"
            );
        } else {
            assert_eq!(result.status.code(), Some(2), "{result:?}");
            let message = String::from_utf8_lossy(&result.stderr);
            assert!(
                message.contains("already exists") || message.contains("without replacing"),
                "{message}"
            );
        }
    }
    winner.expect("one writer must succeed")
}
