//! Private, complete version-1 release definition and naming contracts.

mod inventory;

pub(crate) use inventory::{Inventory, Payload};

use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) const CONFIG_SCHEMA_VERSION: u32 = 1;
pub(crate) const CONFIG_MAX_BYTES: u64 = 1024 * 1024;
pub(crate) const INVENTORY_MAX_BYTES: u64 = 1024 * 1024;
pub(crate) const INVENTORY_FILE: &str = "inventory.json";
pub(crate) const WINDOWS_X64_TARGET: &str = "x86_64-pc-windows-msvc";
/// Includes the executable. Shared with consumers of the version-1 payload contract.
pub(crate) const MAX_PAYLOAD_FILES: usize = 1024;
pub(crate) const MAX_PAYLOAD_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub(crate) const MAX_TOTAL_PAYLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

const MAX_ARCHIVE_PATH_BYTES: usize = 240;
const MAX_SOURCE_PATH_BYTES: usize = 1024;
const MAX_PATH_COMPONENT_BYTES: usize = 180;

/// A complete validated configuration. Its private fields can only be populated
/// by strict TOML decoding or the checked initialization constructor.
pub(crate) struct Configuration {
    application_name: String,
    application_version: String,
    target: &'static str,
    executable: Mapping,
    files: Vec<Mapping>,
}

/// One mapping whose source and destination have passed their distinct policies.
pub(crate) struct Mapping {
    source: SourcePath,
    destination: ArchivePath,
}

/// A config-relative source name; filesystem containment and opened-file facts
/// remain with the native resolver.
pub(crate) struct SourcePath(String);

/// A portable destination name inside a release archive.
#[derive(Clone)]
pub(crate) struct ArchivePath(String);

/// A single filename that names a distinct sibling archive, never a directory.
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
    /// Decode an already-acquired TOML document and establish every format
    /// invariant before a feature resolves any declared source.
    pub(crate) fn parse_toml(contents: &str) -> anyhow::Result<Self> {
        ensure!(
            contents.len() as u64 <= CONFIG_MAX_BYTES,
            "configuration exceeds 1 MiB"
        );
        let record: ConfigurationRecord =
            toml::from_str(contents).context("invalid release configuration")?;
        Self::from_record(record)
    }

    /// Construct the same complete contract from explicit `init` arguments.
    pub(crate) fn for_initialization(
        name: String,
        version: String,
        target: String,
        executable_source: String,
        executable_destination: String,
    ) -> anyhow::Result<Self> {
        Self::from_record(ConfigurationRecord {
            schema_version: CONFIG_SCHEMA_VERSION,
            application: ApplicationRecord { name, version },
            target,
            executable: MappingRecord {
                source: executable_source,
                destination: executable_destination,
            },
            files: Vec::new(),
        })
    }

    fn from_record(record: ConfigurationRecord) -> anyhow::Result<Self> {
        ensure!(
            record.schema_version == CONFIG_SCHEMA_VERSION,
            "unsupported configuration schema_version {}; supported version is {CONFIG_SCHEMA_VERSION}",
            record.schema_version
        );
        let target = record.target;
        let executable = record.executable;
        let files = record.files;
        let name = record.application.name;
        let version = record.application.version;

        ensure!(
            target == WINDOWS_X64_TARGET,
            "unsupported target {:?}; supported target is {WINDOWS_X64_TARGET}",
            target
        );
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
        let destinations = std::iter::once(&executable.destination)
            .chain(files.iter().map(|mapping| &mapping.destination));
        reject_destination_collisions(destinations)?;

        Ok(Self {
            application_name: name,
            application_version: version,
            target: WINDOWS_X64_TARGET,
            executable,
            files,
        })
    }

    /// Encode the same strict v1 wire format used by packaging.
    pub(crate) fn to_toml(&self) -> anyhow::Result<String> {
        let record = ConfigurationRecord {
            schema_version: CONFIG_SCHEMA_VERSION,
            application: ApplicationRecord {
                name: self.application_name.clone(),
                version: self.application_version.clone(),
            },
            target: self.target.to_owned(),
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

    pub(crate) fn target(&self) -> &'static str {
        self.target
    }

    pub(crate) fn executable(&self) -> &Mapping {
        &self.executable
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &Mapping> {
        self.files.iter()
    }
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
            value.is_ascii()
                && value.chars().all(|character| {
                    character.is_ascii_alphanumeric()
                        || matches!(character, ' ' | '.' | '_' | '-' | '/')
                }),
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

pub(crate) fn validate_application_name(name: &str) -> anyhow::Result<()> {
    ensure!(
        !name.is_empty() && name.len() <= 64,
        "application name must contain 1 to 64 bytes"
    );
    ensure!(
        name.trim() == name
            && name
                .chars()
                .any(|character| character.is_ascii_alphanumeric())
            && name.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, ' ' | '.' | '_' | '-')
            }),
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
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        upper.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    ensure!(!reserved, "path uses a reserved Windows device name");
    Ok(())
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
    let components = value.split('/').collect::<Vec<_>>();
    ensure!(
        components
            .iter()
            .all(|part| !part.is_empty() && *part != "." && *part != ".."),
        "{label} path contains an empty, '.' or '..' component"
    );
    for component in components {
        validate_windows_component(component)?;
    }
    Ok(())
}
