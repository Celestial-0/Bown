use anyhow::{Context, ensure};
use rawzip::extra_fields::ExtraFieldId;
use rawzip::{ReaderAt, ZipArchive, ZipFileHeaderRecord};

pub(super) fn verify_entry_header<R: ReaderAt>(
    archive: &ZipArchive<R>,
    record: &ZipFileHeaderRecord<'_>,
    record_end: u64,
    required_unix_mode: Option<u16>,
) -> anyhow::Result<()> {
    // rawzip exposes no accessor for the entry's disk number.
    let header = read_fixed::<46>(
        archive.get_ref(),
        record.central_directory_offset(),
        record_end,
    )?;
    if let Some(expected) = required_unix_mode {
        // A synthesized mode can hide a missing file type or a non-Unix creator.
        let path = record.file_path();
        let name = std::str::from_utf8(path.as_ref())?;
        ensure!(
            header[5] == 3,
            "Linux ZIP entry requires a Unix creator: {name:?}"
        );
        let mode = u16::from_le_bytes([header[40], header[41]]);
        ensure!(
            mode == expected,
            "invalid Linux ZIP mode for {name:?}: expected {expected:#o}"
        );
    }
    let classic_disk = u16::from_le_bytes(header[34..36].try_into()?);
    let disk = if classic_disk == u16::MAX {
        // Only fields with inline sentinels precede the disk number in ZIP64.
        let prefix_bytes = [24, 20, 42]
            .into_iter()
            .filter(|&field| header[field..field + 4] == u32::MAX.to_le_bytes())
            .count()
            * 8;
        let mut fields = record
            .extra_fields()
            .filter(|(id, _)| *id == ExtraFieldId::ZIP64);
        let (_, body) = fields
            .next()
            .context("missing ZIP64 entry disk declaration")?;
        ensure!(
            fields.next().is_none(),
            "duplicate ZIP64 entry disk declaration"
        );
        let bytes = body
            .get(prefix_bytes..prefix_bytes + 4)
            .context("truncated ZIP64 entry disk declaration")?;
        u32::from_le_bytes(bytes.try_into()?)
    } else {
        u32::from(classic_disk)
    };
    ensure!(
        disk == 0,
        "ZIP central-directory entry references an unsupported disk"
    );
    Ok(())
}

pub(super) fn verify_directory_extent<R: ReaderAt>(
    archive: &ZipArchive<R>,
    records_end: u64,
    iterator_end: u64,
    archive_size: u64,
) -> anyhow::Result<()> {
    let end = read_fixed::<22>(archive.get_ref(), archive.eocd_offset(), archive_size)?;
    ensure!(
        end[..4] == *b"PK\x05\x06"
            && archive
                .eocd_offset()
                .checked_add(22 + u64::from(u16::from_le_bytes(end[20..22].try_into()?)))
                == Some(archive_size),
        "ZIP central-directory extent has an inconsistent end record"
    );
    let mut directory_end = records_end;
    if directory_end < archive.eocd_offset() {
        let signature = read_fixed::<4>(archive.get_ref(), directory_end, archive.eocd_offset())?;
        if signature == *b"PK\x05\x05" {
            let header = read_fixed::<6>(archive.get_ref(), directory_end, archive.eocd_offset())?;
            let body_size = u64::from(u16::from_le_bytes(header[4..6].try_into()?));
            directory_end = directory_end
                .checked_add(6 + body_size)
                .context("ZIP central-directory extent trailer overflows")?;
            ensure!(
                directory_end <= archive.eocd_offset(),
                "ZIP central-directory extent trailer is outside its end record"
            );
        }
    }
    // The iterator can recognize a ZIP64 end record inside a trailer.
    ensure!(
        iterator_end == directory_end,
        "ZIP central-directory extent disagrees with the parsed end-record boundary"
    );
    if directory_end == archive.eocd_offset() {
        ensure!(
            end[4..8] == [0; 4] && end[8..10] == end[10..12],
            "ZIP end record single-disk counts or disk numbers are inconsistent"
        );
        let size = u64::from(u32::from_le_bytes(end[12..16].try_into()?));
        let offset = u64::from(u32::from_le_bytes(end[16..20].try_into()?));
        ensure!(
            offset == archive.directory_offset() && offset.checked_add(size) == Some(directory_end),
            "ZIP central-directory extent does not match its end record"
        );
    } else {
        let signature = read_fixed::<4>(archive.get_ref(), directory_end, archive.eocd_offset())?;
        ensure!(
            signature == *b"PK\x06\x06",
            "ZIP central-directory extent contains unreferenced bytes after its records"
        );
        let zip64 = read_fixed::<56>(archive.get_ref(), directory_end, archive.eocd_offset())?;
        ensure!(
            zip64[16..24] == [0; 8] && zip64[24..32] == zip64[32..40],
            "ZIP64 end record single-disk counts or disk numbers are inconsistent"
        );
        let size = u64::from_le_bytes(zip64[40..48].try_into()?);
        let offset = u64::from_le_bytes(zip64[48..56].try_into()?);
        ensure!(
            offset == archive.directory_offset() && offset.checked_add(size) == Some(directory_end),
            "ZIP central-directory extent does not match its ZIP64 end record"
        );
        let locator_offset = archive
            .eocd_offset()
            .checked_sub(20)
            .context("ZIP64 locator is outside its end record")?;
        let locator = read_fixed::<20>(archive.get_ref(), locator_offset, archive.eocd_offset())?;
        let record_size = u64::from_le_bytes(zip64[4..12].try_into()?);
        let record_end = directory_end
            .checked_add(12)
            .and_then(|offset| offset.checked_add(record_size));
        ensure!(
            record_size >= 44
                && record_end == Some(locator_offset)
                && locator[..4] == *b"PK\x06\x07"
                && u64::from_le_bytes(locator[8..16].try_into()?) == directory_end,
            "ZIP central-directory extent has inconsistent ZIP64 end-record/locator adjacency"
        );
        ensure!(
            locator[4..8] == [0; 4] && locator[16..20] == 1_u32.to_le_bytes(),
            "ZIP64 locator single-disk fields are inconsistent"
        );
        let classic_size = u32::from_le_bytes(end[12..16].try_into()?);
        let classic_offset = u32::from_le_bytes(end[16..20].try_into()?);
        let classic_disk = u16::from_le_bytes(end[4..6].try_into()?);
        let classic_directory_disk = u16::from_le_bytes(end[6..8].try_into()?);
        let classic_disk_count = u16::from_le_bytes(end[8..10].try_into()?);
        let classic_total_count = u16::from_le_bytes(end[10..12].try_into()?);
        let zip64_count = u64::from_le_bytes(zip64[24..32].try_into()?);
        ensure!(
            matches!(classic_disk, 0 | u16::MAX)
                && matches!(classic_directory_disk, 0 | u16::MAX)
                && (classic_size == u32::MAX || u64::from(classic_size) == size)
                && (classic_offset == u32::MAX || u64::from(classic_offset) == offset)
                && (classic_disk_count == u16::MAX || u64::from(classic_disk_count) == zip64_count)
                && (classic_total_count == u16::MAX
                    || u64::from(classic_total_count) == zip64_count),
            "ZIP central-directory extent has inconsistent classic/ZIP64 declarations"
        );
    }
    Ok(())
}

fn read_fixed<const N: usize>(
    reader: &impl ReaderAt,
    offset: u64,
    archive_size: u64,
) -> anyhow::Result<[u8; N]> {
    let end = offset
        .checked_add(N as u64)
        .context("ZIP central-directory extent read overflows")?;
    ensure!(
        end <= archive_size,
        "ZIP central-directory extent is outside the archive"
    );
    let mut bytes = [0_u8; N];
    reader
        .read_exact_at(&mut bytes, offset)
        .context("cannot read ZIP central-directory extent metadata")?;
    Ok(bytes)
}
