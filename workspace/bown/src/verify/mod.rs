mod archive;
mod imports;
mod layout;
mod publisher;

#[cfg(test)]
mod tests;

pub use self::imports::{ImportAdvisory, ImportLocation, ImportReport};
use self::layout::LayoutAssertions;
use crate::MAX_ARCHIVE_BYTES;
use crate::contract::{INVENTORY_MAX_BYTES, Inventory};
use crate::native::{CheckedFile, absolute_from_current_dir};
use crate::stream::{Measurement, copy_measured, read_document};
use anyhow::{Context, ensure};
use rawzip::{FileReader, RangeReader, ReaderAt};
use std::io::{Read, sink};
use std::path::Path;

/// Result of a successful call to [`verify()`]. The report describes the bytes
/// that Bown read. Either file can change after the function returns.
#[derive(Debug)]
pub struct IntegrityReport {
    /// Name of the ZIP archive in the same directory as the inventory.
    pub archive_filename: String,
    /// Size of the entire ZIP in bytes, including archive metadata.
    pub archive_size_bytes: u64,
    /// Number of verified regular files in the ZIP, including the executable.
    pub payload_count: usize,
}

/// Optional checks to apply while verifying a release candidate.
///
/// Use the builder methods to configure requested checks. The private fields
/// leave room for additional verification options in later releases.
#[derive(Default)]
pub struct VerificationOptions<'a> {
    publisher: Option<PublisherPolicy<'a>>,
    expected_layout: Option<&'a Path>,
    imports: bool,
}

impl<'a> VerificationOptions<'a> {
    /// Authenticate the exact inventory bytes before interpreting the inventory.
    #[must_use]
    pub fn with_publisher(mut self, policy: PublisherPolicy<'a>) -> Self {
        self.publisher = Some(policy);
        self
    }

    /// Require the archive to satisfy independent layout rules in this TOML file.
    ///
    /// A relative path is resolved from the caller's current working directory.
    #[must_use]
    pub fn with_expected_layout(mut self, path: &'a Path) -> Self {
        self.expected_layout = Some(path);
        self
    }

    /// Inspect static Windows imports without loading the executable or its DLLs.
    #[must_use]
    pub fn with_imports(mut self) -> Self {
        self.imports = true;
        self
    }
}

/// Result of a successful verification with all requested checks applied.
#[non_exhaustive]
pub struct VerificationReport {
    /// Recorded inventory and archive integrity result.
    pub integrity: IntegrityReport,
    /// Authenticated principal under the supplied policy, if requested.
    pub publisher: Option<PublisherReport>,
    /// Evidence for requested independent layout checks, if any.
    pub layout: Option<LayoutAssertionReport>,
    /// Static import advice, if requested. Missing DLLs do not fail verification.
    pub imports: Option<ImportReport>,
}

/// Independent publisher policy and detached inventory signature.
/// Relative paths use the caller's working directory. Obtain the expected
/// principal, allowed signers and revocations independently of the candidate.
pub struct PublisherPolicy<'a> {
    /// Armored Ed25519 SSHSIG for the `bown-inventory` namespace.
    pub signature: &'a Path,
    /// UTF-8 allowed_signers file with literal principals and raw Ed25519 keys.
    pub allowed_signers: &'a Path,
    /// Expected literal principal, matched case-sensitively.
    pub principal: &'a str,
    /// Optional UTF-8 list of revoked Ed25519 public keys, one per line.
    pub revoked_keys: Option<&'a Path>,
}

/// Evidence of a valid signature under the reviewer's policy at local time.
/// This provides no trusted signing date, freshness or update authorization.
#[non_exhaustive]
pub struct PublisherReport {
    /// Principal authorized to sign the supplied inventory.
    pub principal: String,
}

/// Evidence that independent archive-layout assertions passed.
#[non_exhaustive]
pub struct LayoutAssertionReport {
    /// Number of independent paths checked in the archive.
    pub files_checked: usize,
}

/// Check a release archive against a Windows schema 1 or Linux schema 2 inventory.
///
/// Supply the path to the inventory, for example [`crate::PackageReceipt::inventory_path`].
/// Use an absolute path or a path relative to the working directory.
/// The `artifact.filename` field must name a separate regular file in the
/// same directory. Bown opens both files for reading only. It does not extract
/// or run any files.
///
/// Bown checks the ZIP structure and compares all file paths with the inventory.
/// It checks the size and SHA-256 digest of the archive and each file.
/// For Linux it also checks the Unix creator and regular-file modes. It does
/// not repeat the PE or ELF checks or authenticate the publisher. Use
/// [`verify_with_options`] to require a publisher signature or layout assertions.
///
/// Anyone who replaces both the inventory and the archive can make them match.
/// A match cannot identify the publisher or show that the application is safe to run.
///
/// # Errors
///
/// The function returns an error if it cannot read either file or if the
/// format is invalid or unsupported. It also returns an error if the paths,
/// sizes or digests do not match.
///
/// The inventory size limit is 1 MiB. The archive size limit is 4 GiB plus
/// 1 MiB for metadata. The payload limits of [`crate::package()`] also apply.
pub fn verify(inventory_path: &Path) -> anyhow::Result<IntegrityReport> {
    Ok(verify_with_options(inventory_path, VerificationOptions::default())?.integrity)
}

/// Check a release archive and apply each configured optional verification check.
///
/// This operation uses the same read-only inventory and archive handles as
/// [`verify`]. It returns only after the integrity check and every requested
/// assertion pass. A failed required check never falls back to ordinary
/// verification. Static imports are advisory. A Linux candidate gives
/// [`ImportReport::Unavailable`] on every host that requests the scan.
pub fn verify_with_options(
    inventory_path: &Path,
    options: VerificationOptions<'_>,
) -> anyhow::Result<VerificationReport> {
    ReadOnlyArchive::open(inventory_path, options.publisher.as_ref())?.verify(options)
}

// Keep both handles open through the final archive hash.
struct ReadOnlyArchive<R> {
    publisher: Option<PublisherReport>,
    inventory: Inventory,
    _inventory_file: CheckedFile,
    reader: R,
}

impl ReadOnlyArchive<FileReader> {
    fn open(inventory_path: &Path, policy: Option<&PublisherPolicy<'_>>) -> anyhow::Result<Self> {
        let absolute_inventory = absolute_from_current_dir(inventory_path)?;
        let mut inventory_file =
            CheckedFile::open(&absolute_inventory).context("invalid release inventory file")?;
        let inventory_metadata = inventory_file.metadata()?;
        ensure!(
            inventory_metadata.len() <= INVENTORY_MAX_BYTES,
            "release inventory exceeds 1 MiB"
        );
        let inventory_bytes = read_document(
            &mut inventory_file,
            INVENTORY_MAX_BYTES,
            Vec::with_capacity(inventory_metadata.len() as usize),
            Read::read_to_end,
        )
        .context("cannot read release inventory")?
        .context("release inventory exceeds 1 MiB")?;
        let publisher = policy
            .map(|policy| publisher::authenticate(&inventory_bytes, policy))
            .transpose()?;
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
            publisher,
            inventory,
            _inventory_file: inventory_file,
            reader: FileReader::from(archive_file.into_file()),
        })
    }
}

impl<R: ReaderAt> ReadOnlyArchive<R> {
    fn verify(mut self, options: VerificationOptions<'_>) -> anyhow::Result<VerificationReport> {
        let layout = options
            .expected_layout
            .map(|path| LayoutAssertions::open(path, self.inventory.executable()))
            .transpose()?;
        let archive_size = self.inventory.archive_size_bytes();
        let measured = measure_archive(&self.reader)?;
        ensure!(
            measured.size_bytes == archive_size,
            "release archive size does not match its inventory"
        );
        ensure!(
            measured.sha256 == self.inventory.archive_sha256(),
            "release archive SHA-256 does not match its inventory"
        );

        let (reader, executable) = archive::verify_archive_contents(self.reader, &self.inventory)?;
        self.reader = reader;
        let imports = options
            .imports
            .then(|| imports::inspect(&self.reader, executable, &self.inventory))
            .transpose()?;
        let measured = measure_archive(&self.reader)
            .context("cannot recheck release archive after ZIP inspection")?;
        ensure!(
            measured.size_bytes == archive_size
                && measured.sha256 == self.inventory.archive_sha256(),
            "release archive changed during verification"
        );

        Ok(VerificationReport {
            publisher: self.publisher,
            integrity: IntegrityReport {
                archive_filename: self.inventory.archive_filename().as_str().to_owned(),
                archive_size_bytes: archive_size,
                payload_count: self.inventory.payload().len(),
            },
            imports,
            layout: layout
                .map(|rules| rules.check(&self.inventory))
                .transpose()?,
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
