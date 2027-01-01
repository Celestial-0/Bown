use super::LayoutAssertionReport;
use crate::contract::{
    ArchivePath, Inventory, MAX_PAYLOAD_FILE_BYTES, MAX_PAYLOAD_FILES, is_sha256_hex,
    reject_destination_collisions,
};
use crate::native::{CheckedFile, absolute_from_current_dir};
use crate::stream::read_document;
use anyhow::{Context, ensure};
use serde::Deserialize;
use std::io::Read;
use std::path::Path;

const MAX_RULES_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesDocument {
    schema_version: u32,
    files: Vec<FileRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRule {
    path: String,
    min_size_bytes: Option<u64>,
    sha256: Option<String>,
}

struct Rule {
    path: ArchivePath,
    minimum_size: u64,
    sha256: Option<String>,
}

pub(super) struct LayoutAssertions {
    rules: Vec<Rule>,
}

impl LayoutAssertions {
    pub(super) fn open(path: &Path, executable: &ArchivePath) -> anyhow::Result<Self> {
        let absolute = absolute_from_current_dir(path)?;
        let mut file = CheckedFile::open(&absolute).context("invalid layout rules file")?;
        ensure!(
            file.metadata()?.len() <= MAX_RULES_BYTES,
            "layout rules file exceeds 1 MiB"
        );

        let bytes = read_document(&mut file, MAX_RULES_BYTES, Vec::new(), Read::read_to_end)
            .context("cannot read layout rules file")?
            .context("layout rules file exceeds 1 MiB")?;
        let document =
            std::str::from_utf8(&bytes).context("layout rules file is not valid UTF-8")?;
        // TOML's formatted errors include source lines from the supplied file.
        let document: RulesDocument =
            toml::from_str(document).map_err(|error: toml::de::Error| {
                let offset = error.span().map_or(0, |span| span.start);
                anyhow::anyhow!("invalid layout rules TOML at byte {offset}")
            })?;
        ensure!(
            document.schema_version == 1,
            "unsupported layout rules schema_version {}; supported version is 1",
            document.schema_version
        );
        ensure!(
            (1..=MAX_PAYLOAD_FILES).contains(&document.files.len()),
            "layout rules must contain between 1 and {MAX_PAYLOAD_FILES} files"
        );

        let executable_parent = executable
            .as_str()
            .rsplit_once('/')
            .map_or("", |(parent, _)| parent);
        let mut input_paths = Vec::with_capacity(document.files.len());
        let mut rules = Vec::with_capacity(document.files.len());
        for rule in document.files {
            let input = ArchivePath::parse(rule.path).context("invalid layout assertion path")?;
            let resolved = if executable_parent.is_empty() {
                input.clone()
            } else {
                ArchivePath::parse(format!("{executable_parent}/{}", input.as_str()))
                    .context("resolved layout assertion path is invalid")?
            };
            let minimum_size = rule.min_size_bytes.unwrap_or(0);
            ensure!(
                minimum_size <= MAX_PAYLOAD_FILE_BYTES,
                "layout assertion minimum size exceeds the 2 GiB per-file limit for {:?}",
                resolved.as_str()
            );
            if let Some(digest) = &rule.sha256 {
                ensure!(
                    is_sha256_hex(digest),
                    "layout assertion SHA-256 for {:?} must be 64 lowercase hexadecimal characters",
                    resolved.as_str()
                );
            }
            input_paths.push(input);
            rules.push(Rule {
                path: resolved,
                minimum_size,
                sha256: rule.sha256,
            });
        }
        reject_destination_collisions(input_paths.iter())
            .context("layout rules contain colliding input paths")?;
        reject_destination_collisions(rules.iter().map(|rule| &rule.path))
            .context("layout rules contain colliding resolved paths")?;
        rules.sort_unstable_by(|left, right| left.path.as_str().cmp(right.path.as_str()));
        Ok(Self { rules })
    }

    // The inventory must already match the ZIP.
    pub(super) fn check(&self, inventory: &Inventory) -> anyhow::Result<LayoutAssertionReport> {
        for rule in &self.rules {
            let path = rule.path.as_str();
            let file = inventory.payload_at(path).with_context(|| {
                format!("layout assertion file is missing from archive: {path:?}")
            })?;
            ensure!(
                file.size_bytes() >= rule.minimum_size,
                "layout assertion file is too short: {path:?} (minimum {} bytes, found {})",
                rule.minimum_size,
                file.size_bytes()
            );
            if let Some(expected) = &rule.sha256 {
                ensure!(
                    file.sha256() == expected,
                    "layout assertion SHA-256 does not match for {path:?}"
                );
            }
        }
        Ok(LayoutAssertionReport {
            files_checked: self.rules.len(),
        })
    }
}
