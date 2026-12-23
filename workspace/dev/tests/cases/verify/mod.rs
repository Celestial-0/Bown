mod extent;
mod fixtures;
mod names;
mod physical;

use fixtures::{
    assert_verify_failure, read_inventory, refresh_archive_record, replace_all, run_verify,
    verification_fixture, verification_snapshot, write_inventory, write_zip_entries, zip_layout,
};
use std::fs;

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
    for (mutate, expected) in [
        ("schema", "unsupported release inventory schema_version"),
        ("unknown", "unknown field"),
        ("legacy-hull-field", "unknown field"),
        ("unknown-application", "unknown field"),
        ("unknown-artifact", "unknown field"),
        ("unknown-payload", "unknown field"),
        ("unknown-producer", "unknown field"),
        ("application-name", "application name"),
        (
            "application-version",
            "invalid release inventory application version",
        ),
        ("target", "unsupported release inventory target"),
        ("kind", "artifact kind must be zip"),
        ("producer-name", "supported producer is bown"),
        (
            "producer-version",
            "invalid release inventory producer version",
        ),
        ("executable", "does not identify a payload file"),
        ("executable-case", "does not identify a payload file"),
        ("size", "archive size does not match"),
        ("digest", "archive SHA-256 does not match"),
        ("malformed-archive-digest", "archive SHA-256 must be"),
        ("malformed-payload-digest", "payload SHA-256 must be"),
        (
            "archive-bound",
            "archive size is outside the supported bound",
        ),
        (
            "archive-overflow",
            "archive size is outside the supported bound",
        ),
        ("payload-count", "payload must contain between 1 and 1024"),
        (
            "payload-overflow",
            "payload must contain between 1 and 1024",
        ),
        ("payload-total", "payload exceeds the 4 GiB total limit"),
        ("payload-prefix", "destination collision"),
        ("unsafe-payload", "invalid release inventory payload path"),
        ("unsafe-executable", "invalid release inventory executable"),
        ("signed", "signed release artifacts are not supported"),
    ] {
        let fixture = verification_fixture(&[("Demo.exe", b"executable")]);
        let mut inventory = read_inventory(&fixture);
        match mutate {
            "schema" => inventory["schema_version"] = serde_json::json!(2),
            "unknown" => inventory["unexpected"] = serde_json::json!(true),
            "legacy-hull-field" => inventory["hull_version"] = serde_json::json!("0.0.2"),
            "unknown-application" => {
                inventory["application"]["unexpected"] = serde_json::json!(true)
            }
            "unknown-artifact" => inventory["artifact"]["unexpected"] = serde_json::json!(true),
            "unknown-payload" => inventory["payload"][0]["unexpected"] = serde_json::json!(true),
            "unknown-producer" => inventory["producer"]["unexpected"] = serde_json::json!(true),
            "application-name" => inventory["application"]["name"] = serde_json::json!("bad/name"),
            "application-version" => {
                inventory["application"]["version"] = serde_json::json!("not-a-version")
            }
            "target" => inventory["target"] = serde_json::json!("aarch64-pc-windows-msvc"),
            "kind" => inventory["artifact"]["kind"] = serde_json::json!("tar"),
            "producer-name" => inventory["producer"]["name"] = serde_json::json!("old-tool"),
            "producer-version" => {
                inventory["producer"]["version"] = serde_json::json!("not-a-version")
            }
            "executable" => inventory["executable"] = serde_json::json!("other.exe"),
            "executable-case" => inventory["executable"] = serde_json::json!("demo.EXE"),
            "size" => inventory["artifact"]["size_bytes"] = serde_json::json!(1),
            "digest" => inventory["artifact"]["sha256"] = serde_json::json!("0".repeat(64)),
            "malformed-archive-digest" => {
                inventory["artifact"]["sha256"] = serde_json::json!("A".repeat(64))
            }
            "malformed-payload-digest" => {
                inventory["payload"][0]["sha256"] = serde_json::json!("abc")
            }
            "archive-bound" => inventory["artifact"]["size_bytes"] = serde_json::json!(0),
            "archive-overflow" => {
                inventory["artifact"]["size_bytes"] =
                    serde_json::json!(4_u64 * 1024 * 1024 * 1024 + 1024 * 1024 + 1)
            }
            "payload-count" => inventory["payload"] = serde_json::json!([]),
            "payload-overflow" => {
                inventory["payload"] =
                    serde_json::json!(vec![inventory["payload"][0].clone(); 1025])
            }
            "payload-prefix" => {
                let mut child = inventory["payload"][0].clone();
                child["path"] = serde_json::json!("demo.EXE/child.dat");
                inventory["payload"].as_array_mut().unwrap().push(child);
            }
            "payload-total" => {
                inventory["payload"][0]["size_bytes"] =
                    serde_json::json!(2_u64 * 1024 * 1024 * 1024);
                let mut second = inventory["payload"][0].clone();
                second["path"] = serde_json::json!("second.dat");
                let mut third = second.clone();
                third["path"] = serde_json::json!("third.dat");
                third["size_bytes"] = serde_json::json!(1);
                inventory["payload"]
                    .as_array_mut()
                    .unwrap()
                    .extend([second, third]);
            }
            "unsafe-payload" => inventory["payload"][0]["path"] = serde_json::json!("../escape"),
            "unsafe-executable" => inventory["executable"] = serde_json::json!("../escape.exe"),
            "signed" => inventory["artifact"]["signed"] = serde_json::json!(true),
            _ => unreachable!(),
        }
        write_inventory(&fixture, &inventory);
        if !matches!(mutate, "size" | "digest") {
            // The absent archive would fail acquisition if validation moved later.
            fs::remove_file(&fixture.archive).unwrap();
        }
        assert_verify_failure(&fixture, expected);
    }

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
    // The writer independently supplies a valid CRC for the changed first payload;
    // the inventory retains its original SHA. The second central record is invalid.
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
        // Its stale archive size/hash would fail after acquisition. The required
        // self-reference diagnostic proves validation happens first.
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
