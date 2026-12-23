use super::fixtures::{
    VerificationFixture, assert_verify_failure, read_u32, refresh_archive_record, run_verify,
    verification_fixture, verification_snapshot, write_u32, zip_layout,
};
use std::fs;

#[test]
fn rejects_zero_directory_size_with_only_the_eocd_size_changed() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    assert_verify_success(&fixture);
    let original = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&original);
    assert_eq!(
        read_u32(&original, layout.end + 12) as usize,
        layout.end - layout.directory
    );
    let mut bytes = original.clone();
    write_u32(&mut bytes, layout.end + 12, 0);
    assert_eq!(&bytes[..layout.end + 12], &original[..layout.end + 12]);
    assert_eq!(&bytes[layout.end + 16..], &original[layout.end + 16..]);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);

    assert_verify_failure(&fixture, "ZIP central-directory extent");
}

#[test]
fn rejects_truncated_or_unreferenced_directory_signature_bytes() {
    for trailer in [
        b"PK\x05\x05".as_slice(),
        b"PK\x05\x05\x01\0".as_slice(),
        b"PK\x05\x05\0\0unreferenced".as_slice(),
    ] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let layout = zip_layout(&bytes);
        bytes.splice(layout.end..layout.end, trailer.iter().copied());
        write_u32(
            &mut bytes,
            layout.end + trailer.len() + 12,
            (layout.end - layout.directory + trailer.len()) as u32,
        );
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, "ZIP central-directory extent");
    }
}

#[test]
fn accepts_complete_classic_directory_metadata_and_comments() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload"), ("empty.dat", b"")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    let central = layout.records[1].central;
    // These locator-shaped bytes are entry-comment data, not a ZIP64 chain.
    let mut entry_comment = b"PK\x06\x07".to_vec();
    entry_comment.extend_from_slice(&[0; 16]);
    bytes[central + 32..central + 34].copy_from_slice(&(entry_comment.len() as u16).to_le_bytes());
    bytes.splice(layout.end..layout.end, entry_comment);
    let end = layout.end + 20;
    let trailer = b"PK\x05\x05\x03\0sig";
    bytes.splice(end..end, trailer.iter().copied());
    let end = end + trailer.len();
    write_u32(&mut bytes, end + 12, (end - layout.directory) as u32);
    let comment = b"valid archive comment";
    bytes[end + 20..end + 22].copy_from_slice(&(comment.len() as u16).to_le_bytes());
    bytes.extend_from_slice(comment);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);

    assert_verify_success(&fixture);
}

#[test]
fn rejects_disagreeing_classic_single_disk_counts_and_disk_numbers() {
    for (field, value) in [(4, 1), (6, 1), (8, 0), (8, 2)] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let end = zip_layout(&bytes).end;
        bytes[end + field..end + field + 2].copy_from_slice(&(value as u16).to_le_bytes());
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, "ZIP end record single-disk counts");
    }
}

#[test]
fn rejects_wrong_classic_directory_sizes_offsets_and_counts() {
    for mutation in [
        "short",
        "long",
        "max-size",
        "repaired-offset",
        "low-count",
        "high-count",
    ] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let layout = zip_layout(&bytes);
        let diagnostic = match mutation {
            "short" | "long" | "max-size" => {
                let size = match mutation {
                    "short" => (layout.end - layout.directory - 1) as u32,
                    "long" => (layout.end - layout.directory + 1) as u32,
                    _ => u32::MAX,
                };
                write_u32(&mut bytes, layout.end + 12, size);
                "ZIP central-directory extent"
            }
            "repaired-offset" => {
                write_u32(&mut bytes, layout.end + 16, (layout.directory + 1) as u32);
                "ZIP central-directory extent"
            }
            _ => {
                let count = if mutation == "low-count" { 0_u16 } else { 2 };
                bytes[layout.end + 8..layout.end + 10].copy_from_slice(&count.to_le_bytes());
                bytes[layout.end + 10..layout.end + 12].copy_from_slice(&count.to_le_bytes());
                "entry count does not match its end record"
            }
        };
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, diagnostic);
    }
}

#[test]
fn rejects_zip64_directory_size_mismatches_and_range_overflow() {
    for size in [0, 53, 55, u64::MAX] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let layout = add_zip64_end(&fixture, true);
        assert_verify_success(&fixture);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        assert_eq!(read_u64(&bytes, layout.head + 40), 54);
        write_u64(&mut bytes, layout.head + 40, size);
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, "ZIP central-directory extent");
    }
}

#[test]
fn rejects_zip64_disk_and_total_count_disagreement() {
    for field in [16, 20, 32] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let layout = add_zip64_end(&fixture, true);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        if field == 32 {
            write_u64(&mut bytes, layout.head + field, 2);
        } else {
            write_u32(&mut bytes, layout.head + field, 1);
        }
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, "ZIP64 end record single-disk counts");
    }
}

#[test]
fn rejects_zip64_locator_disk_disagreement() {
    for field in [4, 16] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let layout = add_zip64_end(&fixture, true);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        write_u32(
            &mut bytes,
            layout.locator + field,
            if field == 4 { 1 } else { 2 },
        );
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, "ZIP64 locator single-disk");
    }
}

#[test]
fn rejects_inconsistent_zip64_chains_even_after_a_valid_directory_signature() {
    for mutation in [
        "short-record",
        "long-record",
        "overflow-record",
        "wrong-locator",
        "outside-locator",
        "bad-locator-signature",
        "classic-size",
        "classic-offset",
        "classic-count",
        "classic-disk-count",
        "classic-disk",
    ] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let mut layout = add_zip64_end(&fixture, false);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let trailer = b"PK\x05\x05\0\0";
        bytes.splice(layout.head..layout.head, trailer.iter().copied());
        layout.head += trailer.len();
        layout.locator += trailer.len();
        layout.end += trailer.len();
        write_u64(&mut bytes, layout.head + 40, 60);
        write_u64(&mut bytes, layout.locator + 8, layout.head as u64);
        write_u32(&mut bytes, layout.end + 12, 60);
        fs::write(&fixture.archive, &bytes).unwrap();
        refresh_archive_record(&fixture);
        assert_verify_success(&fixture);

        match mutation {
            "short-record" => write_u64(&mut bytes, layout.head + 4, 43),
            "long-record" => write_u64(&mut bytes, layout.head + 4, 45),
            "overflow-record" => write_u64(&mut bytes, layout.head + 4, u64::MAX),
            "wrong-locator" => write_u64(&mut bytes, layout.locator + 8, layout.head as u64 + 1),
            "outside-locator" => write_u64(&mut bytes, layout.locator + 8, u64::MAX),
            "bad-locator-signature" => bytes[layout.locator] ^= 1,
            "classic-size" => write_u32(&mut bytes, layout.end + 12, 0),
            "classic-offset" => write_u32(&mut bytes, layout.end + 16, 0),
            "classic-count" => {
                bytes[layout.end + 10..layout.end + 12].copy_from_slice(&2_u16.to_le_bytes())
            }
            "classic-disk-count" => {
                bytes[layout.end + 8..layout.end + 10].copy_from_slice(&0_u16.to_le_bytes())
            }
            "classic-disk" => bytes[layout.end + 4] = 1,
            _ => unreachable!(),
        }
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        let diagnostic = match mutation {
            // The dependency probes this address before returning an archive;
            // Windows rejects it before the private end-chain check can run.
            "outside-locator" => "malformed or unsupported ZIP archive",
            // Conflicting classic offset zero selects a local header after
            // ZIP64 fallback, so directory parsing itself must reject it.
            "classic-offset" => "malformed ZIP central directory",
            _ => "ZIP central-directory extent",
        };
        assert_verify_failure(&fixture, diagnostic);
    }
}

#[test]
fn accepts_optional_partial_sentinel_and_extensible_zip64_end_records() {
    for (sentinels, extensible) in [(false, false), (true, false), (false, true), (true, true)] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let layout = add_zip64_end(&fixture, sentinels);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        // The current producer may use stored-entry version 10 for offset-only
        // ZIP64. End geometry must not invent a minimum-version restriction.
        bytes[layout.head + 12..layout.head + 16].copy_from_slice(&[10, 0, 10, 0]);
        if sentinels {
            // Only one field needs its ZIP64 sentinel; every other classic
            // declaration remains literal and must agree.
            bytes[layout.end + 8..layout.end + 12].copy_from_slice(&[1, 0, 1, 0]);
            write_u32(&mut bytes, layout.end + 12, 54);
        }
        if extensible {
            bytes.splice(
                layout.locator..layout.locator,
                b"opaque extension".iter().copied(),
            );
            write_u64(&mut bytes, layout.head + 4, 44 + 16);
        }
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_success(&fixture);
    }
}

#[test]
fn accepts_maximum_entry_and_archive_comments_without_mistaking_embedded_magic() {
    for archive_comment in [false, true] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let layout = zip_layout(&bytes);
        let mut comment = vec![b'c'; usize::from(u16::MAX)];
        comment[..4].copy_from_slice(b"PK\x01\x02");
        if archive_comment {
            bytes[layout.end + 20..layout.end + 22].copy_from_slice(&u16::MAX.to_le_bytes());
            bytes.extend(comment);
        } else {
            bytes[layout.directory + 32..layout.directory + 34]
                .copy_from_slice(&u16::MAX.to_le_bytes());
            bytes.splice(layout.end..layout.end, comment);
            write_u32(
                &mut bytes,
                layout.end + usize::from(u16::MAX) + 12,
                54 + u32::from(u16::MAX),
            );
        }
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_success(&fixture);
    }
}

#[test]
fn rejects_a_zip64_end_chain_overlapping_directory_signature_metadata() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    let layout = add_zip64_end(&fixture, false);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    // A framed signature's body covers the entire apparent ZIP64 chain. The
    // dependency recognizes that inner chain even though its declared directory
    // extends beyond the ZIP64 start. Merely validating the outer classic size
    // would hide two conflicting physical interpretations.
    bytes.splice(
        layout.head..layout.head,
        b"PK\x05\x05\x4c\0".iter().copied(),
    );
    write_u64(&mut bytes, layout.head + 6 + 40, 54 + 82);
    write_u64(&mut bytes, layout.locator + 6 + 8, (layout.head + 6) as u64);
    write_u32(&mut bytes, layout.end + 6 + 12, 54 + 82);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);

    assert_verify_failure(&fixture, "ZIP central-directory extent");
}

#[test]
fn rejects_nonrecord_directory_gaps_and_broken_zip64_adjacency() {
    for gap_size in [1, 64] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let layout = zip_layout(&bytes);
        bytes.splice(layout.end..layout.end, vec![b'g'; gap_size]);
        write_u32(
            &mut bytes,
            layout.end + gap_size + 12,
            (54 + gap_size) as u32,
        );
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, "malformed ZIP central directory");
    }
    for gap in ["before-zip64", "before-locator", "before-classic"] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        let layout = add_zip64_end(&fixture, false);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        match gap {
            "before-zip64" => {
                bytes.insert(layout.head, b'g');
                write_u64(&mut bytes, layout.locator + 1 + 8, (layout.head + 1) as u64);
                write_u64(&mut bytes, layout.head + 1 + 40, 55);
                write_u32(&mut bytes, layout.end + 1 + 12, 55);
            }
            "before-locator" => bytes.insert(layout.locator, b'g'),
            "before-classic" => bytes.insert(layout.end, b'g'),
            _ => unreachable!(),
        }
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(&fixture, "malformed ZIP central directory");
    }
}

#[test]
fn accepts_a_locator_shaped_entry_comment_as_directory_bytes() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    let mut comment = b"PK\x06\x07".to_vec();
    comment.extend_from_slice(&[0; 16]);
    bytes[layout.directory + 32..layout.directory + 34].copy_from_slice(&20_u16.to_le_bytes());
    bytes.splice(layout.end..layout.end, comment);
    write_u32(&mut bytes, layout.end + 20 + 12, 74);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);

    assert_verify_success(&fixture);
}

#[test]
fn accepts_single_disk_zip64_with_classic_disk_sentinels() {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    let layout = add_zip64_end(&fixture, true);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    bytes[layout.end + 4..layout.end + 8].fill(0xff);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);

    assert_verify_success(&fixture);
}

#[test]
fn rejects_central_entries_declaring_another_disk() {
    for disk in [1_u16, u16::MAX - 1] {
        let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
        assert_verify_success(&fixture);
        let mut bytes = fs::read(&fixture.archive).unwrap();
        let central = zip_layout(&bytes).directory;
        bytes[central + 34..central + 36].copy_from_slice(&disk.to_le_bytes());
        fs::write(&fixture.archive, bytes).unwrap();
        refresh_archive_record(&fixture);

        assert_verify_failure(
            &fixture,
            "ZIP central-directory entry references an unsupported disk",
        );
    }
}

#[test]
fn accepts_zip64_entry_disk_zero_after_each_optional_prefix() {
    for prefix_fields in 0..8 {
        let fixture = zip64_entry_disk_fixture(prefix_fields, &[&0_u32.to_le_bytes()]);

        assert_verify_success(&fixture);
    }
}

#[test]
fn rejects_duplicate_zip64_entry_disk_declarations() {
    let zero = 0_u32.to_le_bytes();
    let other = 1_u32.to_le_bytes();
    for prefix_fields in [0, 7] {
        for second in [&zero, &other] {
            let fixture = zip64_entry_disk_fixture(prefix_fields, &[&zero, second]);

            assert_verify_failure(&fixture, "duplicate ZIP64 entry disk declaration");
        }
    }
}

#[test]
fn rejects_missing_truncated_and_nonzero_zip64_entry_disks() {
    let zero = 0_u32.to_le_bytes();
    for prefix_fields in 0..8 {
        let fixture = zip64_entry_disk_fixture(prefix_fields, &[]);
        assert_verify_failure(&fixture, "missing ZIP64 entry disk declaration");
        for length in 0..4 {
            let fixture = zip64_entry_disk_fixture(prefix_fields, &[&zero[..length]]);
            assert_verify_failure(&fixture, "truncated ZIP64 entry disk declaration");
        }
        for disk in [1_u32, u32::MAX] {
            let fixture = zip64_entry_disk_fixture(prefix_fields, &[&disk.to_le_bytes()]);
            assert_verify_failure(
                &fixture,
                "ZIP central-directory entry references an unsupported disk",
            );
        }
    }
}

// Bits 1/2/4 select the optional uncompressed/compressed/local-offset values
// before ZIP64's four-byte disk override. Each supplied suffix is one field.
fn zip64_entry_disk_fixture(prefix_fields: u8, disks: &[&[u8]]) -> VerificationFixture {
    let fixture = verification_fixture(&[("Demo.exe", b"independent payload")]);
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    assert_eq!(
        &bytes[layout.directory + 30..layout.directory + 34],
        &[0; 4]
    );
    let mut prefix = Vec::new();
    for (bit, field) in [(1, 24), (2, 20), (4, 42)] {
        if prefix_fields & bit != 0 {
            let value = u64::from(read_u32(&bytes, layout.directory + field));
            prefix.extend_from_slice(&value.to_le_bytes());
            write_u32(&mut bytes, layout.directory + field, u32::MAX);
        }
    }
    let mut extra = Vec::new();
    for disk in disks {
        extra.extend_from_slice(&1_u16.to_le_bytes());
        extra.extend_from_slice(&((prefix.len() + disk.len()) as u16).to_le_bytes());
        extra.extend_from_slice(&prefix);
        extra.extend_from_slice(disk);
    }
    bytes[layout.directory + 6..layout.directory + 8].copy_from_slice(&45_u16.to_le_bytes());
    bytes[layout.directory + 34..layout.directory + 36].copy_from_slice(&u16::MAX.to_le_bytes());
    bytes[layout.directory + 30..layout.directory + 32]
        .copy_from_slice(&(extra.len() as u16).to_le_bytes());
    let end = layout.end + extra.len();
    bytes.splice(layout.end..layout.end, extra);
    write_u32(&mut bytes, end + 12, (end - layout.directory) as u32);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(&fixture);
    fixture
}

struct Zip64Layout {
    head: usize,
    locator: usize,
    end: usize,
}

// A complete small ZIP64 end chain, authored from wire fields independently of
// the production parser. Entry headers may legitimately keep classic values.
fn add_zip64_end(fixture: &VerificationFixture, sentinels: bool) -> Zip64Layout {
    let mut bytes = fs::read(&fixture.archive).unwrap();
    let layout = zip_layout(&bytes);
    let mut end = bytes.split_off(layout.end);
    bytes.extend_from_slice(b"PK\x06\x06");
    bytes.extend_from_slice(&44_u64.to_le_bytes());
    bytes.extend_from_slice(&45_u16.to_le_bytes());
    bytes.extend_from_slice(&45_u16.to_le_bytes());
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&(layout.records.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&(layout.records.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&((layout.end - layout.directory) as u64).to_le_bytes());
    bytes.extend_from_slice(&(layout.directory as u64).to_le_bytes());
    let locator = bytes.len();
    bytes.extend_from_slice(b"PK\x06\x07");
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&(layout.end as u64).to_le_bytes());
    bytes.extend_from_slice(&1_u32.to_le_bytes());
    if sentinels {
        end[8..20].fill(0xff);
    }
    let end_offset = bytes.len();
    bytes.extend(end);
    fs::write(&fixture.archive, bytes).unwrap();
    refresh_archive_record(fixture);
    Zip64Layout {
        head: layout.end,
        locator,
        end: end_offset,
    }
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn assert_verify_success(fixture: &VerificationFixture) {
    let before = verification_snapshot(fixture);
    let result = run_verify(fixture);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("recorded integrity matches"));
    assert_eq!(verification_snapshot(fixture), before);
}
