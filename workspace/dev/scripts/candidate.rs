use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf, absolute};
use std::process::Command;
use zip::ZipArchive;

mod product;

const EXECUTABLE: &str = "bown-gpui-fixture.exe";
const SIDECARS: [&str; 5] = [
    "resources/runtime-marker.svg",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "THIRD-PARTY-NOTICES.txt",
    "RUST-THIRD-PARTY.html",
];
const FILES: [&str; 2] = ["candidate.zip", "inventory.json"];

struct Checks {
    bown: PathBuf,
    working: PathBuf,
    evidence: PathBuf,
}

impl Checks {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.bown);
        command.current_dir(&self.working);
        command
    }

    fn invoke(&self, name: &str, command: &mut Command) -> Result<()> {
        self.check(name, command, None)
    }

    fn check(&self, name: &str, command: &mut Command, rejection: Option<&str>) -> Result<()> {
        let result = command
            .output()
            .with_context(|| format!("Running {name}"))?;
        fs::write(
            self.evidence.join(format!("{name}.stdout.txt")),
            &result.stdout,
        )?;
        fs::write(
            self.evidence.join(format!("{name}.stderr.txt")),
            &result.stderr,
        )?;
        let mut transcript = result.stdout;
        transcript.extend_from_slice(&result.stderr);
        fs::write(self.evidence.join(format!("{name}.txt")), &transcript)?;
        io::stdout().write_all(&transcript)?;
        let code = result.status.code().unwrap_or(-1);
        if let Some(message) = rejection {
            ensure!(code == 2, "{name} expected exit 2, got {code}");
            ensure!(
                String::from_utf8_lossy(&result.stderr).contains(message),
                "{name} stderr did not contain expected diagnostic '{message}'"
            );
        } else {
            ensure!(code == 0, "{name} failed with exit {code}");
        }
        Ok(())
    }

    fn package(&self, config: &Path, output: &Path, suffix: &str) -> Result<()> {
        self.invoke(
            &format!("package{suffix}"),
            self.command()
                .args(["package", "--config"])
                .arg(config)
                .arg("--output")
                .arg(output),
        )?;
        self.verify(&format!("verify{suffix}"), output, None)
    }

    fn verify(&self, name: &str, dir: &Path, rejection: Option<&str>) -> Result<()> {
        self.check(
            name,
            self.command()
                .args(["verify", "--inventory"])
                .arg(dir.join("inventory.json")),
            rejection,
        )
    }
}

fn copy_candidate(run: &Path, name: &str) -> Result<PathBuf> {
    let dir = run.join(name);
    fs::create_dir(&dir)?;
    for file in FILES {
        fs::copy(run.join("Candidate").join(file), dir.join(file))?;
    }
    Ok(dir)
}

fn check_rejections(
    checks: &Checks,
    run: &Path,
    mut original: String,
    archive_hash: &str,
) -> Result<()> {
    let tampered = copy_candidate(run, "Tampered")?;
    {
        let mut file = File::options()
            .read(true)
            .write(true)
            .open(tampered.join("candidate.zip"))?;
        let mut last = [0];
        file.seek(SeekFrom::End(-1))?;
        file.read_exact(&mut last)?;
        file.seek(SeekFrom::End(-1))?;
        file.write_all(&[last[0] ^ 1])?;
    }
    checks.verify(
        "verify-tampered",
        &tampered,
        Some("release archive SHA-256 does not match its inventory"),
    )?;
    let legacy = copy_candidate(run, "Rejected legacy inventory")?;
    let archive = legacy.join("candidate.zip");
    checks.verify("verify-legacy-control", &legacy, None)?;
    // Isolate the legacy field by preserving every other byte.
    ensure!(original.starts_with('{'), "Expected a JSON object");
    original.insert_str(1, "\n  \"hull_version\": \"0.0.2\",");
    fs::write(legacy.join("inventory.json"), original)?;
    ensure!(
        digest(&archive)? == archive_hash,
        "Legacy fixture archive differs from the valid candidate"
    );
    checks.verify(
        "verify-legacy",
        &legacy,
        Some("unknown field `hull_version`"),
    )?;
    ensure!(
        digest(&archive)? == archive_hash,
        "Legacy fixture archive changed during its rejection check"
    );
    Ok(())
}

fn timestamp_utc() -> String {
    let t = time::OffsetDateTime::now_utc();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year(),
        t.month() as u8,
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        t.millisecond()
    )
}

fn reader(path: &Path) -> Result<BufReader<File>> {
    File::open(path)
        .map(BufReader::new)
        .with_context(|| format!("Reading {}", path.display()))
}

fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut reader(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn identical(mut first: impl BufRead, mut repeat: impl BufRead) -> io::Result<bool> {
    loop {
        let a = first.fill_buf()?;
        let b = repeat.fill_buf()?;
        let count = a.len().min(b.len());
        if count == 0 {
            return Ok(a.len() == b.len());
        }
        if a[..count] != b[..count] {
            return Ok(false);
        }
        first.consume(count);
        repeat.consume(count);
    }
}

fn check_payloads(
    run: &Path,
    sources: &[(&str, PathBuf)],
    inventory: &Value,
    version: &str,
) -> Result<()> {
    ensure!(
        inventory["schema_version"] == 1
            && inventory["producer"]["name"] == "bown"
            && inventory["producer"]["version"] == version,
        "Expected schema-1 Bown {version} producer identity"
    );
    let payload = inventory["payload"].as_array().context("Missing payload")?;
    let mut zip = ZipArchive::new(File::open(run.join("Candidate/candidate.zip"))?)?;
    ensure!(
        payload.len() == sources.len() && zip.len() == sources.len(),
        "Expected six inventory and ZIP payloads"
    );
    let mut list = File::create(run.join("Evidence/zip-file-list.txt"))?;
    for name in zip.file_names() {
        writeln!(list, "{name}")?;
    }
    let extracted = run.join("Extracted");
    fs::create_dir_all(extracted.join("resources"))?;
    // Archive entry names are untrusted.
    for (name, source) in sources {
        let record = payload
            .iter()
            .find(|p| p["path"] == *name)
            .with_context(|| format!("Missing payload {name}"))?;
        let mut entry = zip.by_name(name)?;
        ensure!(
            record["size_bytes"] == entry.size() && entry.size() == source.metadata()?.len(),
            "ZIP size mismatch: {name}"
        );
        let path = extracted.join(name);
        io::copy(&mut entry, &mut File::create(&path)?)?;
        let sha = digest(&path)?;
        ensure!(
            record["sha256"] == sha && sha == digest(source)?,
            "ZIP payload digest mismatch: {name}"
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [bown, fixture, run] = args.as_slice() else {
        bail!("Usage: candidate BOWN_EXE FIXTURE_EXE NEW_RUN_DIR");
    };
    let bown = absolute(bown)?;
    let fixture = absolute(fixture)?;
    ensure!(
        bown.is_file(),
        "Missing Bown executable: {}",
        bown.display()
    );
    ensure!(
        fixture.is_file(),
        "Missing release input: {}",
        fixture.display()
    );
    let run = absolute(run)?;
    if let Some(parent) = run.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Err(error) = fs::create_dir(&run) {
        if error.kind() == ErrorKind::AlreadyExists {
            bail!("Refusing to overwrite an existing validation directory.");
        }
        return Err(error).context(format!("Creating {}", run.display()));
    }
    let checks = Checks {
        bown,
        working: run.join("Unrelated working directory"),
        evidence: run.join("Evidence"),
    };
    fs::create_dir(&checks.working)?;
    fs::create_dir(&checks.evidence)?;
    let input = run.join("Input");
    fs::create_dir_all(input.join("resources"))?;
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/windows-gpui-fixture");
    let mut sources = vec![(EXECUTABLE, fixture.clone())];
    sources.extend(SIDECARS.map(|name| (name, base.join(name))));
    for (name, path) in &sources {
        fs::copy(path, input.join(name)).with_context(|| format!("Staging {name}"))?;
    }
    let config = input.join("bown-release.toml");
    checks.invoke("version", checks.command().arg("--version"))?;
    checks.invoke(
        "init",
        checks
            .command()
            .args(["init", "--config"])
            .arg(&config)
            .args([
                "--name",
                "Bown GPUI fixture",
                "--app-version",
                "0.1.0",
                "--executable",
                EXECUTABLE,
            ]),
    )?;
    {
        let mut file = File::options().append(true).open(&config)?;
        for name in SIDECARS {
            write!(
                file,
                "\r\n[[files]]\r\nsource = \"{name}\"\r\ndestination = \"{name}\"\r\n"
            )?;
        }
    }
    let candidate = run.join("Candidate");
    let repeat = run.join("Repeat");
    checks.package(&config, &candidate, "")?;
    checks.package(&config, &repeat, "-repeat")?;
    for name in FILES {
        ensure!(
            identical(reader(&candidate.join(name))?, reader(&repeat.join(name))?)?,
            "Repeated packaging changed {name}"
        );
    }
    let inventory_json = fs::read_to_string(candidate.join("inventory.json"))?;
    let inventory: Value = serde_json::from_str(&inventory_json)?;
    let version = product::version()?;
    check_payloads(&run, &sources, &inventory, &version)?;
    let archive_hash = inventory["artifact"]["sha256"]
        .as_str()
        .context("Missing archive digest")?;
    check_rejections(&checks, &run, inventory_json, archive_hash)?;

    let mut hashes = Vec::new();
    for path in [
        &checks.bown,
        &fixture,
        &config,
        &candidate.join("candidate.zip"),
        &candidate.join("inventory.json"),
    ] {
        hashes.push(
            json!({"path": path, "sizeBytes": path.metadata()?.len(), "sha256": digest(path)?}),
        );
    }
    let report = json!({
        "timestampUtc": timestamp_utc(), "producer": format!("bown {version}"), "payloadCount": sources.len(),
        "independentZipHashesMatch": true, "repeatedPackagingIdentical": true,
        "tamperedArchiveRejected": true, "legacyInventoryRejected": true,
        "nativeLaunch": "separate check required", "runDirectory": run,
    });
    fs::write(
        checks.evidence.join("hashes.json"),
        serde_json::to_vec_pretty(&hashes)?,
    )?;
    fs::write(
        checks.evidence.join("checks.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    println!(
        "Candidate checks passed. Fresh local evidence: {}",
        checks.evidence.display()
    );
    Ok(())
}

#[test]
fn comparison_handles_uneven_reads_and_trailing_bytes() {
    let first = || BufReader::with_capacity(2, &b"abcde"[..]);
    assert!(identical(first(), &b"abcde"[..]).unwrap());
    for changed in ["abcdX", "abcd", "abcdef"] {
        assert!(!identical(first(), changed.as_bytes()).unwrap());
    }
}
