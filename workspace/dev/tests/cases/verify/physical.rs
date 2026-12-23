use super::fixtures::{
    assert_verify_failure, read_inventory, read_u32, refresh_archive_record, verification_fixture,
    write_inventory, write_u32, write_zip_entries, zip_layout,
};
use std::fs;

#[test]
fn rejects_crc_failure_and_local_central_metadata_disagreement() {
    let fixture = verification_fixture(&[("Demo.exe", b"correct payload SHA")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let record = &zip_layout(&bytes).records[0];
    let incorrect_crc = read_u32(&bytes, record.central + 16) ^ 1;
    write_u32(&mut bytes, record.local + 14, incorrect_crc);
    write_u32(&mut bytes, record.central + 16, incorrect_crc);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    // Payload SHA is correct; matching but incorrect header CRCs must still fail.
    let result = assert_verify_failure(&fixture, "cannot read ZIP payload");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains("CRC") || stderr.contains("checksum"),
        "{stderr}"
    );

    let fixture = verification_fixture(&[("Demo.exe", b"correct payload SHA")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let local_crc = zip_layout(&bytes).records[0].local + 14;
    bytes[local_crc] ^= 1;
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "local and central metadata disagree");
}

#[test]
fn rejects_shared_local_headers_before_names_and_genuine_overlapping_payloads() {
    let fixture = verification_fixture(&[("Demo.exe", b"same"), ("Data.dat", b"same")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    write_u32(
        &mut bytes,
        layout.records[1].central + 42,
        layout.records[0].local as u32,
    );
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    // Distinct expected names and valid sizes reach the shared-header guard;
    // absent that guard, later local/central name agreement would also reject it.
    assert_verify_failure(&fixture, "multiple entries referencing one local header");

    let embedded = independent_local_record(b"inner payload");
    let prefix = b"outer prefix ";
    let mut outer_payload = prefix.to_vec();
    outer_payload.extend_from_slice(&embedded);
    outer_payload.extend_from_slice(b" outer suffix");
    let fixture = verification_fixture(&[
        ("Demo.exe", outer_payload.as_slice()),
        ("Data.dat", b"inner payload"),
    ]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    let embedded_header = layout.records[0].data.start + prefix.len();
    write_u32(
        &mut bytes,
        layout.records[1].central + 42,
        embedded_header as u32,
    );
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    // Both independent payload sizes, CRCs and SHA values still match. The inner
    // record lies inside the first payload; signature searching would be unsafe.
    assert_verify_failure(&fixture, "overlapping payload data");
}

#[test]
fn rejects_outside_ranges_false_counts_internal_gaps_and_unreferenced_records() {
    let fixture = verification_fixture(&[("Demo.exe", b"payload")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    let outside_size = (bytes.len() + 1) as u32;
    for offset in [layout.records[0].local + 18, layout.records[0].central + 20] {
        write_u32(&mut bytes, offset, outside_size);
        write_u32(&mut bytes, offset + 4, outside_size);
    }
    fs::write(&fixture.archive, bytes).unwrap();
    let mut inventory = read_inventory(&fixture);
    inventory["payload"][0]["size_bytes"] = serde_json::json!(outside_size);
    write_inventory(&fixture, &inventory);
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "payload range is outside the archive");

    let fixture = verification_fixture(&[("Demo.exe", b"first"), ("Data.dat", b"second")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let end = zip_layout(&bytes).end;
    bytes[end + 8..end + 10].copy_from_slice(&1_u16.to_le_bytes());
    bytes[end + 10..end + 12].copy_from_slice(&1_u16.to_le_bytes());
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "entry count does not match its end record");

    let fixture = verification_fixture(&[("Demo.exe", b"first"), ("Data.dat", b"second")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    let insertion = layout.records[1].local;
    bytes.insert(insertion, 0);
    for record in &layout.records {
        let shifted_local = record.local + usize::from(record.local >= insertion);
        write_u32(&mut bytes, record.central + 1 + 42, shifted_local as u32);
    }
    write_u32(
        &mut bytes,
        layout.end + 1 + 16,
        (layout.directory + 1) as u32,
    );
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(
        &fixture,
        "gaps, prepended data, or unreferenced local records",
    );

    let fixture = verification_fixture(&[("Demo.exe", b"first")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    let unreferenced = independent_local_record(b"not in the directory");
    let added = unreferenced.len();
    bytes.splice(layout.directory..layout.directory, unreferenced);
    write_u32(
        &mut bytes,
        layout.end + added + 16,
        (layout.directory + added) as u32,
    );
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    assert_verify_failure(&fixture, "unreferenced bytes before its central directory");
}

fn independent_local_record(payload: &[u8]) -> Vec<u8> {
    let area = tempfile::tempdir().unwrap();
    let path = area.path().join("embedded.zip");
    write_zip_entries(&path, &[("Data.dat", payload)]);
    let bytes = fs::read(path).unwrap();
    bytes[..zip_layout(&bytes).directory].to_vec()
}
