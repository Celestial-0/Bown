//! Validate an untrusted inventory and inspect its archive without extraction or execution.

mod archive;

#[cfg(test)]
mod tests;

use crate::MAX_ARCHIVE_BYTES;
use crate::contract::{INVENTORY_MAX_BYTES, Inventory};
use crate::native::{CheckedFile, absolute_from_current_dir};
use crate::stream::{Measurement, copy_measured};
use anyhow::{Context, ensure};
use rawzip::{FileReader, RangeReader, ReaderAt};
use std::io::{Read, sink};
use std::path::Path;

/// A completed integrity check against the supplied inventory, not publisher authentication.
/// The check describes the held archive during verification, not its future contents.
#[derive(Debug)]
pub struct IntegrityReport {
    pub archive_filename: String,
    pub archive_size_bytes: u64,
    pub payload_count: usize,
}

/// Verify recorded archive and payload integrity without extracting or executing candidate contents.
pub fn verify(inventory_path: &Path) -> anyhow::Result<IntegrityReport> {
    ReadOnlyArchive::open(inventory_path)?.verify()
}

// The protected inventory and the same archive reader live until completion or error.
// Only consuming completion can produce an integrity report.
struct ReadOnlyArchive<R> {
    inventory: Inventory,
    _inventory_file: CheckedFile,
    reader: R,
    archive_size: u64,
}

impl ReadOnlyArchive<FileReader> {
    fn open(inventory_path: &Path) -> anyhow::Result<Self> {
        let absolute_inventory = absolute_from_current_dir(inventory_path)?;
        let mut inventory_file =
            CheckedFile::open(&absolute_inventory).context("invalid release inventory file")?;
        let inventory_metadata = inventory_file.metadata()?;
        ensure!(
            inventory_metadata.len() <= INVENTORY_MAX_BYTES,
            "release inventory exceeds 1 MiB"
        );
        let mut inventory_bytes = Vec::with_capacity(inventory_metadata.len() as usize);
        Read::by_ref(&mut inventory_file)
            .take(INVENTORY_MAX_BYTES + 1)
            .read_to_end(&mut inventory_bytes)
            .context("cannot read release inventory")?;
        ensure!(
            inventory_bytes.len() as u64 <= INVENTORY_MAX_BYTES,
            "release inventory exceeds 1 MiB"
        );
        let inventory_basename = absolute_inventory
            .file_name()
            .and_then(|name| name.to_str());
        let inventory = Inventory::parse_json(&inventory_bytes, inventory_basename)?;
        let parent = absolute_inventory
            .parent()
            .context("release inventory has no parent directory")?;
        let archive_file = CheckedFile::open(&parent.join(inventory.archive_filename().as_str()))
            .context("invalid release archive file")?;
        let archive_size = archive_file.metadata()?.len();
        ensure!(
            archive_size <= MAX_ARCHIVE_BYTES,
            "release archive exceeds the 4 GiB payload limit plus 1 MiB of ZIP metadata"
        );
        ensure!(
            archive_size == inventory.archive_size_bytes(),
            "release archive size does not match its inventory"
        );
        Ok(Self {
            inventory,
            _inventory_file: inventory_file,
            reader: FileReader::from(archive_file.into_file()),
            archive_size,
        })
    }
}

impl<R: ReaderAt> ReadOnlyArchive<R> {
    fn verify(mut self) -> anyhow::Result<IntegrityReport> {
        let measured = measure_archive(&self.reader)?;
        ensure!(
            measured.size_bytes == self.archive_size,
            "release archive size does not match its inventory"
        );
        ensure!(
            measured.sha256 == self.inventory.archive_sha256(),
            "release archive SHA-256 does not match its inventory"
        );

        self.reader = archive::verify_archive_contents(self.reader, &self.inventory)?;
        let measured = measure_archive(&self.reader)
            .context("cannot recheck release archive after ZIP inspection")?;
        ensure!(
            measured.size_bytes == self.archive_size
                && measured.sha256 == self.inventory.archive_sha256(),
            "release archive changed during verification"
        );

        Ok(IntegrityReport {
            archive_filename: self.inventory.archive_filename().as_str().to_owned(),
            archive_size_bytes: self.archive_size,
            payload_count: self.inventory.payload().len(),
        })
    }
}

fn measure_archive(reader: &impl ReaderAt) -> anyhow::Result<Measurement> {
    copy_measured(
        RangeReader::new(reader, 0..MAX_ARCHIVE_BYTES + 1),
        sink(),
        MAX_ARCHIVE_BYTES,
    )
    .context("cannot hash bounded release archive")
}
