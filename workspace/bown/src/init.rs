use crate::contract::{CONFIG_MAX_BYTES, Configuration, MAX_PAYLOAD_FILE_BYTES};
use crate::native::{CheckedFile, CheckedTarget, CleanupFailure, Stage, StageEntry, resolve_input};
use anyhow::{Context, ensure};
use std::io::Write;
use std::path::PathBuf;

#[cfg(all(test, any(windows, target_os = "linux", target_os = "macos")))]
mod tests;

/// Application name, version, paths and target for [`initialize`].
///
/// Use `/` as the separator in the source and destination paths. Each
/// component must be a valid Windows name of at most 180 UTF-8 bytes.
/// Bown rejects empty components, `.` and `..`.
#[derive(Debug)]
pub struct InitOptions {
    /// Unicode path to a new TOML configuration file in an existing directory.
    /// Use an absolute path or a path relative to the working directory.
    /// Include the filename.
    pub config_path: PathBuf,
    /// Application name (1 to 64 ASCII bytes). Use only letters, digits,
    /// internal spaces, `.`, `_` and `-`. Include at least one letter or digit.
    pub name: String,
    /// Application version in SemVer format, for example `1.2.3`. The limit is 128 bytes.
    pub app_version: String,
    /// Path to the prebuilt executable relative to the **configuration directory**,
    /// for example `build/Demo.exe`. The limit is 1,024 UTF-8 bytes.
    pub executable: String,
    /// Path from the root of the ZIP archive. The limit is 240 bytes.
    /// Use only ASCII letters, digits, spaces, `.`, `_`, `-` and `/`.
    /// With `None`, Bown uses the source filename. Specify a destination
    /// if the filename contains other characters.
    pub destination: Option<String>,
    /// Release target. Use `x86_64-pc-windows-msvc` or
    /// `x86_64-unknown-linux-gnu`.
    pub target: String,
}

/// Details of the configuration file that [`initialize`] created.
/// If you drop the receipt, the file stays in place.
#[derive(Debug)]
pub struct InitReceipt {
    /// Application name written to the configuration.
    pub application_name: String,
    /// Application SemVer version written to the configuration.
    pub application_version: String,
    /// Absolute path to the new TOML file, suitable for [`crate::package()`].
    pub config_path: PathBuf,
    /// Failure to remove the staging directory after creating the file.
    /// You can use the configuration file. Do not repeat initialization for this warning.
    pub cleanup_warning: Option<CleanupFailure>,
}

struct PreparedConfiguration {
    stage: Stage,
    entry: StageEntry,
    target: CheckedTarget,
    receipt: InitReceipt,
}

impl PreparedConfiguration {
    fn commit(mut self) -> anyhow::Result<InitReceipt> {
        let context = "cannot publish configuration file";
        self.receipt.cleanup_warning = self.stage.move_entry(self.entry, self.target, context)?;
        Ok(self.receipt)
    }

    #[cfg(test)]
    fn commit_with(self, hook: impl FnOnce(&std::path::Path)) -> anyhow::Result<InitReceipt> {
        self.stage.before_move(hook);
        self.commit()
    }
}

/// Create a target-specific TOML configuration for a prebuilt x86-64 application.
///
/// Bown checks the PE32+ or ELF64 structure selected by the target. It does not
/// run or move the executable. The new configuration file maps only the main executable.
/// Check [`InitReceipt::cleanup_warning`] even on success.
/// Before you call [`crate::package()`], add a `[[files]]` entry for each
/// resource, DLL or notice.
///
/// # Errors
///
/// The function returns an error if an option is invalid or the configuration
/// path already exists. It rejects unreadable or unsupported executables,
/// including DLLs and files larger than 2 GiB. It also returns an error if
/// it cannot write the file or move it to the final path. If cleanup also
/// fails, the error contains an [`OperationFailure`](crate::OperationFailure).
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
    let executable_file = CheckedFile::open(&source).context("invalid prebuilt executable")?;
    let executable_size = executable_file.metadata()?.len();
    ensure!(
        executable_size <= MAX_PAYLOAD_FILE_BYTES,
        "executable exceeds the 2 GiB package input limit"
    );
    config
        .target()
        .validate_executable(executable_file, executable_size)
        .context("invalid prebuilt executable")?;

    let mut stage = Stage::beside(&output)
        .context("cannot create private configuration staging directory beside output")?;
    let entry = match write_configuration(&mut stage, &contents) {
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

fn write_configuration(stage: &mut Stage, contents: &str) -> anyhow::Result<StageEntry> {
    let (entry, mut file) = stage
        .create_entry()
        .context("cannot create staged configuration")?;
    file.write_all(contents.as_bytes())
        .context("cannot write complete configuration")?;
    file.sync_all()
        .context("cannot sync complete configuration")?;
    Ok(entry)
}
