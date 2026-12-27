use crate::contract::{CONFIG_MAX_BYTES, Configuration, MAX_PAYLOAD_FILE_BYTES};
use crate::native::{CheckedFile, CheckedTarget, CleanupFailure, Stage, StageEntry, resolve_input};
use crate::pe::validate_x64_pe;
use anyhow::{Context, ensure};
use std::io::Write;
use std::path::PathBuf;

#[cfg(all(test, windows))]
mod tests;

/// Application identity and executable mapping for [`initialize`].
///
/// Both mapping paths use `/` separators. Each component must be a valid
/// Windows name of at most 180 UTF-8 bytes. Empty components, `.` and `..`
/// are rejected.
#[derive(Debug)]
pub struct InitOptions {
    /// New TOML file, absolute or relative to the working directory. Supply a
    /// Unicode path with an existing parent and an explicit filename.
    pub config_path: PathBuf,
    /// Application name (1–64 ASCII bytes). Use letters, digits, internal
    /// spaces, `.`, `_` or `-`, with at least one letter or digit.
    pub name: String,
    /// Application version in SemVer format, up to 128 bytes (e.g. `1.2.3`).
    pub app_version: String,
    /// Prebuilt executable relative to the **configuration directory**, such
    /// as `build/Demo.exe`. The path may contain up to 1,024 UTF-8 bytes.
    pub executable: String,
    /// Path from the ZIP root, up to 240 bytes of ASCII letters, digits,
    /// spaces, `.`, `_`, `-` and `/`. `None` uses the source filename alone;
    /// set this explicitly if that name falls outside the allowed character set.
    pub destination: Option<String>,
    /// Release target. Set this to `x86_64-pc-windows-msvc`.
    pub target: String,
}

/// Configuration created by [`initialize`]. Dropping the receipt leaves the file in place.
#[derive(Debug)]
pub struct InitReceipt {
    /// Application name written to the configuration.
    pub application_name: String,
    /// Application SemVer version written to the configuration.
    pub application_version: String,
    /// Absolute path to the new TOML file, suitable for [`crate::package()`].
    pub config_path: PathBuf,
    /// Failure to remove the staging directory after creating the file.
    /// The configuration is usable; do not retry initialization for this warning.
    pub cleanup_warning: Option<CleanupFailure>,
}

pub(crate) struct PreparedConfiguration {
    stage: Stage,
    entry: StageEntry,
    target: CheckedTarget,
    receipt: InitReceipt,
}

impl PreparedConfiguration {
    pub(crate) fn into_parts(self) -> (Stage, StageEntry, CheckedTarget, InitReceipt) {
        (self.stage, self.entry, self.target, self.receipt)
    }
}

/// Create a version-1 TOML configuration for a prebuilt Windows x64 application.
///
/// Checks the source file's PE32+ structure without running or moving it. The
/// new configuration maps only the main executable. Add a `[[files]]` entry
/// for each resource, DLL or notice before calling [`crate::package()`].
/// Check [`InitReceipt::cleanup_warning`] even on success.
///
/// # Errors
///
/// Returns an error for invalid options, an unreadable or unsupported executable
/// (including a DLL or a file over 2 GiB), an existing configuration path, or
/// failure to write or finalize the file. If cleanup also fails during abort,
/// the error contains an [`OperationFailure`](crate::OperationFailure).
pub fn initialize(options: InitOptions) -> anyhow::Result<InitReceipt> {
    prepare(options)?.commit()
}

fn prepare(options: InitOptions) -> anyhow::Result<PreparedConfiguration> {
    let InitOptions {
        config_path,
        name,
        app_version,
        executable,
        destination,
        target,
    } = options;
    let locator = config_path
        .to_str()
        .context("configuration file path must be valid Unicode")?;
    let final_component = locator.rsplit(['/', '\\']).next().unwrap_or_default();
    ensure!(
        !final_component.is_empty() && !matches!(final_component, "." | ".."),
        "configuration file path must end in an explicit filename, without a trailing separator, '.' or '..'"
    );
    let output = CheckedTarget::resolve(&config_path, "configuration file")?;
    let destination =
        destination.unwrap_or_else(|| executable.rsplit('/').next().unwrap_or_default().to_owned());
    let config =
        Configuration::for_initialization(name, app_version, target, executable, destination)
            .context("invalid initialization inputs")?;
    let mut contents = config.to_toml().context("invalid initialization inputs")?;
    contents.push_str(
        "\n# Sources are relative to this configuration's directory; use '/' separators.\n\
         # Add explicit runtime resources, DLLs and notices as needed. For example:\n\
         # [[files]]\n\
         # source = \"release build/resources/marker.svg\"\n\
         # destination = \"resources/marker.svg\"\n\
         #\n\
         # [[files]]\n\
         # source = \"release build/helper.dll\"\n\
         # destination = \"helper.dll\"\n\
         #\n\
         # [[files]]\n\
         # source = \"LICENSE-MIT\"\n\
         # destination = \"LICENSE-MIT\"\n",
    );
    ensure!(
        contents.len() as u64 <= CONFIG_MAX_BYTES,
        "configuration exceeds 1 MiB"
    );
    let source = resolve_input(output.parent(), config.executable().source())
        .context("invalid executable source (relative to the configuration directory)")?;
    ensure!(
        std::fs::metadata(&source)?.len() <= MAX_PAYLOAD_FILE_BYTES,
        "executable exceeds the 2 GiB package input limit"
    );
    let executable_file = CheckedFile::open(&source).context("invalid prebuilt executable")?;
    let executable_size = executable_file.metadata()?.len();
    validate_x64_pe(executable_file, executable_size).context("invalid prebuilt executable")?;

    let mut stage = Stage::beside(&output)
        .context("cannot create private configuration staging directory beside output")?;
    let written = (|| {
        let (entry, mut file) = stage
            .create_entry()
            .context("cannot create staged configuration")?;
        file.write_all(contents.as_bytes())
            .context("cannot write complete configuration")?;
        file.sync_all()
            .context("cannot sync complete configuration")?;
        Ok(entry)
    })();
    let entry = match written {
        Ok(entry) => entry,
        Err(primary) => return Err(stage.abort(primary)),
    };
    let receipt = InitReceipt {
        application_name: config.application_name().to_owned(),
        application_version: config.application_version().to_owned(),
        config_path: output.final_path().to_path_buf(),
        cleanup_warning: None,
    };
    Ok(PreparedConfiguration {
        stage,
        entry,
        target: output,
        receipt,
    })
}
