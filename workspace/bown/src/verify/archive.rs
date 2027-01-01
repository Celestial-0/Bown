mod directory;

use crate::contract::{
    ArchivePath, Inventory, MAX_PAYLOAD_FILE_BYTES, MAX_PAYLOAD_FILES, MAX_TOTAL_PAYLOAD_BYTES,
    Payload,
};
use crate::stream::copy_measured;
use anyhow::{Context, ensure};
use rawzip::extra_fields::{ExtraFieldId, ExtraFields};
use rawzip::{
    CompressionMethod as RawCompressionMethod, MAX_CENTRAL_DIRECTORY_RECORD_SIZE, ReaderAt,
    ZipArchive, ZipFileHeaderRecord, ZipLocator,
};
use std::collections::BTreeSet;
use std::io::sink;
use std::ops::Range;

pub(super) fn verify_archive_contents<R: ReaderAt>(
    reader: R,
    inventory: &Inventory,
) -> anyhow::Result<(R, Range<u64>)> {
    let archive_size = inventory.archive_size_bytes();
    let mut directory_buffer = vec![0_u8; MAX_CENTRAL_DIRECTORY_RECORD_SIZE];
    let archive = ZipLocator::new()
        .locate_in_reader(reader, &mut directory_buffer, archive_size)
        .map_err(|(_, error)| error)
        .context("malformed or unsupported ZIP archive")?;
    let mut accounting = ArchiveAccounting::new(&archive, inventory)?;
    let mut local_buffer = vec![0_u8; MAX_CENTRAL_DIRECTORY_RECORD_SIZE];
    let mut entries = archive.entries(&mut directory_buffer);
    while let Some(record) = entries
        .next_entry()
        .context("malformed ZIP central directory")?
    {
        // Reject shared local headers before a second read can mask the error.
        let end = accounting.advance_directory(&record, archive.eocd_offset())?;
        let entry = CentralEntry::parse(&archive, record, end, inventory)?;
        let expected = accounting.claim_path(&entry.path)?;
        let size = entry.verify_storage()?;
        accounting.add_payload_size(size)?;
        entry.verify_sizes(expected)?;
        accounting.claim_local_header(entry.record.local_header_offset())?;
        let local =
            entry.verify_local_payload(&archive, &mut local_buffer, archive_size, expected)?;
        accounting.local_records.push(local);
    }
    let executable = accounting.finish(&archive, entries.next_offset())?;
    Ok((archive.into_inner(), executable))
}

struct CentralEntry<'a> {
    record: ZipFileHeaderRecord<'a>,
    path: ArchivePath,
    is_executable: bool,
}

impl<'a> CentralEntry<'a> {
    fn parse(
        archive: &ZipArchive<impl ReaderAt>,
        record: ZipFileHeaderRecord<'a>,
        record_end: u64,
        inventory: &Inventory,
    ) -> anyhow::Result<Self> {
        let raw = record.file_path();
        let path =
            std::str::from_utf8(raw.as_ref()).context("ZIP entry path is not valid UTF-8")?;
        let path =
            ArchivePath::parse(path).context("ZIP entry has an unsafe or unsupported path")?;
        ensure!(
            path.as_str().as_bytes() == raw.as_ref(),
            "ZIP entry path is not canonical"
        );
        verify_filename_extras(record.extra_fields(), &path)?;
        let is_executable = path.as_str() == inventory.executable().as_str();
        let unix_mode = inventory.target().required_unix_mode(is_executable);
        directory::verify_entry_header(archive, &record, record_end, unix_mode)?;
        ensure!(!record.is_dir(), "ZIP archive contains a directory entry");
        Ok(Self {
            record,
            path,
            is_executable,
        })
    }

    fn verify_storage(&self) -> anyhow::Result<u64> {
        let path = self.path.as_str();
        ensure!(
            self.record.compression_method() == RawCompressionMethod::STORE,
            "ZIP payload compression method is unsupported for {path:?}"
        );
        let flags = self.record.flags();
        ensure!(
            !flags.is_encrypted()
                && !flags.has_strong_encryption()
                && !flags.is_masked()
                && !flags.has_data_descriptor()
                && flags.bits() & !0x0800 == 0,
            "ZIP payload uses encryption, a data descriptor, or unsupported flags: {path:?}"
        );
        let file_type = self.record.mode().value() & 0o170000;
        ensure!(
            file_type == 0 || file_type == 0o100000,
            "ZIP archive contains a non-regular or symlink-style entry {path:?}"
        );
        let size = self.record.uncompressed_size_hint();
        ensure!(
            size <= MAX_PAYLOAD_FILE_BYTES,
            "ZIP payload exceeds the 2 GiB per-file limit: {path:?}"
        );
        Ok(size)
    }

    fn verify_sizes(&self, expected: &Payload) -> anyhow::Result<()> {
        let size = self.record.uncompressed_size_hint();
        verify_payload_size(size, expected)?;
        ensure!(
            self.record.compressed_size_hint() == size,
            "stored ZIP payload has inconsistent compressed and uncompressed sizes: {:?}",
            self.path.as_str()
        );
        Ok(())
    }

    fn verify_local_payload(
        self,
        archive: &ZipArchive<impl ReaderAt>,
        buffer: &mut [u8],
        archive_size: u64,
        expected: &Payload,
    ) -> anyhow::Result<LocalRecord> {
        let path = self.path.as_str();
        let invalid_header = || format!("invalid ZIP local header for {path:?}");
        let entry = archive
            .get_entry(self.record.wayfinder())
            .with_context(invalid_header)?;
        let local = entry.local_header(buffer).with_context(invalid_header)?;
        ensure!(
            local.file_path().as_ref() == self.record.file_path().as_ref(),
            "ZIP local and central entry paths disagree for {path:?}"
        );
        verify_filename_extras(local.extra_fields(), &self.path)?;
        ensure!(
            local.flags() == self.record.flags()
                && local.compression_method() == RawCompressionMethod::STORE
                && local.crc32() == self.record.crc32()
                && local.compressed_size_hint() == self.record.compressed_size_hint()
                && local.uncompressed_size_hint() == self.record.uncompressed_size_hint(),
            "ZIP local and central metadata disagree for {path:?}"
        );
        let (start, end) = entry.compressed_data_range();
        ensure!(
            start <= end && end <= archive_size,
            "ZIP payload range is outside the archive: {path:?}"
        );

        let measured = copy_measured(
            entry.verifying_reader(entry.reader()),
            sink(),
            expected.size_bytes().min(MAX_PAYLOAD_FILE_BYTES),
        )
        .with_context(|| format!("cannot read ZIP payload {path:?}"))?;
        verify_payload_size(measured.size_bytes, expected)?;
        ensure!(
            measured.sha256 == expected.sha256(),
            "ZIP payload SHA-256 does not match its inventory: {path:?}"
        );
        Ok(LocalRecord {
            header_offset: self.record.local_header_offset(),
            data: start..end,
            is_executable: self.is_executable,
        })
    }
}

fn verify_payload_size(size: u64, expected: &Payload) -> anyhow::Result<()> {
    ensure!(
        size == expected.size_bytes(),
        "ZIP payload size does not match its inventory: {:?}",
        expected.path().as_str()
    );
    Ok(())
}

struct LocalRecord {
    header_offset: u64,
    data: Range<u64>,
    is_executable: bool,
}

struct ArchiveAccounting<'a> {
    inventory: &'a Inventory,
    seen_paths: BTreeSet<String>,
    seen_local_headers: BTreeSet<u64>,
    local_records: Vec<LocalRecord>,
    directory_end: u64,
    total_bytes: u64,
}

impl<'a> ArchiveAccounting<'a> {
    fn new(archive: &ZipArchive<impl ReaderAt>, inventory: &'a Inventory) -> anyhow::Result<Self> {
        ensure!(
            archive.end_offset() == inventory.archive_size_bytes(),
            "ZIP archive contains trailing bytes after its end record"
        );
        ensure!(
            archive.entries_hint() <= MAX_PAYLOAD_FILES as u64,
            "ZIP archive entry count exceeds {MAX_PAYLOAD_FILES}"
        );
        Ok(Self {
            inventory,
            seen_paths: BTreeSet::new(),
            seen_local_headers: BTreeSet::new(),
            local_records: Vec::with_capacity(inventory.payload().len()),
            directory_end: archive.directory_offset(),
            total_bytes: 0,
        })
    }

    fn advance_directory(
        &mut self,
        record: &ZipFileHeaderRecord<'_>,
        eocd_offset: u64,
    ) -> anyhow::Result<u64> {
        ensure!(
            self.local_records.len() < MAX_PAYLOAD_FILES,
            "ZIP archive entry count exceeds {MAX_PAYLOAD_FILES}"
        );
        // The iterator can skip trailer bytes, so measure each record independently.
        ensure!(
            record.central_directory_offset() == self.directory_end,
            "ZIP central-directory extent contains noncontiguous records"
        );
        // Each variable-length area is u16-bounded by the wire format.
        let record_size = 46
            + record.file_path().as_ref().len() as u64
            + record.extra_fields().remaining_bytes().len() as u64
            + record.comment().as_bytes().len() as u64;
        self.directory_end = self
            .directory_end
            .checked_add(record_size)
            .context("ZIP central-directory extent overflows")?;
        ensure!(
            self.directory_end <= eocd_offset,
            "ZIP central-directory extent is outside its end record"
        );
        Ok(self.directory_end)
    }

    fn claim_path(&mut self, path: &ArchivePath) -> anyhow::Result<&'a Payload> {
        let path = path.as_str();
        ensure!(
            self.seen_paths.insert(path.to_ascii_lowercase()),
            "ZIP archive contains a duplicate or colliding entry path {path:?}"
        );
        self.inventory
            .payload_at(path)
            .with_context(|| format!("ZIP archive contains extra payload {path:?}"))
    }

    fn add_payload_size(&mut self, size: u64) -> anyhow::Result<()> {
        self.total_bytes = self
            .total_bytes
            .checked_add(size)
            .context("ZIP payload size overflow")?;
        ensure!(
            self.total_bytes <= MAX_TOTAL_PAYLOAD_BYTES,
            "ZIP payload exceeds the 4 GiB total limit"
        );
        Ok(())
    }

    fn claim_local_header(&mut self, offset: u64) -> anyhow::Result<()> {
        ensure!(
            self.seen_local_headers.insert(offset),
            "ZIP archive contains multiple entries referencing one local header"
        );
        Ok(())
    }

    fn finish(
        self,
        archive: &ZipArchive<impl ReaderAt>,
        iterator_end: u64,
    ) -> anyhow::Result<Range<u64>> {
        directory::verify_directory_extent(
            archive,
            self.directory_end,
            iterator_end,
            self.inventory.archive_size_bytes(),
        )?;
        let count = self.local_records.len();
        ensure!(
            count as u64 == archive.entries_hint(),
            "ZIP central directory entry count does not match its end record"
        );
        // Unique exact matches plus equal counts prove every inventory path was present.
        ensure!(
            count == self.inventory.payload().len(),
            "ZIP archive regular-file set does not match its inventory"
        );
        self.verify_local_coverage(archive.directory_offset())
    }

    fn verify_local_coverage(mut self, directory_offset: u64) -> anyhow::Result<Range<u64>> {
        self.local_records
            .sort_unstable_by_key(|record| (record.data.start, record.data.end));
        for pair in self.local_records.windows(2) {
            ensure!(
                pair[0].data.end <= pair[1].data.start,
                "ZIP archive contains overlapping payload data"
            );
        }
        self.local_records
            .sort_unstable_by_key(|record| record.header_offset);
        let mut next_offset = 0_u64;
        let mut executable = None;
        for record in self.local_records {
            ensure!(
                record.header_offset == next_offset && record.data.start >= record.header_offset,
                "ZIP archive contains gaps, prepended data, or unreferenced local records"
            );
            next_offset = record.data.end;
            if record.is_executable {
                executable = Some(record.data);
            }
        }
        ensure!(
            next_offset == directory_offset,
            "ZIP archive contains unreferenced bytes before its central directory"
        );
        executable.context("missing executable entry")
    }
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
            // Unknown extra fields can encode alternate filenames or links.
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
