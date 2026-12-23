use crate::support::{digest, run_command};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

pub(super) struct VerificationFixture {
    pub(super) area: tempfile::TempDir,
    pub(super) unrelated: PathBuf,
    pub(super) inventory: PathBuf,
    pub(super) archive: PathBuf,
}

pub(super) fn verification_fixture(payload: &[(&str, &[u8])]) -> VerificationFixture {
    let area = tempfile::tempdir().expect("temporary verification root");
    let unrelated = area.path().join("unrelated working directory");
    fs::create_dir(&unrelated).unwrap();
    let archive = area.path().join("candidate.zip");
    let inventory = area.path().join("inventory.json");
    write_zip_entries(&archive, payload);
    let archive_bytes = fs::read(&archive).unwrap();
    let entries = payload
        .iter()
        .map(|(path, bytes)| {
            serde_json::json!({
                "path": path,
                "size_bytes": bytes.len(),
                "sha256": digest(bytes),
            })
        })
        .collect::<Vec<_>>();
    let executable = payload
        .iter()
        .find(|(path, _)| path.ends_with(".exe"))
        .expect("verification fixture includes an executable")
        .0;
    let inventory_value = serde_json::json!({
        "schema_version": 1,
        "application": { "name": "Demo App", "version": "1.2.3" },
        "target": "x86_64-pc-windows-msvc",
        "artifact": {
            "kind": "zip",
            "filename": "candidate.zip",
            "size_bytes": archive_bytes.len(),
            "sha256": digest(&archive_bytes),
            "signed": false,
        },
        "executable": executable,
        "payload": entries,
        "producer": { "name": "bown", "version": "0.0.1" },
    });
    fs::write(
        &inventory,
        serde_json::to_vec_pretty(&inventory_value).unwrap(),
    )
    .unwrap();
    VerificationFixture {
        area,
        unrelated,
        inventory,
        archive,
    }
}

pub(super) fn run_verify(fixture: &VerificationFixture) -> Output {
    run_command(
        &["verify", "--inventory", fixture.inventory.to_str().unwrap()],
        &fixture.unrelated,
    )
}

pub(super) fn verification_snapshot(fixture: &VerificationFixture) -> Vec<(String, Vec<u8>)> {
    fn visit(root: &Path, directory: &Path, files: &mut Vec<(String, Vec<u8>)>) {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if entry.file_type().unwrap().is_dir() {
                files.push((name, Vec::new()));
                visit(root, &path, files);
            } else {
                files.push((name, fs::read(path).unwrap()));
            }
        }
    }
    let mut files = Vec::new();
    visit(fixture.area.path(), fixture.area.path(), &mut files);
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

pub(super) fn read_inventory(fixture: &VerificationFixture) -> serde_json::Value {
    serde_json::from_slice(&fs::read(&fixture.inventory).unwrap()).unwrap()
}

pub(super) fn write_inventory(fixture: &VerificationFixture, inventory: &serde_json::Value) {
    fs::write(
        &fixture.inventory,
        serde_json::to_vec_pretty(inventory).unwrap(),
    )
    .unwrap();
}

pub(super) fn refresh_archive_record(fixture: &VerificationFixture) {
    let mut inventory = read_inventory(fixture);
    let archive_bytes = fs::read(&fixture.archive).unwrap();
    inventory["artifact"]["size_bytes"] = serde_json::json!(archive_bytes.len());
    inventory["artifact"]["sha256"] = serde_json::json!(digest(&archive_bytes));
    write_inventory(fixture, &inventory);
}

pub(super) fn write_zip_entries(path: &Path, entries: &[(&str, &[u8])]) {
    let file = fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        zip.start_file(*name, options).unwrap();
        std::io::Write::write_all(&mut zip, bytes).unwrap();
    }
    zip.finish().unwrap();
}

pub(super) fn replace_all(bytes: &mut [u8], from: &[u8], to: &[u8]) {
    assert_eq!(from.len(), to.len());
    let mut start = 0;
    while let Some(offset) = bytes[start..]
        .windows(from.len())
        .position(|window| window == from)
    {
        let offset = start + offset;
        bytes[offset..offset + to.len()].copy_from_slice(to);
        start = offset + to.len();
    }
}

pub(super) fn assert_verify_failure(fixture: &VerificationFixture, diagnostic: &str) -> Output {
    let before = verification_snapshot(fixture);
    assert_eq!(fs::read_dir(&fixture.unrelated).unwrap().count(), 0);
    let result = run_verify(fixture);
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        stderr.contains(diagnostic),
        "expected {diagnostic:?}, got {stderr}"
    );
    assert_eq!(verification_snapshot(fixture), before);
    assert_eq!(fs::read_dir(&fixture.unrelated).unwrap().count(), 0);
    result
}

// Independent classic-ZIP fixture offsets, walked by record lengths. Embedded
// local-header signatures in a payload must never be mistaken for real records.
pub(super) struct ZipRecord {
    pub(super) central: usize,
    pub(super) local: usize,
    pub(super) data: std::ops::Range<usize>,
}

pub(super) struct ZipLayout {
    pub(super) records: Vec<ZipRecord>,
    pub(super) directory: usize,
    pub(super) end: usize,
}

pub(super) fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

pub(super) fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

pub(super) fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

pub(super) fn zip_layout(bytes: &[u8]) -> ZipLayout {
    let end = bytes.len() - 22;
    assert_eq!(&bytes[end..end + 4], b"PK\x05\x06");
    assert_eq!(read_u16(bytes, end + 20), 0, "fixture has no ZIP comment");
    let directory = read_u32(bytes, end + 16) as usize;
    let count = read_u16(bytes, end + 10);
    let mut central = directory;
    let mut records = Vec::new();
    for _ in 0..count {
        assert_eq!(&bytes[central..central + 4], b"PK\x01\x02");
        let local = read_u32(bytes, central + 42) as usize;
        assert_eq!(&bytes[local..local + 4], b"PK\x03\x04");
        let data_start = local
            + 30
            + read_u16(bytes, local + 26) as usize
            + read_u16(bytes, local + 28) as usize;
        records.push(ZipRecord {
            central,
            local,
            data: data_start..data_start + read_u32(bytes, central + 20) as usize,
        });
        central += 46
            + read_u16(bytes, central + 28) as usize
            + read_u16(bytes, central + 30) as usize
            + read_u16(bytes, central + 32) as usize;
    }
    assert_eq!(central, end, "fixture has a complete classic directory");
    ZipLayout {
        records,
        directory,
        end,
    }
}
