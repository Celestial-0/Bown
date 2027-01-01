mod archive;
#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
mod tests;

use crate::contract::{
    ArchivePath, CONFIG_MAX_BYTES, Configuration, INVENTORY_FILE, Inventory,
    MAX_PAYLOAD_FILE_BYTES, MAX_TOTAL_PAYLOAD_BYTES, Payload,
};
use crate::native::{
    CheckedFile, CheckedTarget, Stage, StageEntry, absolute_from_current_dir,
    ensure_regular_file_without_reparse, overlaps, reject_reparse_path_components, resolve_input,
};
use crate::stream::{Measurement, capture_payload, hash_reader, read_document};
use crate::{ARCHIVE_FILE, MAX_ARCHIVE_BYTES};
use anyhow::{Context, ensure};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Details of the release candidate that [`package()`] created.
/// If you drop the receipt, both files stay in place.
#[derive(Debug)]
pub struct PackageReceipt {
    /// Application name recorded in the inventory.
    pub application_name: String,
    /// Application SemVer version recorded in the inventory.
    pub application_version: String,
    /// Release target from the validated configuration.
    pub target: &'static str,
    /// Absolute path to the unsigned release archive, `candidate.zip`.
    pub archive_path: PathBuf,
    /// Absolute path to `inventory.json`. Pass this to [`crate::verify()`].
    pub inventory_path: PathBuf,
}

struct StagedPayload {
    entry: StageEntry,
    inventory: Payload,
}

/// Created after capture and assembly close all writers and protected readers.
struct PreparedOutput {
    stage: Stage,
    target: CheckedTarget,
    receipt: PackageReceipt,
}

impl PreparedOutput {
    fn commit(self) -> anyhow::Result<PackageReceipt> {
        self.stage.move_directory(self.target)?;
        Ok(self.receipt)
    }

    #[cfg(test)]
    fn commit_with(self, hook: impl FnOnce(&Path)) -> anyhow::Result<PackageReceipt> {
        self.stage.before_move(hook);
        self.commit()
    }
}

/// Package a prebuilt x86-64 PE32+ or ELF64 executable and its declared files.
///
/// For each argument, use an absolute path or a path relative to the working
/// directory. Set `config_path` to the path of a TOML configuration
/// file, such as the file that [`crate::initialize`] creates. The maximum
/// configuration file size is 1 MiB.
///
/// Each `source` names a regular file relative to the configuration directory.
/// Each `destination` specifies a path in the ZIP archive. Use `/` separators
/// and the mapping rules in [`crate::InitOptions`]. Bown rejects duplicate
/// destinations even if they differ in ASCII letter case. A file path cannot
/// also serve as a directory. Bown includes only the files you list.
///
/// Set `output_path` to a new directory outside the configuration directory.
/// The parent directory must exist. Allow space for both the temporary copies
/// of the input files and the uncompressed ZIP archive. Bown moves the complete
/// directory to the final path without replacing existing output.
///
/// The new directory contains only `candidate.zip` and `inventory.json`.
/// The inventory records the size and SHA-256 digest of the archive and each
/// file in it.
///
/// # Errors
///
/// The function returns an error for an invalid configuration, missing or
/// unsupported inputs, or an I/O failure. It also rejects conflicting
/// destinations and overlapping input and output directories.
///
/// The limit is 1,024 mappings, including the executable. Each file can be up
/// to 2 GiB. The total payload limit is 4 GiB. Bown counts each source once
/// per destination.
/// If cleanup also fails, the error contains an
/// [`OperationFailure`](crate::OperationFailure).
pub fn package(config_path: &Path, output_path: &Path) -> anyhow::Result<PackageReceipt> {
    prepare(config_path, output_path)?.commit()
}

fn read_config_text(input: impl Read) -> anyhow::Result<String> {
    read_document(input, CONFIG_MAX_BYTES, String::new(), Read::read_to_string)?
        .context("configuration exceeds 1 MiB")
}

fn prepare(config_path: &Path, output_path: &Path) -> anyhow::Result<PreparedOutput> {
    let absolute_config = absolute_from_current_dir(config_path)?;
    reject_reparse_path_components(&absolute_config).context("invalid configuration path")?;
    ensure_regular_file_without_reparse(&absolute_config).context("invalid configuration file")?;
    let config_file = CheckedFile::open(&absolute_config)?;
    let config_path = fs::canonicalize(&absolute_config)
        .with_context(|| format!("cannot resolve configuration {}", config_path.display()))?;
    ensure!(
        config_file.metadata()?.len() <= CONFIG_MAX_BYTES,
        "configuration exceeds 1 MiB"
    );
    let config_contents = read_config_text(config_file)?;
    let config = Configuration::parse_toml(&config_contents)?;
    let input_root = config_path
        .parent()
        .context("configuration file has no parent directory")?;

    let mappings = config.mappings();
    let mut inputs = Vec::with_capacity(mappings.size_hint().0);
    for mapping in mappings {
        inputs.push((
            mapping.destination().clone(),
            resolve_input(input_root, mapping.source())?,
        ));
    }
    inputs.sort_unstable_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
    let mut input_bytes = 0_u64;
    for (_, source) in &inputs {
        let size = fs::symlink_metadata(source)?.len();
        ensure!(
            size <= MAX_PAYLOAD_FILE_BYTES,
            "declared file exceeds the 2 GiB package input limit"
        );
        input_bytes = input_bytes
            .checked_add(size)
            .context("payload size overflow")?;
        ensure!(
            input_bytes <= MAX_TOTAL_PAYLOAD_BYTES,
            "release input exceeds the 4 GiB total payload limit"
        );
    }
    let output = CheckedTarget::resolve(output_path, "output directory")?;
    ensure!(
        !overlaps(output.final_path(), input_root),
        "output directory must be outside the configuration/input directory",
    );
    for (_, source) in &inputs {
        ensure!(
            !overlaps(output.final_path(), source),
            "output directory overlaps a declared input",
        );
    }
    ensure!(
        !output.final_path().exists(),
        "output directory already exists; choose a fresh path",
    );

    let mut stage = Stage::beside(&output)?;
    if let Err(primary) = capture_and_assemble(&mut stage, inputs, &config) {
        return Err(stage.abort(primary));
    }
    let receipt = PackageReceipt {
        application_name: config.application_name().to_owned(),
        application_version: config.application_version().to_owned(),
        target: config.target().name(),
        archive_path: output.final_path().join(ARCHIVE_FILE),
        inventory_path: output.final_path().join(INVENTORY_FILE),
    };
    Ok(PreparedOutput {
        stage,
        target: output,
        receipt,
    })
}

fn capture_and_assemble(
    stage: &mut Stage,
    inputs: Vec<(ArchivePath, PathBuf)>,
    config: &Configuration,
) -> anyhow::Result<()> {
    let mut staged = Vec::with_capacity(inputs.len());
    let mut staged_bytes = 0_u64;
    let executable = config.executable().destination().as_str();
    for (path, source) in inputs {
        let (entry, measured) = capture(stage, &source, MAX_TOTAL_PAYLOAD_BYTES - staged_bytes)?;
        staged_bytes += measured.size_bytes;
        if path.as_str() == executable {
            config
                .target()
                .validate_executable(stage.open_entry(&entry)?, measured.size_bytes)?;
        }
        staged.push(StagedPayload {
            entry,
            inventory: Payload::record(path, measured)?,
        });
    }

    let mut archive = archive::CandidateArchive::new(stage.create_archive()?, config.target());
    for file in &staged {
        archive.add(
            stage.open_entry(&file.entry)?,
            &file.inventory,
            file.inventory.path().as_str() == executable,
        )?;
    }
    let archive_file = archive.finish()?;
    archive_file.sync_all()?;
    drop(archive_file);
    let mut payload = Vec::with_capacity(staged.len());
    for file in staged {
        stage.remove_entry(file.entry)?;
        payload.push(file.inventory);
    }
    let mut archive_file = stage.open_archive()?;
    let archive_size = archive_file.metadata()?.len();
    ensure!(
        archive_size <= MAX_ARCHIVE_BYTES,
        "release archive exceeds its supported size bound"
    );
    let measured_archive = hash_reader(&mut archive_file, MAX_ARCHIVE_BYTES)?;
    ensure!(
        measured_archive.size_bytes == archive_size,
        "release archive changed while hashing"
    );
    drop(archive_file);

    let inventory = Inventory::for_package(config, payload, measured_archive)?;
    let inventory_bytes = inventory.to_pretty_json()?;
    let mut inventory_file = stage.create_inventory()?;
    inventory_file.write_all(&inventory_bytes)?;
    inventory_file.sync_all()?;
    drop(inventory_file);

    Ok(())
}

fn capture(
    stage: &mut Stage,
    source: &Path,
    remaining: u64,
) -> anyhow::Result<(StageEntry, Measurement)> {
    let mut input = CheckedFile::open(source)?;
    let metadata = input.metadata()?;
    ensure!(metadata.is_file(), "declared input is not a regular file");
    let (entry, mut output) = stage.create_entry()?;
    let measured = capture_payload(&mut input, &mut output, metadata.len(), remaining)?;
    output.sync_all()?;
    Ok((entry, measured))
}
