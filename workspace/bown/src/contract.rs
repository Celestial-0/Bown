mod inventory;

pub(crate) use inventory::{Inventory, Payload};

use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) const CONFIG_MAX_BYTES: u64 = 1024 * 1024;
pub(crate) const INVENTORY_MAX_BYTES: u64 = 1024 * 1024;
pub(crate) const INVENTORY_FILE: &str = "inventory.json";
const WINDOWS_X64_TARGET: &str = "x86_64-pc-windows-msvc";
const LINUX_X64_TARGET: &str = "x86_64-unknown-linux-gnu";
/// Includes the executable on both targets.
pub(crate) const MAX_PAYLOAD_FILES: usize = 1024;
pub(crate) const MAX_PAYLOAD_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub(crate) const MAX_TOTAL_PAYLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    WindowsX64,
    LinuxX64,
}

enum Document {
    Configuration,
    Inventory,
}

pub(crate) enum ZipDefaults {
    Dos { permissions: u16 },
    Unix { permissions: u16 },
}

impl Target {
    fn decode(value: &str, version: u32, document: Document) -> anyhow::Result<Self> {
        let (prefix, label) = match document {
            Document::Configuration => ("", "configuration"),
            Document::Inventory => ("release inventory ", "release inventory"),
        };
        let target = Self::parse(value, prefix)?;
        let expected = target.schema_version();
        ensure!(
            version == expected,
            "unsupported {label} schema_version {version}; target {value:?} requires schema_version {expected}"
        );
        Ok(target)
    }

    fn parse(value: &str, prefix: &str) -> anyhow::Result<Self> {
        match value {
            WINDOWS_X64_TARGET => Ok(Self::WindowsX64),
            LINUX_X64_TARGET => Ok(Self::LinuxX64),
            _ => anyhow::bail!(
                "unsupported {prefix}target {value:?}; supported targets are {WINDOWS_X64_TARGET} and {LINUX_X64_TARGET}"
            ),
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::WindowsX64 => WINDOWS_X64_TARGET,
            Self::LinuxX64 => LINUX_X64_TARGET,
        }
    }

    const fn schema_version(self) -> u32 {
        match self {
            Self::WindowsX64 => 1,
            Self::LinuxX64 => 2,
        }
    }

    pub(crate) fn validate_executable(
        self,
        file: impl std::io::Read + std::io::Seek,
        size: u64,
    ) -> anyhow::Result<()> {
        match self {
            Self::WindowsX64 => crate::pe::validate_x64_pe(file, size),
            Self::LinuxX64 => crate::elf::validate_x64_elf(file, size),
        }
    }

    pub(crate) const fn zip_defaults(self, executable: bool) -> ZipDefaults {
        match self {
            Self::WindowsX64 => ZipDefaults::Dos { permissions: 0o644 },
            Self::LinuxX64 => ZipDefaults::Unix {
                permissions: Self::linux_permissions(executable),
            },
        }
    }

    /// A required mode also requires a Unix creator. Windows v1 accepts
    /// any metadata that passes the common regular-file checks.
    pub(crate) const fn required_unix_mode(self, executable: bool) -> Option<u16> {
        match self {
            Self::WindowsX64 => None,
            Self::LinuxX64 => Some(0o100000 | Self::linux_permissions(executable)),
        }
    }

    const fn linux_permissions(executable: bool) -> u16 {
        if executable { 0o755 } else { 0o644 }
    }
}

const MAX_ARCHIVE_PATH_BYTES: usize = 240;
const MAX_SOURCE_PATH_BYTES: usize = 1024;
const MAX_PATH_COMPONENT_BYTES: usize = 180;

pub(crate) struct Configuration {
    application_name: String,
    application_version: String,
    target: Target,
    executable: Mapping,
    files: Vec<Mapping>,
}

pub(crate) struct Mapping {
    source: SourcePath,
    destination: ArchivePath,
}

pub(crate) struct SourcePath(String);

#[derive(Clone)]
pub(crate) struct ArchivePath(String);

pub(crate) struct SiblingFileName(String);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ConfigurationRecord {
    schema_version: u32,
    application: ApplicationRecord,
    target: String,
    executable: MappingRecord,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    files: Vec<MappingRecord>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ApplicationRecord {
    name: String,
    version: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MappingRecord {
    source: String,
    destination: String,
}

impl Configuration {
    pub(crate) fn parse_toml(contents: &str) -> anyhow::Result<Self> {
        ensure!(
            contents.len() as u64 <= CONFIG_MAX_BYTES,
            "configuration exceeds 1 MiB"
        );
        let record: ConfigurationRecord =
            toml::from_str(contents).context("invalid release configuration")?;
        let target = Target::decode(
            &record.target,
            record.schema_version,
            Document::Configuration,
        )?;
        Self::from_mappings(record.application, target, record.executable, record.files)
    }

    pub(crate) fn for_initialization(
        name: String,
        version: String,
        target: String,
        executable_source: String,
        executable_destination: String,
    ) -> anyhow::Result<Self> {
        Self::from_mappings(
            ApplicationRecord { name, version },
            Target::parse(&target, "")?,
            MappingRecord {
                source: executable_source,
                destination: executable_destination,
            },
            Vec::new(),
        )
    }

    fn from_mappings(
        ApplicationRecord { name, version }: ApplicationRecord,
        target: Target,
        executable: MappingRecord,
        files: Vec<MappingRecord>,
    ) -> anyhow::Result<Self> {
        validate_application_name(&name)?;
        semver::Version::parse(&version).context("invalid application version")?;
        ensure!(
            version.len() <= 128,
            "application version exceeds 128 bytes"
        );
        ensure!(
            files.len() < MAX_PAYLOAD_FILES,
            "release input exceeds {MAX_PAYLOAD_FILES} payload mappings including the executable"
        );

        let executable = Mapping {
            source: SourcePath::parse(executable.source)
                .context("invalid executable source (relative to the configuration directory)")?,
            destination: ArchivePath::parse(executable.destination).context(
                "invalid executable archive destination; use --destination for an explicit supported name",
            )?,
        };
        let files = files
            .into_iter()
            .map(Mapping::from_record)
            .collect::<anyhow::Result<Vec<_>>>()?;
        let config = Self {
            application_name: name,
            application_version: version,
            target,
            executable,
            files,
        };
        reject_destination_collisions(config.mappings().map(Mapping::destination))?;
        Ok(config)
    }

    pub(crate) fn to_toml(&self) -> anyhow::Result<String> {
        let record = ConfigurationRecord {
            schema_version: self.target.schema_version(),
            application: ApplicationRecord {
                name: self.application_name.clone(),
                version: self.application_version.clone(),
            },
            target: self.target.name().to_owned(),
            executable: MappingRecord::from(&self.executable),
            files: self.files.iter().map(MappingRecord::from).collect(),
        };
        Ok(toml::to_string_pretty(&record)?)
    }

    pub(crate) fn application_name(&self) -> &str {
        &self.application_name
    }

    pub(crate) fn application_version(&self) -> &str {
        &self.application_version
    }

    pub(crate) fn target(&self) -> Target {
        self.target
    }

    pub(crate) fn executable(&self) -> &Mapping {
        &self.executable
    }

    pub(crate) fn mappings(&self) -> impl Iterator<Item = &Mapping> {
        std::iter::once(&self.executable).chain(&self.files)
    }
}

impl Mapping {
    fn from_record(record: MappingRecord) -> anyhow::Result<Self> {
        Ok(Self {
            source: SourcePath::parse(record.source)?,
            destination: ArchivePath::parse(record.destination)?,
        })
    }

    pub(crate) fn source(&self) -> &SourcePath {
        &self.source
    }

    pub(crate) fn destination(&self) -> &ArchivePath {
        &self.destination
    }
}

impl From<&Mapping> for MappingRecord {
    fn from(mapping: &Mapping) -> Self {
        Self {
            source: mapping.source.as_str().to_owned(),
            destination: mapping.destination.as_str().to_owned(),
        }
    }
}

impl SourcePath {
    pub(crate) fn parse(value: String) -> anyhow::Result<Self> {
        validate_relative_path(&value, "source", Some(MAX_SOURCE_PATH_BYTES))?;
        Ok(Self(value))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl ArchivePath {
    pub(crate) fn parse(value: impl Into<String>) -> anyhow::Result<Self> {
        let value = value.into();
        validate_relative_path(&value, "destination", None)?;
        ensure!(
            value.bytes().all(|b| b == b'/' || is_name_byte(b)),
            "destination paths may use only ASCII letters, digits, spaces, '/', '.', '_' and '-'"
        );
        ensure!(
            value.len() <= MAX_ARCHIVE_PATH_BYTES,
            "destination path exceeds {MAX_ARCHIVE_PATH_BYTES} UTF-8 bytes"
        );
        Ok(Self(value))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl SiblingFileName {
    pub(crate) fn parse(value: &str, inventory_basename: Option<&str>) -> anyhow::Result<Self> {
        let archive_path = ArchivePath::parse(value)?;
        ensure!(
            !archive_path.as_str().contains('/')
                && !archive_path.as_str().eq_ignore_ascii_case(INVENTORY_FILE)
                && !inventory_basename
                    .is_some_and(|name| archive_path.as_str().eq_ignore_ascii_case(name)),
            "release archive filename must name a separate sibling file"
        );
        Ok(Self(archive_path.0))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'.' | b'_' | b'-')
}

pub(crate) fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn validate_application_name(name: &str) -> anyhow::Result<()> {
    ensure!(
        !name.is_empty() && name.len() <= 64,
        "application name must contain 1 to 64 bytes"
    );
    ensure!(
        name.trim() == name
            && name.bytes().any(|byte| byte.is_ascii_alphanumeric())
            && name.bytes().all(is_name_byte),
        "application name may contain only ASCII letters, digits, spaces, '.', '_' and '-' and may not start or end with a space"
    );
    Ok(())
}

pub(crate) fn reject_destination_collisions<'a>(
    paths: impl Iterator<Item = &'a ArchivePath>,
) -> anyhow::Result<()> {
    let mut names = BTreeSet::new();
    for path in paths {
        ensure!(
            names.insert(path.as_str().to_ascii_lowercase()),
            "destination collision: duplicate or case-insensitive alias {:?}",
            path.as_str()
        );
    }
    for name in &names {
        for (offset, _) in name.match_indices('/') {
            ensure!(
                !names.contains(&name[..offset]),
                "destination collision: a file is also a directory prefix of {name:?}"
            );
        }
    }
    Ok(())
}

pub(crate) fn validate_windows_component(component: &str) -> anyhow::Result<()> {
    ensure!(!component.is_empty(), "path contains an empty component");
    ensure!(
        component.len() <= MAX_PATH_COMPONENT_BYTES,
        "path component exceeds {MAX_PATH_COMPONENT_BYTES} UTF-8 bytes"
    );
    ensure!(
        !component.ends_with(['.', ' ']),
        "path components may not end in a dot or space"
    );
    ensure!(
        !component.chars().any(|character| {
            character.is_control() || matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*')
        }),
        "path contains a character unsupported by the Windows naming policy"
    );
    let stem = component
        .split_once('.')
        .map_or(component, |(name, _)| name);
    ensure!(
        !is_device_name(stem.trim_end_matches(' ')),
        "path uses a reserved Windows device name"
    );
    Ok(())
}

fn is_device_name(stem: &str) -> bool {
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
    {
        return true;
    }
    stem.split_at_checked(3).is_some_and(|(prefix, suffix)| {
        (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
            && matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
    })
}

fn validate_relative_path(
    value: &str,
    label: &str,
    maximum_bytes: Option<usize>,
) -> anyhow::Result<()> {
    ensure!(!value.is_empty(), "{label} path must not be empty");
    if let Some(maximum_bytes) = maximum_bytes {
        ensure!(
            value.len() <= maximum_bytes,
            "{label} path exceeds {maximum_bytes} UTF-8 bytes"
        );
    }
    ensure!(
        !value.starts_with('/') && !value.contains('\\') && !value.contains(':'),
        "{label} path must be a relative path using '/' separators only"
    );
    // Structural errors take precedence over invalid component names.
    let components = value.split('/');
    ensure!(
        components
            .clone()
            .all(|part| !matches!(part, "" | "." | "..")),
        "{label} path contains an empty, '.' or '..' component"
    );
    for component in components {
        validate_windows_component(component)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Configuration;

    #[test]
    fn supplied_configuration_documents_are_bounded_before_toml_decoding() {
        let oversized_document = " ".repeat(1024 * 1024 + 1);
        let error = Configuration::parse_toml(&oversized_document)
            .err()
            .expect("oversized document must be rejected before decoding");
        assert!(error.to_string().contains("configuration exceeds 1 MiB"));
    }

    #[test]
    fn configuration_decoding_preserves_typed_parser_and_version_causes() {
        let syntax = Configuration::parse_toml("schema_version =")
            .err()
            .expect("malformed TOML must fail");
        assert!(syntax.downcast_ref::<toml::de::Error>().is_some());
        assert!(format!("{syntax:#}").contains("invalid release configuration"));

        let invalid_version = r#"schema_version = 1
target = "x86_64-pc-windows-msvc"
[application]
name = "Demo App"
version = "not-a-version"
[executable]
source = "Demo.exe"
destination = "Demo.exe"
"#;
        let version = Configuration::parse_toml(invalid_version)
            .err()
            .expect("invalid application version must fail");
        assert!(version.downcast_ref::<semver::Error>().is_some());
        assert!(format!("{version:#}").contains("invalid application version"));
    }
}
