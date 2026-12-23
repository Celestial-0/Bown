// SPDX-License-Identifier: MIT OR Apache-2.0
use std::env;
use std::path;
use std::process::{Command, ExitCode};

const USAGE: &str =
    "Usage: native-launch EXE WORKING_DIR NEW_EVIDENCE_DIR [--expect-missing-resource]";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("native-launch: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut paths = Vec::new();
    let mut expect_missing = false;
    for arg in env::args_os().skip(1) {
        if arg == "--expect-missing-resource" && !expect_missing {
            expect_missing = true;
        } else if arg.is_empty() || arg.as_encoded_bytes().starts_with(b"-") {
            return Err(USAGE.into());
        } else {
            paths.push(path::absolute(arg).map_err(|error| error.to_string())?);
        }
    }
    let [exe, working, evidence] = paths.as_slice() else {
        return Err(USAGE.into());
    };
    if !exe.is_file() {
        return Err(format!("expected an executable file: {}", exe.display()));
    }
    if !working.is_dir() {
        return Err(format!(
            "expected a working directory: {}",
            working.display()
        ));
    }
    if !cfg!(windows) {
        return Err("native qualification requires Windows".into());
    }
    std::fs::create_dir(evidence).map_err(|error| {
        format!(
            "cannot create new evidence directory {}: {error}",
            evidence.display()
        )
    })?;

    // Keep the Win32 window and its owning process together in the adapter.
    let mut adapter = Command::new("pwsh.exe");
    adapter
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/native_launch.ps1"
        ))
        .args([exe, working, evidence]);
    if expect_missing {
        adapter.arg("-ExpectMissingResource");
    }
    let status = adapter
        .status()
        .map_err(|error| format!("cannot run pwsh.exe: {error}"))?;
    if !status.success() {
        return Err(format!("native qualification failed ({status})"));
    }
    Ok(())
}
