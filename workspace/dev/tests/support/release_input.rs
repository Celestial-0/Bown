use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::Command;

pub(crate) struct PackageFixture {
    pub(crate) area: tempfile::TempDir,
    pub(crate) project: PathBuf,
    pub(crate) unrelated: PathBuf,
    pub(crate) source: PathBuf,
    pub(crate) config: PathBuf,
    pub(crate) output: PathBuf,
    pub(crate) executable: Vec<u8>,
}

pub(crate) fn fixture() -> PackageFixture {
    let area = tempfile::tempdir().expect("temporary test root");
    let project = area.path().join("Project café with spaces");
    let source_dir = project.join("release build");
    let unrelated = area.path().join("unrelated café 日本語 working directory");
    let output = area.path().join("candidate café");
    fs::create_dir_all(&source_dir).unwrap();
    fs::create_dir_all(&unrelated).unwrap();
    let executable = minimal_x64_pe();
    let source = source_dir.join("fixture café.exe");
    fs::write(&source, &executable).unwrap();
    let config = project.join("bown-release.toml");
    fs::write(&config, valid_config()).unwrap();
    PackageFixture {
        area,
        project,
        unrelated,
        source,
        config,
        output,
        executable,
    }
}

pub(crate) fn valid_config() -> &'static str {
    r#"schema_version = 1
target = "x86_64-pc-windows-msvc"

[application]
name = "Demo App"
version = "1.2.3"

[executable]
source = "release build/fixture café.exe"
destination = "Demo App.exe"
"#
}

pub(crate) fn with_files(mappings: &[(&str, &str)]) -> String {
    let mut config = valid_config().to_string();
    for (source, destination) in mappings {
        // Literal TOML strings preserve Windows backslashes.
        config.push_str(&format!(
            "\n[[files]]\nsource = '{source}'\ndestination = '{destination}'\n"
        ));
    }
    config
}

pub(crate) fn sparse_file(path: &Path, size: u64) -> fs::File {
    let file = fs::File::create(path).unwrap();
    #[cfg(windows)]
    {
        let result = Command::new("fsutil.exe")
            .args(["sparse", "setflag", path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    file.set_len(size).unwrap();
    file
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn minimal_x64_pe() -> Vec<u8> {
    let mut bytes = vec![0_u8; 512];
    bytes[0..2].copy_from_slice(b"MZ");
    bytes[0x3c..0x40].copy_from_slice(&128_u32.to_le_bytes());
    bytes[128..132].copy_from_slice(b"PE\0\0");
    bytes[132..134].copy_from_slice(&0x8664_u16.to_le_bytes());
    bytes[134..136].copy_from_slice(&1_u16.to_le_bytes());
    bytes[148..150].copy_from_slice(&240_u16.to_le_bytes());
    bytes[150..152].copy_from_slice(&0x0002_u16.to_le_bytes());
    bytes[152..154].copy_from_slice(&0x20b_u16.to_le_bytes());
    bytes
}
