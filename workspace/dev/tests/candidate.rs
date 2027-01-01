#[allow(dead_code)]
#[path = "support/process.rs"]
mod process;
#[allow(dead_code)]
#[path = "support/release_input.rs"]
mod release_input;

use serde_json::Value;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .unwrap()
}

const TAMPER: &str = "release archive SHA-256 does not match its inventory";
const LEGACY: &str = "unknown field `hull_version`";

fn checked_candidate() -> release_input::PackageFixture {
    let fixture = release_input::fixture();
    let run = &fixture.output;
    let result = Command::new(env!("CARGO_BIN_EXE_candidate"))
        .args([process::executable(), &fixture.source, run])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let evidence = run.join("Evidence");
    let candidate = run.join("Candidate");
    let legacy = run.join("Rejected legacy inventory");
    let original = fs::read_to_string(candidate.join("inventory.json")).unwrap();
    let mut bytes = fs::read(candidate.join("candidate.zip")).unwrap();
    assert!(fs::read(legacy.join("candidate.zip")).unwrap() == bytes);
    assert!(
        fs::read_to_string(evidence.join("verify-legacy-control.stdout.txt"))
            .unwrap()
            .contains("recorded integrity matches")
    );
    let changed = fs::read_to_string(legacy.join("inventory.json")).unwrap();
    assert_eq!(
        changed.replacen("\n  \"hull_version\": \"0.0.2\",", "", 1),
        original
    );
    assert_eq!(
        json(&legacy.join("inventory.json"))["hull_version"],
        "0.0.2"
    );
    *bytes.last_mut().unwrap() ^= 1;
    assert!(fs::read(run.join("Tampered/candidate.zip")).unwrap() == bytes);
    assert_eq!(
        fs::read_to_string(run.join("Tampered/inventory.json")).unwrap(),
        original
    );
    for (branch, message) in [("tampered", TAMPER), ("legacy", LEGACY)] {
        let stderr =
            fs::read_to_string(evidence.join(format!("verify-{branch}.stderr.txt"))).unwrap();
        assert!(stderr.contains(message));
        assert_eq!(
            fs::read_to_string(evidence.join(format!("verify-{branch}.txt"))).unwrap(),
            stderr
        );
    }
    let checks = json(&evidence.join("checks.json"));
    for key in [
        "tamperedArchiveRejected",
        "legacyInventoryRejected",
        "independentZipHashesMatch",
        "repeatedPackagingIdentical",
    ] {
        assert_eq!(checks[key], true);
    }
    assert_eq!(checks["payloadCount"], 6);
    let version = Command::new(process::executable())
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(
        checks["producer"],
        String::from_utf8(version.stdout).unwrap().trim()
    );
    assert_eq!(checks["nativeLaunch"], "separate check required");
    assert_eq!(checks["runDirectory"], run.to_str().unwrap());
    let timestamp = checks["timestampUtc"].as_str().unwrap();
    let pattern: String = timestamp
        .chars()
        .map(|c| if c.is_ascii_digit() { '#' } else { c })
        .collect();
    assert_eq!(pattern, "####-##-##T##:##:##.###Z");
    let hashes = json(&evidence.join("hashes.json"));
    let hashes = hashes.as_array().unwrap();
    assert_eq!(hashes.len(), 5);
    for entry in hashes {
        let data = fs::read(entry["path"].as_str().unwrap()).unwrap();
        assert_eq!(entry["sizeBytes"], data.len());
        assert_eq!(entry["sha256"], release_input::digest(&data));
    }
    fixture
}

#[test]
fn repeated_candidate_preserves_all_six_sources_and_records_evidence() {
    let fixture = release_input::fixture();
    let exe = std::env::var_os("FIXTURE_EXE")
        .map(PathBuf::from)
        .unwrap_or(fixture.source);
    let run = fixture.output;
    let bown = process::executable();
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/windows-gpui-fixture");
    let inputs = [
        ("bown-gpui-fixture.exe", exe.clone()),
        (
            "resources/runtime-marker.svg",
            sources.join("resources/runtime-marker.svg"),
        ),
        ("LICENSE-MIT", sources.join("LICENSE-MIT")),
        ("LICENSE-APACHE", sources.join("LICENSE-APACHE")),
        (
            "THIRD-PARTY-NOTICES.txt",
            sources.join("THIRD-PARTY-NOTICES.txt"),
        ),
        (
            "RUST-THIRD-PARTY.html",
            sources.join("RUST-THIRD-PARTY.html"),
        ),
    ]
    .map(|(name, path)| (name, fs::read(&path).unwrap(), path));
    let original_cli = fs::read(bown).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_candidate"))
        .args([bown, &exe, &run])
        .current_dir(&fixture.unrelated)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(fs::read(bown).unwrap() == original_cli);
    let candidate = run.join("Candidate");
    let inventory = json(&candidate.join("inventory.json"));
    assert_eq!(inventory["payload"].as_array().unwrap().len(), 6);
    let mut zip =
        zip::ZipArchive::new(fs::File::open(candidate.join("candidate.zip")).unwrap()).unwrap();
    assert_eq!(zip.len(), 6);
    for (name, original, path) in inputs {
        assert!(
            fs::read(path).unwrap() == original,
            "source changed: {name}"
        );
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        assert!(bytes == original, "archive differs: {name}");
        assert!(fs::read(run.join("Extracted").join(name)).unwrap() == original);
        let entry = inventory["payload"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["path"] == name)
            .unwrap();
        assert_eq!(entry["size_bytes"], original.len());
        assert_eq!(entry["sha256"], release_input::digest(&original));
    }
    for name in ["candidate.zip", "inventory.json"] {
        assert!(
            fs::read(candidate.join(name)).unwrap()
                == fs::read(run.join("Repeat").join(name)).unwrap()
        );
    }
    let evidence = run.join("Evidence");
    assert_eq!(
        fs::read_to_string(evidence.join("zip-file-list.txt"))
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        zip.file_names().collect::<Vec<_>>()
    );
    for name in [
        "version",
        "init",
        "package",
        "verify",
        "package-repeat",
        "verify-repeat",
    ] {
        let stdout = fs::read(evidence.join(format!("{name}.stdout.txt"))).unwrap();
        assert!(!stdout.is_empty());
        assert!(
            fs::read(evidence.join(format!("{name}.stderr.txt")))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            fs::read(evidence.join(format!("{name}.txt"))).unwrap(),
            stdout
        );
    }
}

#[test]
fn existing_run_directory_is_preserved() {
    let fixture = release_input::fixture();
    let run = fixture.output;
    fs::create_dir(&run).unwrap();
    let sentinel = run.join("unrelated.txt");
    fs::write(&sentinel, b"preserve existing evidence").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_candidate"))
        .args([process::executable(), &fixture.source, &run])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Refusing to overwrite"));
    assert_eq!(fs::read(sentinel).unwrap(), b"preserve existing evidence");
    assert_eq!(fs::read_dir(run).unwrap().count(), 1);
}

#[test]
fn failed_controls_or_unrelated_rejections_never_publish_success_evidence() {
    let prepared = checked_candidate();
    let proxy = prepared.area.path().join("bown fault proxy.exe");
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "tests/support/candidate_proxy.rs", "-o"])
            .arg(&proxy)
            .status()
            .unwrap()
            .success()
    );
    let check = |branch: &str, fault: &str| {
        let fixture = release_input::fixture();
        let run = fixture.output;
        let result = Command::new(env!("CARGO_BIN_EXE_candidate"))
            .args([&proxy, &fixture.source, &run])
            .env("REAL_BOWN", process::executable())
            .env("PREPARED_RUN", &prepared.output)
            .env("BRANCH", branch)
            .env("FAULT", fault)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(!result.status.success(), "{branch} {fault}");
        let evidence = run.join("Evidence");
        assert!(!evidence.join("checks.json").exists());
        assert!(!evidence.join("hashes.json").exists());
        assert_eq!(
            fs::read_to_string(run.join("Unrelated working directory/injected"))
                .unwrap_or_default(),
            fault,
            "{error}"
        );
        let stderr =
            fs::read_to_string(evidence.join(format!("verify-{branch}.stderr.txt"))).unwrap();
        match (branch, fault) {
            ("legacy-control", _) => {
                assert!(error.contains("verify-legacy-control failed with exit 2"));
                assert!(
                    json(&run.join("Rejected legacy inventory/inventory.json"))
                        .get("hull_version")
                        .is_none()
                );
            }
            ("tampered", "missing") => {
                assert!(
                    stderr.contains("invalid release archive file: path component does not exist:")
                );
                assert!(stderr.contains("candidate.zip"));
            }
            ("legacy", "missing") => {
                assert!(stderr.contains(LEGACY));
                assert!(!run.join("Rejected legacy inventory/candidate.zip").exists());
            }
            ("legacy", "changed") => {
                assert!(stderr.contains(LEGACY));
                assert!(error.contains("archive changed during its rejection check"));
            }
            ("legacy", "accept") => {
                assert!(error.contains("expected exit 2, got 0"));
                assert!(
                    fs::read_to_string(evidence.join("verify-legacy.stdout.txt"))
                        .unwrap()
                        .contains("recorded integrity matches")
                );
            }
            (_, "0" | "1" | "7" | "101") => assert!(
                error.contains(&format!("expected exit 2, got {fault}")),
                "{error}"
            ),
            _ => {
                assert!(
                    error.contains("stderr did not contain expected diagnostic"),
                    "{error}"
                );
                if fault == "unrelated" {
                    assert!(stderr.contains("(os error 5)"));
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for branch in ["tampered", "legacy"] {
            scope.spawn(move || {
                for fault in ["0", "1", "7", "101", "missing"] {
                    check(branch, fault);
                }
            });
            scope.spawn(move || {
                for fault in ["unrelated", "wrong", "stdout", "empty", "case"] {
                    check(branch, fault);
                }
            });
        }
        check("legacy-control", "unrelated");
        check("legacy", "changed");
        check("legacy", "accept");
    });
}
