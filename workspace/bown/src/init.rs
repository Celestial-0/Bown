use crate::contract::{CONFIG_MAX_BYTES, Configuration, MAX_PAYLOAD_FILE_BYTES};
use crate::native::{CheckedFile, CheckedTarget, CleanupFailure, Stage, StageEntry, resolve_input};
use crate::pe::validate_x64_pe;
use anyhow::{Context, ensure};
use std::io::Write;
use std::path::PathBuf;

#[cfg(all(test, windows))]
mod tests;

/// Explicit arguments for creating a release configuration; every source is config-relative.
#[derive(Debug)]
pub struct InitOptions {
    pub config_path: PathBuf,
    pub name: String,
    pub app_version: String,
    pub executable: String,
    pub destination: Option<String>,
    pub target: String,
}

/// A completed local configuration, with the final path and declared application identity.
#[derive(Debug)]
pub struct InitReceipt {
    pub application_name: String,
    pub application_version: String,
    pub config_path: PathBuf,
    /// Creation is committed; failure here concerns only the temporary wrapper.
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

/// Initialize an explicit release configuration; executable sources are config-relative.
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
