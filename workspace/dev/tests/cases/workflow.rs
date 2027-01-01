use super::EXPECTED_BOWN_VERSION;
use crate::support::{digest, fixture, run_init, run_package};
use std::fs;
use std::io::Read;
use std::process::Command;
use zip::ZipArchive;

#[test]
fn init_creates_config_that_packages_and_verifies_from_an_unrelated_directory() {
    let fixture = fixture();
    fs::remove_file(&fixture.config).unwrap();
    let result = run_init(&fixture, &[]);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        format!(
            "Initialized release configuration for Demo App 1.2.3:\n  {}\n",
            fs::canonicalize(&fixture.config).unwrap().display()
        )
    );
    assert!(result.stderr.is_empty());
    let generated = fs::read_to_string(&fixture.config).unwrap();
    assert_eq!(
        generated,
        concat!(
            "schema_version = 1\n",
            "target = \"x86_64-pc-windows-msvc\"\n",
            "\n",
            "[application]\n",
            "name = \"Demo App\"\n",
            "version = \"1.2.3\"\n",
            "\n",
            "[executable]\n",
            "source = \"release build/fixture café.exe\"\n",
            "destination = \"Demo App.exe\"\n",
            "\n",
            "# Sources are relative to this configuration's directory; use '/' separators.\n",
            "# Add explicit runtime resources, DLLs and notices as needed. For example:\n",
            "# [[files]]\n",
            "# source = \"release build/resources/marker.svg\"\n",
            "# destination = \"resources/marker.svg\"\n",
            "#\n",
            "# [[files]]\n",
            "# source = \"release build/helper.dll\"\n",
            "# destination = \"helper.dll\"\n",
            "#\n",
            "# [[files]]\n",
            "# source = \"LICENSE-MIT\"\n",
            "# destination = \"LICENSE-MIT\"\n",
        )
    );
    let result = run_package(&fixture);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        format!(
            "Packaged Demo App 1.2.3 for x86_64-pc-windows-msvc as an unsigned ZIP candidate:\n  {}\n  {}\n",
            fs::canonicalize(fixture.output.join("candidate.zip"))
                .unwrap()
                .display(),
            fs::canonicalize(fixture.output.join("inventory.json"))
                .unwrap()
                .display()
        )
    );
    assert!(result.stderr.is_empty());
    let archive_bytes = fs::read(fixture.output.join("candidate.zip")).unwrap();
    assert_eq!(
        digest(&archive_bytes),
        "3bf6cd44ab12f523c24d4b58dea44dd41e7df35c6804de1ee28bcb23d65e3081"
    );
    // Independently authored v1 bytes pin order, indentation and no final newline.
    let historical_inventory = r#"{
  "schema_version": 1,
  "application": {
    "name": "Demo App",
    "version": "1.2.3"
  },
  "target": "x86_64-pc-windows-msvc",
  "artifact": {
    "kind": "zip",
    "filename": "candidate.zip",
    "size_bytes": 634,
    "sha256": "3bf6cd44ab12f523c24d4b58dea44dd41e7df35c6804de1ee28bcb23d65e3081",
    "signed": false
  },
  "executable": "Demo App.exe",
  "payload": [
    {
      "path": "Demo App.exe",
      "size_bytes": 512,
      "sha256": "75d43889224ddd35691a094d66332c08b84ae04407a212bce18e12643d047fd7"
    }
  ],
  "producer": {
    "name": "bown",
    "version": "0.0.2"
  }
}"#;
    let expected = historical_inventory.replacen("0.0.2", EXPECTED_BOWN_VERSION, 1);
    assert_eq!(
        fs::read_to_string(fixture.output.join("inventory.json")).unwrap(),
        expected
    );
    let mut archive = ZipArchive::new(std::io::Cursor::new(archive_bytes)).unwrap();
    assert_eq!(archive.len(), 1);
    let mut entry = archive.by_index(0).unwrap();
    assert_eq!(entry.name(), "Demo App.exe");
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, fixture.executable);
    let result = Command::new(crate::support::executable())
        .args([
            "verify",
            "--inventory",
            fixture.output.join("inventory.json").to_str().unwrap(),
        ])
        .current_dir(&fixture.unrelated)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&result.stdout),
        "Verification succeeded: recorded integrity matches the supplied inventory for candidate.zip. This does not establish who published it; this check does not establish runtime portability, installability, or safety to execute.\n"
    );
    assert!(result.stderr.is_empty());
    let previous = fixture.output.join("previous.json");
    fs::write(&previous, historical_inventory).unwrap();
    let old = Command::new(crate::support::executable())
        .args(["verify", "--inventory"])
        .arg(previous)
        .current_dir(&fixture.unrelated)
        .output()
        .unwrap();
    assert_eq!(old.status.code(), Some(0));
    assert_eq!(old.stdout, result.stdout);
    assert!(old.stderr.is_empty());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_eq!(fs::read_to_string(&fixture.config).unwrap(), generated);
}
