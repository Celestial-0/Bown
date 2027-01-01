mod combined;
mod extent;
mod fixtures;
mod imports;
mod linux;
mod names;
mod physical;
mod publisher;

use crate::support::create_directory_link;
use fixtures::{
    assert_failure_output, assert_verify_failure, read_inventory, refresh_archive_record,
    replace_all, run_verify, run_verify_with, verification_fixture, verification_snapshot,
    verify_unchanged, write_inventory, write_zip_entries, zip_layout,
};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink as create_file_link;

fn assert_layout_failure(fixture: &fixtures::VerificationFixture, rules: &str, diagnostic: &str) {
    let result = verify_unchanged(fixture, &["--expect", rules]);
    assert_failure_output(&result, diagnostic);
}

#[test]
fn refuses_an_inventory_under_a_linked_directory() {
    let mut fixture = verification_fixture(&[("app.exe", b"app")]);
    let alias = tempfile::tempdir().unwrap();
    let link = alias.path().join("candidate");
    create_directory_link(&link, fixture.area.path());
    fixture.inventory = link.join("inventory.json");
    assert_verify_failure(&fixture, "invalid release inventory file");
    assert!(bown::verify(&fixture.inventory).is_err());
}

#[cfg(unix)]
#[test]
fn cli_rejects_inventory_and_archive_fifos_without_waiting_for_a_writer() {
    use std::os::unix::fs::FileTypeExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    for (name, error) in [
        ("inventory.json", "invalid release inventory file"),
        ("candidate.zip", "invalid release archive file"),
    ] {
        let fixture = verification_fixture(&[("app.exe", b"app")]);
        let fifo = fixture.area.path().join(name);
        fs::remove_file(&fifo).unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let mut child = Command::new(crate::support::executable())
            .current_dir(&fixture.unrelated)
            .args(["verify", "--inventory"])
            .arg(&fixture.inventory)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().unwrap().is_none() {
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("CLI blocked on {name}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(result.stdout.is_empty(), "{result:?}");
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(message.contains(error), "{message}");
        assert!(message.contains("not a regular file"), "{message}");
        assert!(fs::symlink_metadata(fifo).unwrap().file_type().is_fifo());
        assert_eq!(fs::read_dir(&fixture.unrelated).unwrap().count(), 0);
    }
}

#[cfg(unix)]
#[test]
fn rejects_linked_inventory_and_sibling_archive_without_touching_the_files() {
    for (name, error) in [
        ("inventory.json", "invalid release inventory file"),
        ("candidate.zip", "invalid release archive file"),
    ] {
        let fixture = verification_fixture(&[("app.exe", b"app")]);
        let original = fixture.area.path().join(name);
        let saved = original.with_extension("saved");
        fs::rename(&original, &saved).unwrap();
        create_file_link(saved, original).unwrap();
        let before = verification_snapshot(&fixture);
        assert_verify_failure(&fixture, error);
        assert!(bown::verify(&fixture.inventory).is_err());
        assert_eq!(verification_snapshot(&fixture), before);
    }
}

#[test]
fn integrity_report_measures_independently_authored_archives() {
    for payload in [
        vec![("Demo.exe", b"hello".as_slice())],
        vec![
            ("Demo.exe", b"independent executable fixture".as_slice()),
            ("resources/marker.dat", b"marker".as_slice()),
            ("empty.dat", b"".as_slice()),
        ],
    ] {
        let fixture = verification_fixture(&payload);
        let archive_bytes = fs::read(&fixture.archive).unwrap();

        let report = bown::verify(&fixture.inventory).unwrap();

        assert_eq!(report.archive_size_bytes, archive_bytes.len() as u64);
        assert_eq!(report.payload_count, payload.len());
    }
}

#[test]
fn verifies_an_independent_single_file_candidate_without_modifying_it() {
    let fixture = verification_fixture(&[("Demo.exe", b"hello")]);
    let before_inventory = fs::read(&fixture.inventory).unwrap();
    let before_archive = fs::read(&fixture.archive).unwrap();
    let before_entries = fs::read_dir(&fixture.area).unwrap().count();

    let result = run_verify(&fixture);

    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let message = String::from_utf8_lossy(&result.stdout);
    assert!(message.contains("recorded integrity matches"), "{message}");
    assert!(
        message.contains("does not establish who published it"),
        "{message}"
    );
    assert_eq!(fs::read(&fixture.inventory).unwrap(), before_inventory);
    assert_eq!(fs::read(&fixture.archive).unwrap(), before_archive);
    assert_eq!(fs::read_dir(&fixture.area).unwrap().count(), before_entries);
}

#[test]
fn verifies_multi_file_candidates_repeatedly_from_an_unrelated_working_directory() {
    let fixture = verification_fixture(&[
        ("Demo.exe", b"independent executable fixture"),
        ("resources/marker.svg", b"<svg>marker</svg>"),
        ("LICENSE.txt", b"fixture notice\n"),
        ("empty.dat", b""),
    ]);
    let before = verification_snapshot(&fixture);

    for _ in 0..2 {
        let result = run_verify(&fixture);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("recorded integrity matches"));
        assert_eq!(verification_snapshot(&fixture), before);
    }
    assert_eq!(fs::read_dir(&fixture.area).unwrap().count(), 3);
}

#[test]
fn verifies_independent_layout_assertions_relative_to_the_executable() {
    let fixture = verification_fixture(&[
        ("bin/App.exe", b"independent executable"),
        ("bin/resources/marker.dat", b"m"),
        ("bin/empty.dat", b""),
    ]);
    let rules = fixture.unrelated.join("rules.toml");
    fs::write(
        &rules,
        concat!(
            "schema_version = 1\n\n",
            "[[files]]\n",
            "path = \"resources/marker.dat\"\n",
            "min_size_bytes = 1\n\n",
            "[[files]]\n",
            "path = \"empty.dat\"\n",
            "sha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n",
        ),
    )
    .unwrap();
    let result = verify_unchanged(&fixture, &["--expect", "rules.toml"]);

    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stderr.is_empty());
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.contains("recorded integrity matches"), "{stdout}");
    assert!(
        stdout.contains("2 independent layout assertions"),
        "{stdout}"
    );
    let report = bown::verify_with_options(
        &fixture.inventory,
        bown::VerificationOptions::default().with_expected_layout(&rules),
    )
    .unwrap();
    assert_eq!(report.layout.unwrap().files_checked, 2);
    assert_eq!(report.integrity.payload_count, 3);
}

#[test]
fn applies_layout_presence_minimum_and_exact_digest_independently() {
    let empty = verification_fixture(&[("bin/App.exe", b"app"), ("bin/empty.dat", b"")]);
    fs::write(
        empty.unrelated.join("rules.toml"),
        "schema_version = 1\n\n[[files]]\npath = \"empty.dat\"\n",
    )
    .unwrap();
    let accepted = run_verify_with(&empty, &["--expect", "rules.toml"]);
    assert!(accepted.status.success(), "{accepted:?}");
    assert!(
        String::from_utf8_lossy(&accepted.stdout)
            .contains("Checked 1 independent layout assertion.")
    );

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/empty.dat", b"")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        "schema_version = 1\n\n[[files]]\npath = \"empty.dat\"\nmin_size_bytes = 1\n",
    )
    .unwrap();
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "layout assertion file is too short: \"bin/empty.dat\"",
    );

    let short = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"abc")]);
    fs::write(
        short.unrelated.join("rules.toml"),
        "schema_version = 1\n[[files]]\npath = 'marker.dat'\nmin_size_bytes = 4\n",
    )
    .unwrap();
    assert_layout_failure(
        &short,
        "rules.toml",
        "layout assertion file is too short: \"bin/marker.dat\" (minimum 4 bytes, found 3)",
    );

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        concat!(
            "schema_version = 1\n\n[[files]]\npath = \"marker.dat\"\n",
            "sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
        ),
    )
    .unwrap();
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "layout assertion SHA-256 does not match for \"bin/marker.dat\"",
    );
}

#[test]
fn layout_assertions_require_exact_nested_archive_paths_and_ignore_host_decoys() {
    let fixture = verification_fixture(&[
        ("bin/App.exe", b"app"),
        ("resources/marker.dat", b"root decoy"),
    ]);
    fs::create_dir_all(fixture.unrelated.join("bin/resources")).unwrap();
    fs::write(
        fixture.unrelated.join("bin/resources/marker.dat"),
        b"host file decoy",
    )
    .unwrap();
    fs::write(
        fixture.unrelated.join("bown-release.toml"),
        "[[files]]\ndestination = \"bin/resources/marker.dat\"\n",
    )
    .unwrap();
    fs::write(
        fixture.unrelated.join("rules.toml"),
        "schema_version = 1\n\n[[files]]\npath = \"resources/marker.dat\"\n",
    )
    .unwrap();
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "layout assertion file is missing from archive: \"bin/resources/marker.dat\"",
    );

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        "schema_version = 1\n\n[[files]]\npath = \"MARKER.dat\"\n",
    )
    .unwrap();
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "layout assertion file is missing from archive: \"bin/MARKER.dat\"",
    );
}

#[test]
fn rejects_invalid_layout_rules_and_bounds_the_document() {
    for (rules, diagnostic) in [
        (
            "schema_version = 1\n[[files]]\npath = 'file'\npath = 'file'\n",
            "invalid layout rules TOML",
        ),
        (
            "schema_version = 1\n[[files]]\npath = 'a'\n[[files]]\npath = 'a/file'\n",
            "colliding input paths",
        ),
        (
            "schema_version = 1\n[[files]]\npath = 'dir\\alias'\n",
            "invalid layout assertion path",
        ),
        (
            "schema_version = 1\n[[files]]\npath = './marker.dat'\n",
            "invalid layout assertion path",
        ),
        (
            "schema_version = 2\n\n[[files]]\npath = \"marker.dat\"\n",
            "unsupported layout rules schema_version",
        ),
        (
            "schema_version = 1\nunknown = true\n\n[[files]]\npath = \"marker.dat\"\n",
            "invalid layout rules TOML",
        ),
        (
            "schema_version = 1\n\n[[files]]\npath = \"marker.dat\"\nsha256 = \"ABC\"\n",
            "must be 64 lowercase hexadecimal characters",
        ),
        (
            "schema_version = 1\n\n[[files]]\npath = \"marker.dat\"\nmin_size_bytes = -1\n",
            "invalid layout rules TOML",
        ),
        (
            "schema_version = 1\n\n[[files]]\npath = \"marker.dat\"\nmin_size_bytes = 2147483649\n",
            "minimum size exceeds the 2 GiB per-file limit",
        ),
        (
            "schema_version = 1\nfiles = []\n",
            "must contain between 1 and 1024 files",
        ),
        ("schema_version = 1\n", "invalid layout rules TOML"),
        (
            "schema_version = 1\n\n[[files]]\npath = \"../escape.dat\"\n",
            "invalid layout assertion path",
        ),
        (
            "schema_version = 1\n\n[[files]]\npath = \"/absolute.dat\"\n",
            "invalid layout assertion path",
        ),
        (
            "schema_version = 1\n\n[[files]]\npath = \"a.dat\"\n\n[[files]]\npath = \"A.DAT\"\n",
            "colliding input paths",
        ),
    ] {
        let fixture =
            verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
        fs::write(fixture.unrelated.join("rules.toml"), rules).unwrap();
        assert_layout_failure(&fixture, "rules.toml", diagnostic);
    }

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    let many_rules = (0..1025)
        .map(|index| format!("[[files]]\npath = \"rule-{index}.dat\"\n"))
        .collect::<String>();
    fs::write(
        fixture.unrelated.join("rules.toml"),
        format!("schema_version = 1\n{many_rules}"),
    )
    .unwrap();
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "must contain between 1 and 1024 files",
    );

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        vec![b' '; 1024 * 1024 + 1],
    )
    .unwrap();
    assert_layout_failure(&fixture, "rules.toml", "layout rules file exceeds 1 MiB");

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    assert_layout_failure(&fixture, "rules.toml", "invalid layout rules file");

    let long_parent = "a".repeat(180);
    let executable = format!("{long_parent}/App.exe");
    let fixture = verification_fixture(&[(&executable, b"app")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        format!(
            "schema_version = 1\n\n[[files]]\npath = \"{}\"\n",
            "b".repeat(60)
        ),
    )
    .unwrap();
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "resolved layout assertion path is invalid",
    );
}

#[test]
fn missing_layout_path_cannot_insert_control_characters_in_diagnostics() {
    let fixture = verification_fixture(&[("app.exe", b"app")]);
    let result = run_verify_with(&fixture, &["--expect", "missing\nfile\x1b.toml"]);
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let message = String::from_utf8(result.stderr).unwrap();
    assert!(message.contains("invalid layout rules file"), "{message:?}");
    assert!(
        !message.trim_end().contains(char::is_control),
        "{message:?}"
    );
}

#[test]
fn rejects_linked_nonregular_missing_and_non_utf8_layout_rule_files() {
    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    let actual = fixture.area.path().join("real-rules-directory");
    fs::create_dir(&actual).unwrap();
    fs::write(
        actual.join("rules.toml"),
        "schema_version = 1\n\n[[files]]\npath = \"marker.dat\"\n",
    )
    .unwrap();
    create_directory_link(&fixture.unrelated.join("rules.toml"), &actual);
    assert_layout_failure(&fixture, "rules.toml", "invalid layout rules file");

    #[cfg(unix)]
    {
        let fixture =
            verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
        let actual = fixture.area.path().join("real-rules.toml");
        fs::write(
            &actual,
            "schema_version = 1\n\n[[files]]\npath = \"marker.dat\"\n",
        )
        .unwrap();
        create_file_link(&actual, fixture.unrelated.join("rules.toml")).unwrap();
        assert_layout_failure(&fixture, "rules.toml", "invalid layout rules file");
    }

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    let directory = fixture.area.path().join("rules-directory");
    fs::create_dir(&directory).unwrap();
    fs::write(
        directory.join("rules.toml"),
        "schema_version = 1\n\n[[files]]\npath = \"marker.dat\"\n",
    )
    .unwrap();
    create_directory_link(&fixture.unrelated.join("alias"), &directory);
    assert_layout_failure(&fixture, "alias/rules.toml", "invalid layout rules file");

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    fs::create_dir(fixture.unrelated.join("rules.toml")).unwrap();
    assert_layout_failure(&fixture, "rules.toml", "invalid layout rules file");

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    fs::write(fixture.unrelated.join("rules.toml"), [0xff]).unwrap();
    assert_layout_failure(&fixture, "rules.toml", "not valid UTF-8");

    let fixture = verification_fixture(&[("bin/App.exe", b"app"), ("bin/marker.dat", b"marker")]);
    assert_layout_failure(&fixture, "missing.toml", "invalid layout rules file");
}

#[test]
fn layout_failures_cannot_hide_a_later_payload_digest_mismatch() {
    let fixture = verification_fixture(&[("App.exe", b"app"), ("data", b"before")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        "schema_version = 1\n[[files]]\npath = 'App.exe'\nmin_size_bytes = 4\n",
    )
    .unwrap();
    write_zip_entries(
        &fixture.archive,
        &[("App.exe", b"app"), ("data", b"edited")],
    );
    refresh_archive_record(&fixture);
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "payload SHA-256 does not match its inventory: \"data\"",
    );
}

#[test]
fn integrity_failures_take_precedence_over_matching_layout_rules() {
    let fixture = verification_fixture(&[("bin/App.exe", b"original")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        concat!(
            "schema_version = 1\n\n[[files]]\npath = \"App.exe\"\n",
            "sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
        ),
    )
    .unwrap();
    let mut inventory = read_inventory(&fixture);
    inventory["artifact"]["sha256"] = serde_json::json!("0".repeat(64));
    write_inventory(&fixture, &inventory);
    assert_layout_failure(&fixture, "rules.toml", "archive SHA-256 does not match");

    let fixture = verification_fixture(&[("bin/App.exe", b"original")]);
    fs::write(
        fixture.unrelated.join("rules.toml"),
        concat!(
            "schema_version = 1\n\n[[files]]\npath = \"App.exe\"\n",
            "sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
        ),
    )
    .unwrap();
    write_zip_entries(&fixture.archive, &[("bin/App.exe", b"changed!")]);
    refresh_archive_record(&fixture);
    assert_layout_failure(
        &fixture,
        "rules.toml",
        "payload SHA-256 does not match its inventory",
    );
}

#[test]
fn rejects_archive_and_payload_tampering() {
    let fixture = verification_fixture(&[("Demo.exe", b"original bytes")]);
    let mut changed_archive = fs::read(&fixture.archive).unwrap();
    let payload_offset = changed_archive
        .windows(b"original bytes".len())
        .position(|window| window == b"original bytes")
        .unwrap();
    changed_archive[payload_offset] ^= 1;
    fs::write(&fixture.archive, &changed_archive).unwrap();
    assert_verify_failure(&fixture, "archive SHA-256");

    let fixture = verification_fixture(&[("Demo.exe", b"original bytes")]);
    write_zip_entries(&fixture.archive, &[("Demo.exe", b"modified bytes")]);
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "payload SHA-256");
}

#[test]
fn rejects_missing_extra_duplicate_and_inventory_colliding_payloads() {
    let fixture = verification_fixture(&[
        ("Demo.exe", b"executable"),
        ("resources/marker.dat", b"marker"),
    ]);
    write_zip_entries(&fixture.archive, &[("Demo.exe", b"executable")]);
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "regular-file set does not match");

    // Lookup is exact even though the collision check folds ASCII case.
    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    write_zip_entries(&fixture.archive, &[("demo.EXE", b"executable")]);
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "extra payload");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    write_zip_entries(
        &fixture.archive,
        &[("Demo.exe", b"executable"), ("extra.dat", b"extra")],
    );
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let extra_data = zip_layout(&bytes).records[1].data.start;
    bytes[extra_data] ^= 1; // Bad payload CRC competes with the extra-name check.
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "extra payload");

    let fixture = verification_fixture(&[("Demo.exe", b"executable"), ("Data.exe", b"second")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    replace_all(&mut bytes, b"Data.exe", b"Demo.exe");
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "duplicate or colliding");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut inventory = read_inventory(&fixture);
    let mut duplicate = inventory["payload"][0].clone();
    duplicate["path"] = serde_json::json!("demo.EXE");
    inventory["payload"].as_array_mut().unwrap().push(duplicate);
    write_inventory(&fixture, &inventory);
    assert_verify_failure(&fixture, "collision");
}

#[test]
fn rejects_invalid_inventory_metadata_and_unsafe_archive_references() {
    use serde_json::{Value, json};

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let valid = read_inventory(&fixture);
    let reject = |inventory: &Value, expected: &str| {
        write_inventory(&fixture, inventory);
        assert_verify_failure(&fixture, expected);
    };
    let replace = |path: &str, value: Value, expected: &str| {
        let mut inventory = valid.clone();
        *inventory.pointer_mut(path).unwrap() = value;
        reject(&inventory, expected);
    };
    replace(
        "/artifact/size_bytes",
        json!(1),
        "archive size does not match",
    );
    replace(
        "/artifact/sha256",
        json!("0".repeat(64)),
        "archive SHA-256 does not match",
    );

    // Invalid metadata must fail before opening the archive.
    fs::remove_file(&fixture.archive).unwrap();
    for object in ["", "/application", "/artifact", "/payload/0", "/producer"] {
        let mut inventory = valid.clone();
        inventory.pointer_mut(object).unwrap()["unexpected"] = json!(true);
        reject(&inventory, "unknown field");
    }
    let mut legacy = valid.clone();
    legacy["hull_version"] = json!("0.0.2");
    reject(&legacy, "unknown field");

    for (path, value, diagnostic) in [
        (
            "/schema_version",
            json!(2),
            "unsupported release inventory schema_version",
        ),
        ("/application/name", json!("bad/name"), "application name"),
        (
            "/application/version",
            json!("not-a-version"),
            "invalid release inventory application version",
        ),
        (
            "/target",
            json!("aarch64-pc-windows-msvc"),
            "unsupported release inventory target",
        ),
        ("/artifact/kind", json!("tar"), "artifact kind must be zip"),
        (
            "/artifact/signed",
            json!(true),
            "signed release artifacts are not supported",
        ),
        (
            "/producer/name",
            json!("old-tool"),
            "supported producer is bown",
        ),
        (
            "/producer/version",
            json!("not-a-version"),
            "invalid release inventory producer version",
        ),
        (
            "/artifact/sha256",
            json!("A".repeat(64)),
            "archive SHA-256 must be",
        ),
        ("/payload/0/sha256", json!("abc"), "payload SHA-256 must be"),
        (
            "/payload/0/path",
            json!("../escape"),
            "invalid release inventory payload path",
        ),
        (
            "/executable",
            json!("../escape.exe"),
            "invalid release inventory executable",
        ),
    ] {
        replace(path, value, diagnostic);
    }
    for path in ["other.exe", "demo.EXE"] {
        replace(
            "/executable",
            json!(path),
            "does not identify a payload file",
        );
    }
    for size in [0, 4_u64 * 1024 * 1024 * 1024 + 1024 * 1024 + 1] {
        replace(
            "/artifact/size_bytes",
            json!(size),
            "archive size is outside the supported bound",
        );
    }

    let file = &valid["payload"][0];
    for count in [0, 1025] {
        replace(
            "/payload",
            Value::Array(vec![file.clone(); count]),
            "payload must contain between 1 and 1024",
        );
    }
    let mut child = file.clone();
    child["path"] = json!("demo.EXE/child.dat");
    replace("/payload", json!([file, child]), "destination collision");

    let mut first = file.clone();
    first["size_bytes"] = json!(2_u64 * 1024 * 1024 * 1024);
    let mut second = first.clone();
    second["path"] = json!("second.dat");
    let mut third = file.clone();
    third["path"] = json!("third.dat");
    third["size_bytes"] = json!(1);
    replace(
        "/payload",
        Value::Array(vec![first, second, third]),
        "payload exceeds the 4 GiB total limit",
    );

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let outside = fixture.area.path().join("outside.zip");
    fs::write(&outside, b"must not be read or changed").unwrap();
    let mut inventory = read_inventory(&fixture);
    inventory["artifact"]["filename"] = serde_json::json!("../outside.zip");
    write_inventory(&fixture, &inventory);
    assert_verify_failure(&fixture, "empty, '.' or '..' component");
    assert_eq!(fs::read(outside).unwrap(), b"must not be read or changed");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    fs::write(&fixture.inventory, vec![b' '; 1024 * 1024 + 1]).unwrap();
    assert_verify_failure(&fixture, "inventory exceeds 1 MiB");
}

#[test]
fn rejects_malformed_inventory_and_payload_size_mismatch() {
    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    fs::write(&fixture.inventory, b"{not json").unwrap();
    fs::remove_file(&fixture.archive).unwrap();
    assert_verify_failure(&fixture, "invalid release inventory JSON");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut inventory = read_inventory(&fixture);
    inventory["payload"][0]["size_bytes"] = serde_json::json!(9);
    write_inventory(&fixture, &inventory);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let data_start = zip_layout(&bytes).records[0].data.start;
    bytes[data_start] ^= 1; // Expected size must win over stale payload CRC.
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "payload size does not match its inventory");
}

#[test]
fn compares_each_payload_before_processing_a_later_malformed_record() {
    let fixture = verification_fixture(&[("Demo.exe", b"original"), ("Data.dat", b"second")]);
    // The first payload has a valid CRC and a stale inventory digest.
    write_zip_entries(
        &fixture.archive,
        &[("Demo.exe", b"modified"), ("Data.dat", b"second")],
    );
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let second_central = zip_layout(&bytes).records[1].central;
    bytes[second_central] ^= 1;
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "payload SHA-256 does not match its inventory");
}

#[test]
fn rejects_a_renamed_inventory_referencing_itself_before_archive_acquisition() {
    for filename in ["inventory.json", "manifest.json", "MANIFEST.JSON"] {
        let mut fixture = verification_fixture(&[("Demo.exe", b"executable")]);
        if filename != "inventory.json" {
            let renamed = fixture.area.path().join("manifest.json");
            fs::rename(&fixture.inventory, &renamed).unwrap();
            fixture.inventory = renamed;
        }
        let mut inventory = read_inventory(&fixture);
        inventory["artifact"]["filename"] = serde_json::json!(filename);
        write_inventory(&fixture, &inventory);
        assert_verify_failure(
            &fixture,
            "archive filename must name a separate sibling file",
        );
    }
}

#[test]
fn successful_verification_does_not_authenticate_changeable_identity_metadata() {
    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut inventory = read_inventory(&fixture);
    inventory["application"]["name"] = serde_json::json!("Changed Name");
    inventory["application"]["version"] = serde_json::json!("9.8.7");
    for producer_version in ["0.0.1", "2.0.0-RC.1+Build.007"] {
        inventory["producer"]["version"] = serde_json::json!(producer_version);
        write_inventory(&fixture, &inventory);

        let result = run_verify(&fixture);

        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(
            String::from_utf8_lossy(&result.stdout).contains("does not establish who published it")
        );
    }
}

#[test]
fn rejects_malformed_encrypted_unsupported_and_symlink_zip_entries() {
    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    fs::write(&fixture.archive, b"not a ZIP archive").unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "malformed or unsupported ZIP archive");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let central = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes[6] |= 1;
    bytes[central + 8] |= 1;
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "encryption");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let central = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes[8..10].copy_from_slice(&99_u16.to_le_bytes());
    bytes[central + 10..central + 12].copy_from_slice(&99_u16.to_le_bytes());
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "compression method is unsupported");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    write_zip_entries(&fixture.archive, &[("Demo.exe", b"executable")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let central = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes[central + 5] = 3;
    bytes[central + 38..central + 42].copy_from_slice(&(0o120777_u32 << 16).to_le_bytes());
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "non-regular or symlink-style");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let local_name = bytes
        .windows(b"Demo.exe".len())
        .position(|window| window == b"Demo.exe")
        .unwrap();
    bytes[local_name..local_name + b"Deno.exe".len()].copy_from_slice(b"Deno.exe");
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "local and central entry paths disagree");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    write_zip_entries(&fixture.archive, &[("../escape", b"outside")]);
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "unsafe or unsupported path");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    bytes.extend_from_slice(b"trailing bytes");
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "trailing bytes");
}

#[test]
fn enforces_archive_entry_and_streamed_payload_limits() {
    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut entries = (0..1024)
        .map(|index| (format!("assets/{index:04}.dat"), b"".as_slice()))
        .collect::<Vec<_>>();
    entries[0] = ("Demo.exe".to_owned(), b"executable".as_slice());
    let borrowed = entries
        .iter()
        .map(|(path, bytes)| (path.as_str(), *bytes))
        .chain(std::iter::once(("overflow.dat", b"".as_slice())))
        .collect::<Vec<_>>();
    write_zip_entries(&fixture.archive, &borrowed);
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "entry count exceeds 1024");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut inventory = read_inventory(&fixture);
    let oversized_payload = 2_u64 * 1024 * 1024 * 1024 + 1;
    inventory["payload"][0]["size_bytes"] = serde_json::json!(oversized_payload);
    write_inventory(&fixture, &inventory);
    fs::remove_file(&fixture.archive).unwrap();
    assert_verify_failure(&fixture, "2 GiB per-file limit");

    let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
    let mut archive = fs::read(&fixture.archive).unwrap();
    let local = archive
        .windows(4)
        .position(|window| window == b"PK\x03\x04")
        .unwrap();
    let central = archive
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    for size_offset in [local + 18, central + 20] {
        archive[size_offset..size_offset + 4]
            .copy_from_slice(&(oversized_payload as u32).to_le_bytes());
        archive[size_offset + 4..size_offset + 8]
            .copy_from_slice(&(oversized_payload as u32).to_le_bytes());
    }
    fs::write(&fixture.archive, archive).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "ZIP payload exceeds the 2 GiB per-file limit");
}
