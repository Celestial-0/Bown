//! Capture declared release inputs and assemble the complete unsigned candidate.

mod archive;
#[cfg(all(test, windows))]
mod tests;

use crate::contract::{
    ArchivePath, CONFIG_MAX_BYTES, Configuration, INVENTORY_FILE, Inventory,
    MAX_PAYLOAD_FILE_BYTES, MAX_TOTAL_PAYLOAD_BYTES, Payload,
};
use crate::native::{
    CheckedFile, CheckedTarget, Stage, StageEntry, absolute_from_current_dir,
    ensure_regular_file_without_reparse, overlaps, reject_reparse_path_components, resolve_input,
};
use crate::pe::validate_x64_pe;
use crate::stream::{Measurement, capture_payload, hash_reader};
use crate::{ARCHIVE_FILE, MAX_ARCHIVE_BYTES};
use anyhow::{Context, ensure};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Release candidate created by [`package()`]. Dropping the receipt leaves both files in place.
#[derive(Debug)]
pub struct PackageReceipt {
    /// Application name recorded in the inventory.
    pub application_name: String,
    /// Application SemVer version recorded in the inventory.
    pub application_version: String,
    /// Release target, `x86_64-pc-windows-msvc`.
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

/// Its private constructor is the successful end of capture_and_assemble below.
/// Native finalization consumes this proof of completion and the same owned resources.
pub(crate) struct PreparedOutput {
    stage: Stage,
    target: CheckedTarget,
    receipt: PackageReceipt,
}

impl PreparedOutput {
    pub(crate) fn into_parts(self) -> (Stage, CheckedTarget, PackageReceipt) {
        (self.stage, self.target, self.receipt)
    }
}

/// Package a prebuilt Windows x64 PE32+ executable and its declared files.
///
/// Both arguments may be absolute or relative to the working directory.
/// `config_path` names a version-1 TOML file (up to 1 MiB) like the one written
/// by [`crate::initialize`]. Each `source` names a regular file relative to the
/// configuration directory. Each `destination` names a path inside the ZIP.
/// Use `/` separators and the mapping rules in [`crate::InitOptions`].
/// Destinations must be unique ignoring ASCII case, and a file cannot also
/// serve as a directory. Bown includes only explicitly mapped files.
///
/// `output_path` must name a new directory with an existing parent, outside
/// the configuration directory. Bown stages copies of the inputs alongside an
/// uncompressed ZIP, so allow space for both. It moves the completed directory
/// into place without overwriting anything. The directory contains only
/// `candidate.zip` and `inventory.json`, which records the size and SHA-256
/// digest of the archive and each payload file.
///
/// # Errors
///
/// Returns an error for invalid configuration, missing or unsupported inputs,
/// colliding destinations, overlapping input and output directories, or I/O
/// failures. The limits are 1,024 mappings including the executable, 2 GiB per
/// file and 4 GiB total, counting a reused source once per destination.
/// If cleanup also fails, the error contains an
/// [`OperationFailure`](crate::OperationFailure).
pub fn package(config_path: &Path, output_path: &Path) -> anyhow::Result<PackageReceipt> {
    prepare(config_path, output_path)?.commit()
}

fn prepare(config_path: &Path, output_path: &Path) -> anyhow::Result<PreparedOutput> {
    let absolute_config = absolute_from_current_dir(config_path)?;
    reject_reparse_path_components(&absolute_config).context("invalid configuration path")?;
    ensure_regular_file_without_reparse(&absolute_config).context("invalid configuration file")?;
    let config_file = absolute_config;
    let config_path = fs::canonicalize(&config_file)
        .with_context(|| format!("cannot resolve configuration {}", config_path.display()))?;
    let config_file = CheckedFile::open(&config_path)?;
    ensure!(
        config_file.metadata()?.len() <= CONFIG_MAX_BYTES,
        "configuration exceeds 1 MiB"
    );
    let mut config_contents = String::new();
    config_file
        .take(CONFIG_MAX_BYTES + 1)
        .read_to_string(&mut config_contents)?;
    ensure!(
        config_contents.len() as u64 <= CONFIG_MAX_BYTES,
        "configuration exceeds 1 MiB"
    );
    let config = Configuration::parse_toml(&config_contents)?;
    let input_root = config_path
        .parent()
        .context("configuration file has no parent directory")?;

    let source = resolve_input(input_root, config.executable().source())?;
    let mut inputs = vec![(config.executable().destination().clone(), source)];
    for mapping in config.files() {
        inputs.push((
            mapping.destination().clone(),
            resolve_input(input_root, mapping.source())?,
        ));
    }
    inputs.sort_by(|left, right| left.0.as_str().cmp(right.0.as_str()));
    let mut input_bytes = 0_u64;
    for (_, source) in &inputs {
        let size = fs::metadata(source)?.len();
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
        target: config.target(),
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
    let mut staged = Vec::new();
    let mut staged_bytes = 0_u64;
    for (path, source) in inputs {
        let (entry, measured) = capture(stage, &source, MAX_TOTAL_PAYLOAD_BYTES - staged_bytes)?;
        staged_bytes += measured.size_bytes;
        if path.as_str() == config.executable().destination().as_str() {
            validate_x64_pe(stage.open_entry(&entry)?, measured.size_bytes)?;
        }
        staged.push(StagedPayload {
            entry,
            inventory: Payload::record(path, measured)?,
        });
    }

    let mut archive = archive::CandidateArchive::new(stage.create_archive()?);
    for file in &staged {
        archive.add(stage.open_entry(&file.entry)?, &file.inventory)?;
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
