use super::{
    ArchivePath, Configuration, INVENTORY_FILE, INVENTORY_MAX_BYTES, MAX_PAYLOAD_FILE_BYTES,
    MAX_PAYLOAD_FILES, MAX_TOTAL_PAYLOAD_BYTES, SiblingFileName, Target, is_sha256_hex,
    reject_destination_collisions, validate_application_name,
};
use crate::stream::Measurement;
use crate::{ARCHIVE_FILE, MAX_ARCHIVE_BYTES};
use anyhow::{Context, ensure};
use serde::{Deserialize, Serialize};

pub(crate) struct Inventory {
    application_name: String,
    application_version: String,
    target: Target,
    archive_filename: SiblingFileName,
    archive: Measurement,
    executable: ArchivePath,
    // Keep paths sorted for binary search and deterministic JSON output.
    payload: Vec<Payload>,
    producer_version: String,
}

pub(crate) struct Payload {
    path: ArchivePath,
    measurement: Measurement,
}

// Field order fixes the JSON bytes. Serde includes these type names in errors.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodingInventory<S> {
    schema_version: u32,
    application: DecodingApplication<S>,
    target: S,
    artifact: DecodingArtifact<S>,
    executable: S,
    payload: Vec<DecodingPayload<S>>,
    producer: DecodingProducer<S>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodingProducer<S> {
    name: S,
    version: S,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodingApplication<S> {
    name: S,
    version: S,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodingArtifact<S> {
    kind: S,
    filename: S,
    size_bytes: u64,
    sha256: S,
    signed: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DecodingPayload<S> {
    path: S,
    size_bytes: u64,
    sha256: S,
}

impl Inventory {
    pub(crate) fn for_package(
        config: &Configuration,
        mut payload: Vec<Payload>,
        archive: Measurement,
    ) -> anyhow::Result<Self> {
        validate_archive_measurement(&archive)?;
        validate_payload_count(payload.len())?;
        let mut total = 0;
        for file in &payload {
            add_payload_size(file.size_bytes(), &mut total)?;
        }
        validate_and_sort_payload(&mut payload, config.executable().destination())?;
        let mut declared: Vec<_> = config
            .mappings()
            .map(|mapping| mapping.destination().as_str())
            .collect();
        declared.sort_unstable();
        ensure!(
            declared
                .into_iter()
                .eq(payload.iter().map(|file| file.path().as_str())),
            "recorded payload set does not match the release configuration"
        );
        let producer_version = env!("CARGO_PKG_VERSION").to_owned();
        semver::Version::parse(&producer_version)
            .context("invalid release inventory producer version")?;
        Ok(Self {
            application_name: config.application_name().to_owned(),
            application_version: config.application_version().to_owned(),
            target: config.target(),
            archive_filename: SiblingFileName::parse(ARCHIVE_FILE, Some(INVENTORY_FILE))?,
            archive,
            executable: config.executable().destination().clone(),
            payload,
            producer_version,
        })
    }

    pub(crate) fn parse_json(
        bytes: &[u8],
        inventory_basename: Option<&str>,
    ) -> anyhow::Result<Self> {
        ensure!(
            bytes.len() as u64 <= INVENTORY_MAX_BYTES,
            "release inventory exceeds 1 MiB"
        );
        let record: DecodingInventory<String> =
            serde_json::from_slice(bytes).context("invalid release inventory JSON")?;
        let target = Target::decode(
            &record.target,
            record.schema_version,
            super::Document::Inventory,
        )?;
        validate_application_name(&record.application.name)?;
        semver::Version::parse(&record.application.version)
            .context("invalid release inventory application version")?;
        ensure!(
            record.application.version.len() <= 128,
            "release inventory application version exceeds 128 bytes"
        );
        ensure!(
            record.artifact.kind == "zip",
            "release inventory artifact kind must be zip"
        );
        ensure!(
            !record.artifact.signed,
            "signed release artifacts are not supported by this unsigned inventory contract"
        );
        let archive = Measurement {
            size_bytes: record.artifact.size_bytes,
            sha256: record.artifact.sha256,
        };
        validate_archive_measurement(&archive)?;
        ensure!(
            record.producer.name == "bown",
            "unsupported release inventory producer {:?}; supported producer is bown",
            record.producer.name
        );
        semver::Version::parse(&record.producer.version)
            .context("invalid release inventory producer version")?;
        validate_payload_count(record.payload.len())?;
        let executable = ArchivePath::parse(record.executable)
            .context("invalid release inventory executable destination")?;
        let mut total = 0;
        let mut payload = Vec::with_capacity(record.payload.len());
        for file in record.payload {
            let path =
                ArchivePath::parse(file.path).context("invalid release inventory payload path")?;
            payload.push(Payload::checked(
                path,
                Measurement {
                    size_bytes: file.size_bytes,
                    sha256: file.sha256,
                },
                &mut total,
            )?);
        }
        validate_and_sort_payload(&mut payload, &executable)?;
        let archive_filename =
            SiblingFileName::parse(&record.artifact.filename, inventory_basename)?;
        Ok(Self {
            application_name: record.application.name,
            application_version: record.application.version,
            target,
            archive_filename,
            archive,
            executable,
            payload,
            producer_version: record.producer.version,
        })
    }

    pub(crate) fn to_pretty_json(&self) -> anyhow::Result<Vec<u8>> {
        let record = DecodingInventory::<&str> {
            schema_version: self.target.schema_version(),
            application: DecodingApplication {
                name: &self.application_name,
                version: &self.application_version,
            },
            target: self.target.name(),
            artifact: DecodingArtifact {
                kind: "zip",
                filename: self.archive_filename.as_str(),
                size_bytes: self.archive_size_bytes(),
                sha256: self.archive_sha256(),
                signed: false,
            },
            executable: self.executable.as_str(),
            payload: self
                .payload
                .iter()
                .map(|file| DecodingPayload {
                    path: file.path().as_str(),
                    size_bytes: file.size_bytes(),
                    sha256: file.sha256(),
                })
                .collect(),
            producer: DecodingProducer {
                name: "bown",
                version: &self.producer_version,
            },
        };
        let bytes = serde_json::to_vec_pretty(&record)?;
        ensure!(
            bytes.len() as u64 <= INVENTORY_MAX_BYTES,
            "release inventory exceeds 1 MiB"
        );
        Ok(bytes)
    }

    pub(crate) fn archive_filename(&self) -> &SiblingFileName {
        &self.archive_filename
    }

    pub(crate) fn executable(&self) -> &ArchivePath {
        &self.executable
    }

    pub(crate) fn target(&self) -> Target {
        self.target
    }

    pub(crate) fn archive_size_bytes(&self) -> u64 {
        self.archive.size_bytes
    }

    pub(crate) fn archive_sha256(&self) -> &str {
        &self.archive.sha256
    }

    pub(crate) fn payload(&self) -> &[Payload] {
        &self.payload
    }

    pub(crate) fn payload_at(&self, path: &str) -> Option<&Payload> {
        let index = self
            .payload
            .binary_search_by(|file| file.path().as_str().cmp(path))
            .ok()?;
        Some(&self.payload[index])
    }
}

impl Payload {
    pub(crate) fn record(path: ArchivePath, measurement: Measurement) -> anyhow::Result<Self> {
        let mut total = 0;
        Self::checked(path, measurement, &mut total)
    }

    fn checked(
        path: ArchivePath,
        measurement: Measurement,
        total: &mut u64,
    ) -> anyhow::Result<Self> {
        add_payload_size(measurement.size_bytes, total)?;
        validate_sha256(&measurement.sha256, "payload")?;
        Ok(Self { path, measurement })
    }

    pub(crate) fn path(&self) -> &ArchivePath {
        &self.path
    }

    pub(crate) fn size_bytes(&self) -> u64 {
        self.measurement.size_bytes
    }

    pub(crate) fn sha256(&self) -> &str {
        &self.measurement.sha256
    }
}

fn validate_archive_measurement(archive: &Measurement) -> anyhow::Result<()> {
    ensure!(
        archive.size_bytes > 0 && archive.size_bytes <= MAX_ARCHIVE_BYTES,
        "release inventory archive size is outside the supported bound"
    );
    validate_sha256(&archive.sha256, "archive")
}

fn validate_payload_count(count: usize) -> anyhow::Result<()> {
    ensure!(
        count > 0 && count <= MAX_PAYLOAD_FILES,
        "release inventory payload must contain between 1 and {MAX_PAYLOAD_FILES} files"
    );
    Ok(())
}

fn add_payload_size(size: u64, total: &mut u64) -> anyhow::Result<()> {
    ensure!(
        size <= MAX_PAYLOAD_FILE_BYTES,
        "release inventory payload file exceeds the 2 GiB per-file limit"
    );
    *total = total
        .checked_add(size)
        .context("release inventory payload size overflow")?;
    ensure!(
        *total <= MAX_TOTAL_PAYLOAD_BYTES,
        "release inventory payload exceeds the 4 GiB total limit"
    );
    Ok(())
}

fn validate_and_sort_payload(
    payload: &mut [Payload],
    executable: &ArchivePath,
) -> anyhow::Result<()> {
    reject_destination_collisions(payload.iter().map(Payload::path))?;
    ensure!(
        payload
            .iter()
            .any(|file| file.path().as_str() == executable.as_str()),
        "release inventory executable does not identify a payload file"
    );
    payload.sort_unstable_by(|left, right| left.path().as_str().cmp(right.path().as_str()));
    Ok(())
}

fn validate_sha256(value: &str, label: &str) -> anyhow::Result<()> {
    ensure!(
        is_sha256_hex(value),
        "release inventory {label} SHA-256 must be 64 lowercase hexadecimal characters"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Inventory;

    #[test]
    fn supplied_inventory_documents_are_bounded_before_json_decoding() {
        let oversized_document = vec![b' '; 1024 * 1024 + 1];
        let error = Inventory::parse_json(&oversized_document, Some("inventory.json"))
            .err()
            .expect("oversized supplied document must fail before JSON decoding");
        assert!(
            error
                .to_string()
                .contains("release inventory exceeds 1 MiB"),
            "{error:#}"
        );
        assert!(error.downcast_ref::<serde_json::Error>().is_none());
    }

    #[test]
    fn inventory_decoding_preserves_typed_json_and_version_causes() {
        let syntax = Inventory::parse_json(b"{", Some("inventory.json"))
            .err()
            .expect("malformed JSON must fail");
        assert!(syntax.downcast_ref::<serde_json::Error>().is_some());
        assert!(format!("{syntax:#}").contains("invalid release inventory JSON"));

        let document = r#"{
            "schema_version":1,
            "application":{"name":"Demo","version":"1.2.3"},
            "target":"x86_64-pc-windows-msvc",
            "artifact":{"kind":"zip","filename":"candidate.zip","size_bytes":1,
                "sha256":"0000000000000000000000000000000000000000000000000000000000000000","signed":false},
            "executable":"Demo.exe",
            "payload":[{"path":"Demo.exe","size_bytes":0,
                "sha256":"0000000000000000000000000000000000000000000000000000000000000000"}],
            "producer":{"name":"bown","version":"0.0.1"}
        }"#;
        for (valid, context) in [
            ("1.2.3", "invalid release inventory application version"),
            ("0.0.1", "invalid release inventory producer version"),
        ] {
            let invalid = document.replace(valid, "not-a-version");
            let version = Inventory::parse_json(invalid.as_bytes(), Some("inventory.json"))
                .err()
                .expect("malformed version must fail");
            assert!(version.downcast_ref::<semver::Error>().is_some());
            assert!(format!("{version:#}").contains(context));
        }
    }
}
