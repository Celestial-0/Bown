// SPDX-License-Identifier: MIT OR Apache-2.0
//! Collect notices from locked Cargo metadata filtered for x86_64-pc-windows-msvc.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::{env, fs};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const INTRO: &str = "THIRD-PARTY NOTICES — Bown GPUI fixture\n\
Generated from the locked Windows normal/build graph; includes build-time\n\
packages conservatively. Preserve this file with binary redistribution.\n\
License choices and non-permissive obligations are reviewed in the\n\
fixture documentation. System DLLs/fonts are not bundled.\n";

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Resolve {
    root: String,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    deps: Vec<Dependency>,
    features: Vec<String>,
}

#[derive(Deserialize)]
struct Dependency {
    pkg: String,
    dep_kinds: Vec<DependencyKind>,
}

#[derive(Deserialize)]
struct DependencyKind {
    kind: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct Package {
    #[serde(skip_serializing)]
    id: String,
    #[serde(skip_serializing)]
    manifest_path: PathBuf,
    #[serde(skip_serializing)]
    license_file: Option<PathBuf>,
    name: String,
    version: String,
    license: Option<String>,
    source: Option<String>,
    repository: Option<String>,
    authors: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Record<'a> {
    #[serde(flatten)]
    package: &'a Package,
    features: &'a [String],
    notice_files: Vec<NoticeFile>,
}

#[derive(Serialize)]
struct NoticeFile {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    sha256: String,
}

impl NoticeFile {
    fn new(path: String, source: Option<String>, data: &[u8]) -> Self {
        Self {
            path,
            source,
            sha256: format!("{:x}", Sha256::digest(data)),
        }
    }
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(&entry.path(), files)?;
        } else if kind.is_file() || entry.path().is_file() {
            files.push(entry.path());
        }
    }
    Ok(())
}

fn is_notice(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_ascii_uppercase();
    ["LICENSE", "LICENCE", "COPYING", "NOTICE", "PATENTS"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || path
            .ancestors()
            .skip(1)
            .filter_map(Path::file_name)
            .any(|part| {
                part.eq_ignore_ascii_case("licenses") || part.eq_ignore_ascii_case("licences")
            })
}

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/windows-gpui-fixture"
);

#[derive(Deserialize)]
struct Supplement {
    packages: Vec<String>,
    file: String,
    source: String,
}

fn add_supplements(
    record: &mut Record<'_>,
    sections: &mut Vec<String>,
    supplements: &[Supplement],
) -> Result<()> {
    let licenses = Path::new(FIXTURE).join("licenses");
    let package = record.package;
    let key = format!("{}@{}", package.name, package.version);
    let no_texts = record.notice_files.is_empty();
    for entry in supplements
        .iter()
        .filter(|entry| entry.packages.contains(&key))
    {
        let text = fs::read_to_string(licenses.join(&entry.file))
            .with_context(|| format!("reading {}", entry.file))?;
        record.notice_files.push(NoticeFile::new(
            format!("supplement/{}", entry.file),
            Some(entry.source.clone()),
            text.as_bytes(),
        ));
        sections.push(format!("\n--- Supplement: {} ---\n{text}\n", entry.source));
    }
    // These archives omit the terms. Keep the manifest authors without guessing a copyright.
    if no_texts
        && matches!(
            key.as_str(),
            "convert_case@0.4.0" | "mac@0.1.1" | "seahash@4.1.0"
        )
    {
        let text = fs::read_to_string(licenses.join("standard-MIT.txt"))?;
        record.notice_files.push(NoticeFile::new(
            "supplement/standard-MIT.txt".into(),
            None,
            text.as_bytes(),
        ));
        sections.push(format!("\n{text}"));
    }
    // The upstream grant needs the complete selected Apache terms alongside it.
    if package.name == "zune-inflate" {
        let license =
            fs::read_to_string(Path::new(FIXTURE).join("LICENSE-APACHE"))?.replace("\r\n", "\n");
        let (_, terms) = license
            .split_once("                                 Apache License")
            .context("missing Apache License heading")?;
        sections.push(format!("\nApache License{terms}"));
    }
    Ok(())
}

// ring embeds grants in source headers, including inactive architecture sources.
// A run of adjacent lines starting with the same marker forms a single comment.
fn license_comments(mut source: &str) -> String {
    let mut headers = Vec::new();
    while let Some(start) = source.find(['/', '#', ';']) {
        source = &source[start..];
        let end = if let Some(block) = source.strip_prefix("/*")
            && let Some(end) = block.find("*/")
        {
            end + 4
        } else if let Some(marker) = ["//", "#", ";"]
            .into_iter()
            .find(|marker| source.starts_with(marker))
        {
            source
                .split_inclusive('\n')
                .take_while(|line| line.starts_with(marker))
                .map(str::len)
                .sum()
        } else {
            source = &source[1..];
            continue;
        };
        let comment = &source[..end];
        let lower = comment.to_ascii_lowercase();
        if lower.contains("copyright")
            && (lower.contains("permission") || lower.contains("license"))
        {
            headers.push(comment);
        }
        source = &source[end..];
    }
    headers.join("\n")
}

fn notice_path(root: &Path, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(root)?
        .to_string_lossy()
        .replace('\\', "/"))
}

fn add_notices(record: &mut Record<'_>, sections: &mut Vec<String>) -> Result<()> {
    let package = record.package;
    let root = package
        .manifest_path
        .parent()
        .context("invalid manifest path")?;
    let mut files = Vec::new();
    collect(root, &mut files)?;
    let mut texts = Vec::new();
    for path in &files {
        if is_notice(path.strip_prefix(root)?) {
            texts.push(path.clone());
        }
    }
    if let Some(path) = &package.license_file {
        texts.push(root.join(path));
    }
    // Windows pathlib sorts case-insensitively by path component.
    let sort_key = |path: &PathBuf| PathBuf::from(path.to_string_lossy().to_lowercase());
    texts.sort_by_cached_key(sort_key);
    texts.dedup_by(|a, b| a.as_os_str().eq_ignore_ascii_case(b.as_os_str()));
    for path in &texts {
        let relative = notice_path(root, path)?;
        let data = fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        sections.push(format!(
            "\n--- {relative} ---\n{}\n",
            String::from_utf8_lossy(&data)
        ));
        record
            .notice_files
            .push(NoticeFile::new(relative, None, &data));
    }
    if package.name == "ring" {
        files.sort_by_cached_key(sort_key);
        for path in files {
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("c" | "h" | "S" | "pl" | "rs" | "asm")
            ) {
                continue;
            }
            let source = String::from_utf8_lossy(&fs::read(&path)?)
                .replace("\r\n", "\n")
                .replace('\r', "\n");
            let headers = license_comments(&source);
            if !headers.is_empty() {
                let relative = notice_path(root, &path)?;
                record.notice_files.push(NoticeFile::new(
                    format!("{relative} (license comments)"),
                    None,
                    headers.as_bytes(),
                ));
                sections.push(format!(
                    "\n--- License comments: {relative} ---\n{headers}\n"
                ));
            }
        }
    }
    Ok(())
}

// Preserve the original ledger's ASCII JSON, including UTF-16 surrogate pairs.
fn pretty_json(value: &impl Serialize) -> Result<String> {
    use std::fmt::Write;
    let mut output = String::new();
    for unit in serde_json::to_string_pretty(value)?.encode_utf16() {
        if unit < 127 {
            output.push(unit as u8 as char);
        } else {
            write!(output, "\\u{unit:04x}")?;
        }
    }
    output.push('\n');
    Ok(output)
}

fn selected(metadata: &Metadata) -> Result<Vec<Record<'_>>> {
    let packages: HashMap<_, _> = metadata.packages.iter().map(|p| (&p.id, p)).collect();
    let nodes: HashMap<_, _> = metadata.resolve.nodes.iter().map(|n| (&n.id, n)).collect();
    let mut pending = vec![&metadata.resolve.root];
    let mut visited = HashSet::new();
    let mut records = Vec::new();
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        let node = nodes
            .get(id)
            .with_context(|| format!("missing resolve node for {id}"))?;
        for dep in &node.deps {
            if dep
                .dep_kinds
                .iter()
                .any(|k| k.kind.as_deref() != Some("dev"))
            {
                pending.push(&dep.pkg);
            }
        }
        let package = packages
            .get(id)
            .with_context(|| format!("missing package {id}"))?;
        if package.source.is_some() {
            records.push(Record {
                package,
                features: &node.features,
                notice_files: Vec::new(),
            });
        }
    }
    records.sort_by_key(|r| (&r.package.name, &r.package.version));
    Ok(records)
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

fn main() -> Result<ExitCode> {
    let args: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [metadata, notices, ledger] = args.as_slice() else {
        eprintln!("Usage: notices METADATA NOTICES LEDGER");
        return Ok(ExitCode::from(2));
    };
    let input =
        fs::read_to_string(metadata).with_context(|| format!("reading {}", metadata.display()))?;
    let mut metadata: Metadata = serde_json::from_str(input.trim_start_matches('\u{feff}'))?;
    for node in &mut metadata.resolve.nodes {
        node.features.sort();
    }
    let supplements: Vec<Supplement> = serde_json::from_slice(&fs::read(
        Path::new(FIXTURE).join("licenses/supplements.json"),
    )?)?;
    let mut records = selected(&metadata)?;
    let mut sections = vec![INTRO.to_owned()];
    let mut missing = Vec::new();
    for record in &mut records {
        let package = record.package;
        let name = &package.name;
        let version = &package.version;
        sections.push(format!(
            "\n{}\n{name} {version}\n\
             Declared license: {}\n\
             Authors from manifest: {}\n\
             Source: https://crates.io/crates/{name}/{version}\n",
            "=".repeat(72),
            package.license.as_deref().unwrap_or("None"),
            package.authors.join(", ")
        ));
        add_notices(record, &mut sections)?;
        add_supplements(record, &mut sections, &supplements)?;
        if record.notice_files.is_empty() {
            missing.push(format!("{name} {version}"));
        }
    }
    write(notices, &sections.join("\n"))?;
    write(ledger, &pretty_json(&records)?)?;
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Summary<'a> {
        packages: usize,
        missing_notice_files: &'a [String],
    }
    print!(
        "{}",
        pretty_json(&Summary {
            packages: records.len(),
            missing_notice_files: &missing
        })?
    );
    if !missing.is_empty() {
        eprintln!("Review missing license texts before redistributing the binary.");
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}
