use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, env, fs, path::Path, process::Command};

mod product;

const COPIED_FILES: [&str; 4] = [
    "README.md",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "examples/verify.rs",
];

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    ensure!(args.len() == 1, "usage: release-check NEW_DIRECTORY");
    let output = env::current_dir()?.join(&args[0]);
    fs::create_dir(&output).context("expected a new release directory")?;
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let version = product::version()?;
    let name = format!("bown-{version}");
    let archive = output.join("package").join(format!("{name}.crate"));
    run(Command::new(env!("CARGO"))
        .current_dir(workspace)
        .args(["package", "--locked", "-p", "bown", "--target-dir"])
        .arg(&output))?;

    let product = workspace.join("bown");
    let sources = run_and_capture_stdout(
        Command::new("git")
            .current_dir(&product)
            .args(["ls-files", "-z", "--", "src/*.rs"]),
    )?;
    let listing = run_and_capture_stdout(Command::new("tar").arg("-tf").arg(&archive))?;
    check_file_list(&name, &sources, &listing)?;

    // Install a fresh extraction, independent of Cargo's package verification tree.
    let source = output.join(&name);
    run(Command::new("tar")
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&output))?;
    inspect(&product, &source, &version)?;
    let install = output.join("local");
    run(Command::new(env!("CARGO"))
        .current_dir(&source)
        .args(["install", "--locked", "--path", ".", "--root"])
        .arg(&install)
        .arg("--target-dir")
        .arg(output.join("install-target")))?;
    let exe = install.join(format!("bin/bown{}", env::consts::EXE_SUFFIX));
    let reported = run_and_capture_stdout(Command::new(&exe).arg("--version"))?;
    ensure!(
        reported.trim() == format!("bown {version}"),
        "unexpected version: {reported}"
    );
    for command in ["init", "package", "verify"] {
        run_and_capture_stdout(Command::new(&exe).args([command, "--help"]))?;
    }
    println!(
        "{:x}  {}",
        Sha256::digest(fs::read(&archive)?),
        archive.display()
    );
    println!("Installed {}", exe.display());
    Ok(())
}

fn check_file_list(name: &str, sources: &str, listing: &str) -> Result<()> {
    let metadata = [
        "Cargo.toml",
        "Cargo.toml.orig",
        "Cargo.lock",
        ".cargo_vcs_info.json",
    ];
    let mut expected: BTreeSet<_> = metadata
        .into_iter()
        .chain(COPIED_FILES)
        .chain(sources.split_terminator('\0'))
        .map(|path| format!("{name}/{path}"))
        .collect();
    for path in listing.lines() {
        ensure!(
            expected.remove(path),
            "unexpected or duplicate package file: {path}"
        );
    }
    ensure!(expected.is_empty(), "missing package files: {expected:?}");
    Ok(())
}

fn inspect(product: &Path, source: &Path, version: &str) -> Result<()> {
    let vcs: serde_json::Value =
        serde_json::from_slice(&fs::read(source.join(".cargo_vcs_info.json"))?)?;
    let head = run_and_capture_stdout(
        Command::new("git")
            .current_dir(product)
            .args(["rev-parse", "HEAD"]),
    )?;
    ensure!(
        vcs["path_in_vcs"] == "workspace/bown"
            && vcs["git"]["sha1"] == head.trim()
            && vcs["git"]["dirty"] != true,
        "package differs from the current revision"
    );
    for file in COPIED_FILES {
        ensure!(
            fs::read(product.join(file))? == fs::read(source.join(file))?,
            "mismatched {file}"
        );
    }
    let manifest: toml::Value = toml::from_str(&fs::read_to_string(source.join("Cargo.toml"))?)?;
    let package = &manifest["package"];
    ensure!(
        package["name"].as_str() == Some("bown")
            && package["version"].as_str() == Some(version)
            && package["license"].as_str() == Some("MIT OR Apache-2.0"),
        "unexpected package metadata"
    );
    ensure!(
        !fs::read_to_string(source.join("Cargo.lock"))?.contains("bown-dev"),
        "package contains developer dependencies"
    );
    Ok(())
}

fn run(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {command:?}"))?;
    ensure!(status.success(), "{command:?} failed with {status}");
    Ok(())
}

fn run_and_capture_stdout(command: &mut Command) -> Result<String> {
    let result = command
        .output()
        .with_context(|| format!("running {command:?}"))?;
    ensure!(
        result.status.success(),
        "{command:?} failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(String::from_utf8(result.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unexpected_and_missing_archive_files() {
        let sources = "src/lib.rs\0src/main.rs\0";
        let files = [
            "Cargo.toml",
            "Cargo.toml.orig",
            "Cargo.lock",
            ".cargo_vcs_info.json",
            "README.md",
            "LICENSE-APACHE",
            "LICENSE-MIT",
            "examples/verify.rs",
            "src/lib.rs",
            "src/main.rs",
        ];
        let name = "bown-0.0.2";
        let listing = files.map(|file| format!("{name}/{file}\n")).concat();
        check_file_list(name, sources, &listing).unwrap();

        for file in ["src/main.rs", "examples/verify.rs"] {
            let missing = listing.replace(&format!("{name}/{file}\n"), "");
            let error = check_file_list(name, sources, &missing).unwrap_err();
            assert!(error.to_string().contains(file));
        }
        let extra = format!("{listing}{name}/tools/check.ps1");
        let error = check_file_list(name, sources, &extra).unwrap_err();
        assert!(error.to_string().contains("tools/check.ps1"));
    }
}
