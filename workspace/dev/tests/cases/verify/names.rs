use super::fixtures::{
    VerificationFixture, assert_verify_failure, read_u16, refresh_archive_record, run_verify,
    verification_fixture, verification_snapshot, write_u32, zip_layout,
};
use std::fs;

#[test]
fn rejects_a_valid_unicode_path_traversal_despite_matching_inventory_measurements() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    let extra = unicode_path(b"../escape.exe");
    replace_extra_fields(&fixture, &extra, &extra);

    assert_verify_failure(
        &fixture,
        "Unicode Path extra field has an unsafe or conflicting filename",
    );
}

#[test]
fn accepts_matching_unicode_paths_in_either_header_with_both_encoding_flags() {
    let extra = unicode_path(b"Demo.exe");
    for (local, central) in [
        (extra.as_slice(), extra.as_slice()),
        (extra.as_slice(), b"".as_slice()),
        (b"".as_slice(), extra.as_slice()),
    ] {
        for flags in [0_u16, 0x0800] {
            let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
            replace_extra_fields(&fixture, local, central);
            let mut bytes = fs::read(&fixture.archive).unwrap();
            let directory = zip_layout(&bytes).directory;
            for offset in [6, directory + 8] {
                bytes[offset..offset + 2].copy_from_slice(&flags.to_le_bytes());
            }
            fs::write(&fixture.archive, bytes).unwrap();
            refresh_archive_record(&fixture);

            assert_verify_success(&fixture);
        }
    }
}

#[test]
fn rejects_unicode_names_that_disagree_in_either_header() {
    let matching = unicode_path(b"Demo.exe");
    for name in [
        b"Other.exe".as_slice(),
        b"demo.EXE".as_slice(),
        b"../escape.exe".as_slice(),
        b"dir\\Demo.exe".as_slice(),
        b"Demo.exe\0".as_slice(),
        b"\xef\xbb\xbfDemo.exe".as_slice(),
        b"".as_slice(),
    ] {
        let conflicting = unicode_path(name);
        for (local, central) in [
            (conflicting.as_slice(), matching.as_slice()),
            (matching.as_slice(), conflicting.as_slice()),
            (conflicting.as_slice(), b"".as_slice()),
            (b"".as_slice(), conflicting.as_slice()),
        ] {
            let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
            replace_extra_fields(&fixture, local, central);
            assert_verify_failure(
                &fixture,
                "Unicode Path extra field has an unsafe or conflicting filename",
            );
        }
    }
}

#[test]
fn rejects_unsupported_unicode_path_versions_in_either_header() {
    for version in [0, 2, 255] {
        let mut extra = unicode_path(b"Demo.exe");
        extra[4] = version;
        for (local, central) in [
            (extra.as_slice(), b"".as_slice()),
            (b"".as_slice(), extra.as_slice()),
        ] {
            let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
            replace_extra_fields(&fixture, local, central);
            assert_verify_failure(&fixture, "unsupported ZIP Unicode Path extra field version");
        }
    }
}

#[test]
fn rejects_unicode_path_checksums_not_bound_to_the_raw_filename() {
    let mut extra = unicode_path(b"Demo.exe");
    extra[5] ^= 1;
    for (local, central) in [
        (extra.as_slice(), b"".as_slice()),
        (b"".as_slice(), extra.as_slice()),
    ] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        replace_extra_fields(&fixture, local, central);
        assert_verify_failure(&fixture, "ZIP Unicode Path filename CRC32 does not match");
    }
}

#[test]
fn rejects_short_unicode_path_prefixes_in_either_header() {
    for length in 0..5 {
        let extra = extra_field(0x7075, &b"\x01\xcb\x3b\xbc\x6a"[..length]);
        for (local, central) in [
            (extra.as_slice(), b"".as_slice()),
            (b"".as_slice(), extra.as_slice()),
        ] {
            let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
            replace_extra_fields(&fixture, local, central);
            assert_verify_failure(&fixture, "malformed ZIP Unicode Path extra field");
        }
    }
}

#[test]
fn rejects_unicode_path_names_that_are_not_utf8_in_either_header() {
    let extra = unicode_path(b"Demo\xff.exe");
    for (local, central) in [
        (extra.as_slice(), b"".as_slice()),
        (b"".as_slice(), extra.as_slice()),
    ] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        replace_extra_fields(&fixture, local, central);
        assert_verify_failure(&fixture, "ZIP Unicode Path filename is not valid UTF-8");
    }
}

#[test]
fn rejects_duplicate_unicode_paths_without_a_first_or_last_field_preference() {
    let matching = unicode_path(b"Demo.exe");
    let conflicting = unicode_path(b"../escape.exe");
    for (first, second, diagnostic) in [
        (
            &matching,
            &matching,
            "duplicate ZIP Unicode Path extra field",
        ),
        (
            &matching,
            &conflicting,
            "duplicate ZIP Unicode Path extra field",
        ),
        (&conflicting, &matching, "unsafe or conflicting filename"),
    ] {
        let extra = [first.as_slice(), second.as_slice()].concat();
        for (local, central) in [
            (extra.as_slice(), b"".as_slice()),
            (b"".as_slice(), extra.as_slice()),
        ] {
            let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
            replace_extra_fields(&fixture, local, central);
            assert_verify_failure(&fixture, diagnostic);
        }
    }
}

#[test]
fn rejects_incomplete_extra_field_framing_before_and_after_unicode_paths() {
    let matching = unicode_path(b"Demo.exe");
    for malformed in [
        vec![0x75],
        vec![0x75, 0x70],
        vec![0x75, 0x70, 0x05],
        // Remain truncated even when a complete field follows this prefix.
        vec![0x75, 0x70, 0xff, 0xff, 0x01],
        vec![0x55, 0x54, 0xff, 0xff, 0x00],
    ] {
        for extra in [
            malformed.clone(),
            [matching.as_slice(), malformed.as_slice()].concat(),
            [malformed.as_slice(), matching.as_slice()].concat(),
        ] {
            for (local, central) in [
                (extra.as_slice(), b"".as_slice()),
                (b"".as_slice(), extra.as_slice()),
            ] {
                let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
                replace_extra_fields(&fixture, local, central);
                assert_verify_failure(&fixture, "malformed ZIP extra-field framing");
            }
        }
    }
}

#[test]
fn rejects_extra_field_semantics_outside_the_supported_filename_contract() {
    for id in [0x0008, 0x554e, 0x4f4c, 0x07c8, 0x756e, 0xffff] {
        let extra = extra_field(id, b"Demo.exe");
        for (local, central) in [
            (extra.as_slice(), b"".as_slice()),
            (b"".as_slice(), extra.as_slice()),
        ] {
            let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
            replace_extra_fields(&fixture, local, central);
            assert_verify_failure(&fixture, &format!("unsupported ZIP extra field 0x{id:04x}"));
        }
    }
}

#[test]
fn accepts_non_filename_metadata_without_requiring_identical_headers() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    let mut ntfs_times = vec![0; 4];
    ntfs_times.extend_from_slice(&[1, 0, 24, 0]);
    ntfs_times.extend_from_slice(&[0; 24]);
    let mut local = extra_field(0x000a, &ntfs_times);
    local.extend(extra_field(
        0x5455,
        &[7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ));
    local.extend(extra_field(0x5855, &[0; 12]));
    local.extend(extra_field(0x7855, &[0; 4]));
    local.extend(extra_field(0x7875, &[1, 1, 42, 1, 42]));
    local.extend(extra_field(0xcafe, &[]));
    local.extend(extra_field(0xd935, &[4, 0]));
    local.extend(extra_field(0xa220, &[0x28, 0xa0, 0, 0]));
    local.extend(unicode_path(b"Demo.exe"));

    let mut central = extra_field(0x5455, &[1, 0, 0, 0, 0]);
    central.extend(extra_field(0x5855, &[0; 8]));
    central.extend(extra_field(0x7855, &[]));
    central.extend(extra_field(
        0x6375,
        b"\x01\0\0\0\0../a comment, not a filename",
    ));
    central.extend(unicode_path(b"Demo.exe"));
    replace_extra_fields(&fixture, &local, &central);

    assert_verify_success(&fixture);
}

#[test]
fn does_not_interpret_unicode_path_bytes_inside_opaque_alignment_padding() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    let mut padding = vec![4, 0];
    padding.extend(unicode_path(b"../not-an-effective-name.exe"));
    let mut extra = extra_field(0xa11e, &padding);
    extra.extend(unicode_path(b"Demo.exe"));
    replace_extra_fields(&fixture, &extra, &extra);

    assert_verify_success(&fixture);
}

#[test]
fn accepts_matching_unicode_paths_with_zip64_sizes_offsets_and_end_records() {
    let payload = b"small forced-ZIP64 payload";
    for zip64_directory in [false, true] {
        let fixture = verification_fixture(&[("Demo.exe", payload)]);
        let mut sizes = (payload.len() as u64).to_le_bytes().to_vec();
        sizes.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        let mut local = extra_field(0x0001, &sizes);
        local.extend(unicode_path(b"Demo.exe"));
        let mut central = unicode_path(b"Demo.exe");
        if zip64_directory {
            let mut sizes_and_offset = sizes;
            sizes_and_offset.extend_from_slice(&0_u64.to_le_bytes());
            central.extend(extra_field(0x0001, &sizes_and_offset));
        }
        replace_extra_fields(&fixture, &local, &central);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let layout = zip_layout(&bytes);
        bytes[4..6].copy_from_slice(&45_u16.to_le_bytes());
        write_u32(&mut bytes, 18, u32::MAX);
        write_u32(&mut bytes, 22, u32::MAX);
        bytes[layout.directory + 6..layout.directory + 8].copy_from_slice(&45_u16.to_le_bytes());
        if zip64_directory {
            for offset in [20, 24, 42] {
                write_u32(&mut bytes, layout.directory + offset, u32::MAX);
            }
            let mut end_record = bytes.split_off(layout.end);
            // A complete, small ZIP64 archive authored from the format, not the
            // production parser; every classic field has its ZIP64 sentinel.
            bytes.extend_from_slice(b"PK\x06\x06");
            bytes.extend_from_slice(&44_u64.to_le_bytes());
            bytes.extend_from_slice(&45_u16.to_le_bytes());
            bytes.extend_from_slice(&45_u16.to_le_bytes());
            bytes.extend_from_slice(&[0; 8]);
            bytes.extend_from_slice(&1_u64.to_le_bytes());
            bytes.extend_from_slice(&1_u64.to_le_bytes());
            bytes.extend_from_slice(&((layout.end - layout.directory) as u64).to_le_bytes());
            bytes.extend_from_slice(&(layout.directory as u64).to_le_bytes());
            bytes.extend_from_slice(b"PK\x06\x07");
            bytes.extend_from_slice(&0_u32.to_le_bytes());
            bytes.extend_from_slice(&(layout.end as u64).to_le_bytes());
            bytes.extend_from_slice(&1_u32.to_le_bytes());
            end_record[8..12].fill(0xff);
            end_record[12..20].fill(0xff);
            bytes.extend(end_record);
        }
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_success(&fixture);
    }
}

fn assert_verify_success(fixture: &VerificationFixture) {
    let before = verification_snapshot(fixture);
    let result = run_verify(fixture);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("recorded integrity matches"));
    assert_eq!(verification_snapshot(fixture), before);
}

// The raw-name CRC32 is an independent zlib result for the literal Demo.exe.
// It deliberately is not calculated with the production parser's CRC helper.
fn unicode_path(name: &[u8]) -> Vec<u8> {
    let mut body = vec![1, 0xcb, 0x3b, 0xbc, 0x6a];
    body.extend_from_slice(name);
    extra_field(0x7075, &body)
}

fn extra_field(id: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = id.to_le_bytes().to_vec();
    bytes.extend_from_slice(&u16::try_from(body.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

// Keep the independently written payload and headers, replacing only the two
// extra-field areas and updating physical lengths/offsets. No signature search
// or production parser participates in fixture construction.
fn replace_extra_fields(fixture: &VerificationFixture, local: &[u8], central: &[u8]) {
    let original = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&original);
    assert_eq!(layout.records.len(), 1);
    let record = &layout.records[0];
    assert_eq!(record.local, 0);
    let local_name_end = 30 + usize::from(read_u16(&original, 26));
    let central_name_end =
        record.central + 46 + usize::from(read_u16(&original, record.central + 28));
    assert_eq!(read_u16(&original, record.central + 32), 0);

    let mut bytes = original[..local_name_end].to_vec();
    bytes[28..30].copy_from_slice(&u16::try_from(local.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(local);
    bytes.extend_from_slice(&original[record.data.clone()]);
    let directory = bytes.len();
    bytes.extend_from_slice(&original[record.central..central_name_end]);
    bytes[directory + 30..directory + 32]
        .copy_from_slice(&u16::try_from(central.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(central);
    let end = bytes.len();
    bytes.extend_from_slice(&original[layout.end..]);
    write_u32(
        &mut bytes,
        end + 12,
        u32::try_from(end - directory).unwrap(),
    );
    write_u32(&mut bytes, end + 16, u32::try_from(directory).unwrap());
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(fixture);
}
