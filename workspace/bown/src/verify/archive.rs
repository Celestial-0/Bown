mod directory;

use crate::contract::{
    ArchivePath, Inventory, MAX_PAYLOAD_FILE_BYTES, MAX_PAYLOAD_FILES, MAX_TOTAL_PAYLOAD_BYTES,
};
use crate::stream::copy_measured;
use anyhow::{Context, ensure};
use rawzip::extra_fields::{ExtraFieldId, ExtraFields};
use rawzip::{
    CompressionMethod as RawCompressionMethod, MAX_CENTRAL_DIRECTORY_RECORD_SIZE, ReaderAt,
    ZipLocator,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::sink;

pub(super) fn verify_archive_contents<R: ReaderAt>(
    reader: R,
    inventory: &Inventory,
) -> anyhow::Result<R> {
    let mut directory_buffer = vec![0_u8; MAX_CENTRAL_DIRECTORY_RECORD_SIZE];
    let archive = ZipLocator::new()
        .locate_in_reader(
            reader,
            &mut directory_buffer,
            inventory.archive_size_bytes(),
        )
        .map_err(|(_, error)| error)
        .context("malformed or unsupported ZIP archive")?;
    ensure!(
        archive.end_offset() == inventory.archive_size_bytes(),
        "ZIP archive contains trailing bytes after its end record"
    );
    ensure!(
        archive.entries_hint() <= MAX_PAYLOAD_FILES as u64,
        "ZIP archive entry count exceeds {MAX_PAYLOAD_FILES}"
    );

    let expected = inventory
        .payload()
        .iter()
        .map(|payload| (payload.path().as_str(), payload))
        .collect::<BTreeMap<_, _>>();
    let mut seen = BTreeSet::new();
    let mut seen_local_headers = BTreeSet::new();
    let mut ranges = Vec::with_capacity(inventory.payload().len());
    let mut local_records = Vec::with_capacity(inventory.payload().len());
    let mut count = 0_usize;
    let mut directory_end = archive.directory_offset();
    let mut total_bytes = 0_u64;
    let mut local_buffer = vec![0_u8; MAX_CENTRAL_DIRECTORY_RECORD_SIZE];

    let iterator_end = {
        let mut entries = archive.entries(&mut directory_buffer);
        while let Some(record) = entries
            .next_entry()
            .context("malformed ZIP central directory")?
        {
            count += 1;
            ensure!(
                count <= MAX_PAYLOAD_FILES,
                "ZIP archive entry count exceeds {MAX_PAYLOAD_FILES}"
            );

            // Iterator completion can skip trailer bytes. Measure only the file
            // records it actually returns, including every variable-length area.
            ensure!(
                record.central_directory_offset() == directory_end,
                "ZIP central-directory extent contains noncontiguous records"
            );
            // Each variable-length area is u16-bounded by the wire format.
            let record_size = 46
                + record.file_path().as_ref().len() as u64
                + record.extra_fields().remaining_bytes().len() as u64
                + record.comment().as_bytes().len() as u64;
            directory_end = directory_end
                .checked_add(record_size)
                .context("ZIP central-directory extent overflows")?;
            ensure!(
                directory_end <= archive.eocd_offset(),
                "ZIP central-directory extent is outside its end record"
            );

            let path_bytes = record.file_path().as_ref().to_vec();
            let path =
                std::str::from_utf8(&path_bytes).context("ZIP entry path is not valid UTF-8")?;
            let safe_path =
                ArchivePath::parse(path).context("ZIP entry has an unsafe or unsupported path")?;
            ensure!(
                safe_path.as_str().as_bytes() == path_bytes,
                "ZIP entry path is not canonical"
            );
            verify_filename_extras(record.extra_fields(), &safe_path)?;
            directory::verify_entry_disk(&archive, &record, directory_end)?;
            ensure!(!record.is_dir(), "ZIP archive contains a directory entry");
            let path_key = safe_path.as_str().to_ascii_lowercase();
            ensure!(
                seen.insert(path_key),
                "ZIP archive contains a duplicate or colliding entry path {:?}",
                safe_path.as_str()
            );
            let expected_payload = expected.get(safe_path.as_str()).with_context(|| {
                format!(
                    "ZIP archive contains extra payload {:?}",
                    safe_path.as_str()
                )
            })?;

            ensure!(
                record.compression_method() == RawCompressionMethod::STORE,
                "ZIP payload compression method is unsupported for {:?}",
                safe_path.as_str()
            );
            let flags = record.flags();
            ensure!(
                !flags.is_encrypted()
                    && !flags.has_strong_encryption()
                    && !flags.is_masked()
                    && !flags.has_data_descriptor()
                    && flags.bits() & !0x0800 == 0,
                "ZIP payload uses encryption, a data descriptor, or unsupported flags: {:?}",
                safe_path.as_str()
            );
            let mode = record.mode().value();
            let file_type = mode & 0o170000;
            ensure!(
                file_type == 0 || file_type == 0o100000,
                "ZIP archive contains a non-regular or symlink-style entry {:?}",
                safe_path.as_str()
            );

            let uncompressed_size = record.uncompressed_size_hint();
            let compressed_size = record.compressed_size_hint();
            ensure!(
                uncompressed_size <= MAX_PAYLOAD_FILE_BYTES,
                "ZIP payload exceeds the 2 GiB per-file limit: {:?}",
                safe_path.as_str()
            );
            total_bytes = total_bytes
                .checked_add(uncompressed_size)
                .context("ZIP payload size overflow")?;
            ensure!(
                total_bytes <= MAX_TOTAL_PAYLOAD_BYTES,
                "ZIP payload exceeds the 4 GiB total limit"
            );
            ensure!(
                uncompressed_size == expected_payload.size_bytes(),
                "ZIP payload size does not match its inventory: {:?}",
                safe_path.as_str()
            );
            ensure!(
                compressed_size == uncompressed_size,
                "stored ZIP payload has inconsistent compressed and uncompressed sizes: {:?}",
                safe_path.as_str()
            );

            let wayfinder = record.wayfinder();
            let local_header_offset = record.local_header_offset();
            let crc32 = record.crc32();

            ensure!(
                seen_local_headers.insert(local_header_offset),
                "ZIP archive contains multiple entries referencing one local header"
            );
            let entry = archive.get_entry(wayfinder).with_context(|| {
                format!("invalid ZIP local header for {:?}", safe_path.as_str())
            })?;
            let local = entry.local_header(&mut local_buffer).with_context(|| {
                format!("invalid ZIP local header for {:?}", safe_path.as_str())
            })?;
            ensure!(
                local.file_path().as_ref() == path_bytes,
                "ZIP local and central entry paths disagree for {:?}",
                safe_path.as_str()
            );
            verify_filename_extras(local.extra_fields(), &safe_path)?;
            ensure!(
                local.flags() == flags
                    && local.compression_method() == RawCompressionMethod::STORE
                    && local.crc32() == crc32
                    && local.compressed_size_hint() == compressed_size
                    && local.uncompressed_size_hint() == uncompressed_size,
                "ZIP local and central metadata disagree for {:?}",
                safe_path.as_str()
            );
            let (range_start, range_end) = entry.compressed_data_range();
            ensure!(
                range_start <= range_end && range_end <= inventory.archive_size_bytes(),
                "ZIP payload range is outside the archive: {:?}",
                safe_path.as_str()
            );
            ranges.push((range_start, range_end));
            local_records.push((local_header_offset, range_start, range_end));

            let measured = copy_measured(
                entry.verifying_reader(entry.reader()),
                sink(),
                expected_payload.size_bytes().min(MAX_PAYLOAD_FILE_BYTES),
            )
            .with_context(|| format!("cannot read ZIP payload {:?}", safe_path.as_str()))?;
            ensure!(
                measured.size_bytes == expected_payload.size_bytes(),
                "ZIP payload size does not match its inventory: {:?}",
                safe_path.as_str()
            );
            ensure!(
                measured.sha256 == expected_payload.sha256(),
                "ZIP payload SHA-256 does not match its inventory: {:?}",
                safe_path.as_str()
            );
        }
        entries.next_offset()
    };

    directory::verify_directory_extent(
        &archive,
        directory_end,
        iterator_end,
        inventory.archive_size_bytes(),
    )?;

    ensure!(
        count as u64 == archive.entries_hint(),
        "ZIP central directory entry count does not match its end record"
    );
    ensure!(
        count == inventory.payload().len(),
        "ZIP archive regular-file set does not match its inventory"
    );
    for payload in inventory.payload() {
        ensure!(
            seen.contains(&payload.path().as_str().to_ascii_lowercase()),
            "ZIP archive is missing inventory payload {:?}",
            payload.path().as_str()
        );
    }

    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        ensure!(
            pair[0].1 <= pair[1].0,
            "ZIP archive contains overlapping payload data"
        );
    }
    local_records.sort_unstable_by_key(|record| record.0);
    let mut next_offset = 0_u64;
    for (header_offset, data_start, data_end) in local_records {
        ensure!(
            header_offset == next_offset && data_start >= header_offset,
            "ZIP archive contains gaps, prepended data, or unreferenced local records"
        );
        next_offset = data_end;
    }
    ensure!(
        next_offset == archive.directory_offset(),
        "ZIP archive contains unreferenced bytes before its central directory"
    );

    Ok(archive.into_inner())
}

fn verify_filename_extras(mut fields: ExtraFields<'_>, path: &ArchivePath) -> anyhow::Result<()> {
    let mut unicode_path_seen = false;
    for (id, body) in fields.by_ref() {
        if id == ExtraFieldId::INFO_ZIP_UNICODE_PATH {
            ensure!(!unicode_path_seen, "duplicate ZIP Unicode Path extra field");
            unicode_path_seen = true;
            let alternate = body
                .get(5..)
                .context("malformed ZIP Unicode Path extra field")?;
            ensure!(
                body[0] == 1,
                "unsupported ZIP Unicode Path extra field version"
            );
            let name_crc = u32::from_le_bytes([body[1], body[2], body[3], body[4]]);
            ensure!(
                name_crc == rawzip::crc32(path.as_str().as_bytes()),
                "ZIP Unicode Path filename CRC32 does not match the raw filename for {:?}",
                path.as_str()
            );
            let alternate = std::str::from_utf8(alternate)
                .context("ZIP Unicode Path filename is not valid UTF-8")?;
            ensure!(
                alternate == path.as_str(),
                "ZIP Unicode Path extra field has an unsafe or conflicting filename for {:?}",
                path.as_str()
            );
        } else {
            // These fields carry sizes/offsets or non-filename metadata. Unknown
            // fields can define another filename or link representation, so they
            // need a semantics review before joining this version-1 contract.
            ensure!(
                matches!(
                    id,
                    ExtraFieldId::ZIP64
                        | ExtraFieldId::NTFS
                        | ExtraFieldId::EXTENDED_TIMESTAMP
                        | ExtraFieldId::INFO_ZIP_UNIX_ORIGINAL
                        | ExtraFieldId::INFO_ZIP_UNIX
                        | ExtraFieldId::INFO_ZIP_UNIX_UID_GID
                        | ExtraFieldId::INFO_ZIP_UNICODE_COMMENT
                        | ExtraFieldId::JAVA_JAR
                        | ExtraFieldId::ANDROID_ZIP_ALIGNMENT
                        | ExtraFieldId::DATA_STREAM_ALIGNMENT
                        | ExtraFieldId::MICROSOFT_OPEN_PACKAGING_GROWTH_HINT
                ),
                "unsupported ZIP extra field 0x{:04x} for {:?}",
                id.as_u16(),
                path.as_str()
            );
        }
    }
    ensure!(
        fields.remaining_bytes().is_empty(),
        "malformed ZIP extra-field framing"
    );
    Ok(())
}
