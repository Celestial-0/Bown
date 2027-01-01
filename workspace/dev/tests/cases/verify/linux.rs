use super::fixtures::{
    VerificationFixture, assert_verify_failure, assert_verify_success, read_inventory, read_u16,
    refresh_archive_record, run_verify_with, verification_fixture, verification_snapshot,
    write_inventory, zip_layout,
};
use crate::support::{assert_no_owned_staging_dirs, fixture, run_command, run_init, run_package};
use std::fs;

const LINUX: &str = "x86_64-unknown-linux-gnu";

#[test]
fn linux_imports_are_unavailable_even_for_valid_pe_bytes() {
    let pe = super::imports::image(&["Example.dll"]);
    let f = linux_pair(&[("bin/demo.exe", &pe)]);
    let before = verification_snapshot(&f);
    let report = bown::verify_with_options(
        &f.inventory,
        bown::VerificationOptions::default().with_imports(),
    )
    .unwrap();
    assert_eq!(report.imports, Some(bown::ImportReport::Unavailable));
    let result = run_verify_with(&f, &["--imports"]);
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        String::from_utf8(result.stderr).unwrap().trim(),
        "Static import scan unavailable for this target."
    );
    assert_eq!(verification_snapshot(&f), before);
}

// Keep the .exe suffix to test that the inventory target controls verification.
pub(super) fn linux_pair(payload: &[(&str, &[u8])]) -> VerificationFixture {
    let f = verification_fixture(payload);
    let mut inventory = read_inventory(&f);
    inventory["schema_version"] = 2.into();
    inventory["target"] = LINUX.into();
    let mut zip = fs::read(&f.archive).unwrap();
    for (record, (path, _)) in zip_layout(&zip).records.iter().zip(payload) {
        let mode: u16 = if inventory["executable"] == *path {
            0o100755
        } else {
            0o100644
        };
        let header = record.central;
        zip[header + 5] = 3;
        zip[header + 40..header + 42].copy_from_slice(&mode.to_le_bytes());
    }
    fs::write(&f.archive, zip).unwrap();
    write_inventory(&f, &inventory);
    refresh_archive_record(&f);
    f
}

#[test]
fn linux_verification_requires_exact_creator_and_regular_file_modes() {
    let f = linux_pair(&[("bin/demo.exe", b"data"), ("bin/copy", b"data")]);
    assert_verify_success(&f);
    let zip = fs::read(&f.archive).unwrap();
    let records = zip_layout(&zip).records;
    for (index, creator, mode, message) in [
        (0, 0, 0o100755_u16, "Unix creator"),
        (1, 19, 0o100644, "Unix creator"),
        (0, 3, 0o100644, "Linux ZIP mode"),
        (0, 3, 0o755, "Linux ZIP mode"),
        (0, 3, 0o104755, "Linux ZIP mode"),
        (0, 3, 0o120755, "Linux ZIP mode"),
        (1, 3, 0o100755, "Linux ZIP mode"),
        (1, 3, 0o100664, "Linux ZIP mode"),
    ] {
        let mut changed = zip.clone();
        let header = records[index].central;
        changed[header + 5] = creator;
        changed[header + 40..header + 42].copy_from_slice(&mode.to_le_bytes());
        fs::write(&f.archive, changed).unwrap();
        refresh_archive_record(&f);
        assert_verify_failure(&f, message);
        assert!(bown::verify(&f.inventory).is_err());
    }
}

// Sectionless x86-64 ET_EXEC with one file-backed executable PT_LOAD.
fn elf() -> [u8; 128] {
    let mut bytes = [0; 128];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    bytes[16] = 2;
    bytes[18] = 62;
    bytes[20] = 1;
    bytes[24..32].copy_from_slice(&0x400078_u64.to_le_bytes());
    bytes[32] = 64;
    bytes[52] = 64;
    bytes[54] = 56;
    bytes[56] = 1;
    bytes[64] = 1;
    bytes[68] = 5;
    bytes[80..88].copy_from_slice(&0x400000_u64.to_le_bytes());
    bytes[96] = 128;
    bytes[104] = 128;
    bytes
}

#[test]
fn linux_candidate_marks_only_the_designated_path_executable() {
    let f = fixture();
    fs::remove_file(&f.config).unwrap();
    fs::write(f.project.join("demo"), elf()).unwrap();
    let init = run_init(
        &f,
        &[
            "--target",
            LINUX,
            "--executable",
            "demo",
            "--destination",
            "bin/demo",
        ],
    );
    assert!(init.status.success(), "{init:?}");
    let mut config = fs::read_to_string(&f.config).unwrap();
    let parsed: toml::Value = toml::from_str(&config).unwrap();
    assert_eq!(parsed["schema_version"].as_integer(), Some(2));
    assert_eq!(parsed["target"].as_str(), Some(LINUX));
    config.push_str("\n[[files]]\nsource = 'demo'\ndestination = 'backup/demo'\n");
    fs::write(&f.config, config).unwrap();
    let package = run_package(&f);
    assert!(package.status.success(), "{package:?}");
    assert!(String::from_utf8_lossy(&package.stdout).contains(LINUX));
    let inventory = f.output.join("inventory.json");
    let record: serde_json::Value = serde_json::from_slice(&fs::read(&inventory).unwrap()).unwrap();
    assert_eq!(record["schema_version"], 2);
    assert_eq!(record["target"], LINUX);
    assert_eq!(record["executable"], "bin/demo");
    assert_eq!(record["artifact"]["signed"], false);

    let zip = fs::read(f.output.join("candidate.zip")).unwrap();
    let layout = zip_layout(&zip);
    assert_eq!(layout.records.len(), 2);
    for entry in layout.records {
        let header = entry.central;
        let length = usize::from(read_u16(&zip, header + 28));
        let name = &zip[header + 46..header + 46 + length];
        let mode = match name {
            b"backup/demo" => 0o100644,
            b"bin/demo" => 0o100755,
            _ => panic!("unexpected entry {name:?}"),
        };
        assert_eq!(zip[header + 5], 3, "Unix creator");
        assert_eq!(read_u16(&zip, header + 40), mode);
        assert_eq!(&zip[entry.data], &elf());
    }
    let result = run_command(
        &["verify", "--inventory", inventory.to_str().unwrap()],
        &f.unrelated,
    );
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{result:?}"
    );
    assert_eq!(bown::verify(&inventory).unwrap().payload_count, 2);
    assert_no_owned_staging_dirs(&f.project);
    assert_no_owned_staging_dirs(f.area.path());
}

#[test]
fn rejects_crossed_and_unknown_schemas_before_following_paths() {
    for (version, target) in [
        (1, LINUX),
        (2, "x86_64-pc-windows-msvc"),
        (3, LINUX),
        (0, "x86_64-pc-windows-msvc"),
    ] {
        let f = fixture();
        let config = crate::support::valid_config()
            .replace("x86_64-pc-windows-msvc", target)
            .replace("schema_version = 1", &format!("schema_version = {version}"));
        fs::write(&f.config, config).unwrap();
        fs::remove_file(&f.source).unwrap();
        let result = run_package(&f);
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(result.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&result.stderr)
                .contains("unsupported configuration schema_version")
        );
        assert!(!f.output.exists());
        assert_no_owned_staging_dirs(f.area.path());

        let pair = linux_pair(&[("demo.exe", b"bytes")]);
        let mut inventory = read_inventory(&pair);
        inventory["schema_version"] = version.into();
        inventory["target"] = target.into();
        inventory["artifact"]["filename"] = "missing.zip".into();
        write_inventory(&pair, &inventory);
        assert_verify_failure(&pair, "unsupported release inventory schema_version");
    }
}

#[test]
fn linux_section_names_must_fit_the_declared_string_table() {
    let mut bytes = elf().to_vec();
    bytes.resize(320, 0);
    bytes[40] = 128;
    bytes[58] = 64;
    bytes[60] = 3;
    bytes[62] = 2;
    bytes[192] = 1;
    bytes[196] = 1;
    bytes[200] = 6;
    bytes[208..216].copy_from_slice(&0x400078_u64.to_le_bytes());
    bytes[216] = 120;
    bytes[224] = 8;
    bytes[260] = 3;
    bytes[280..288].copy_from_slice(&320_u64.to_le_bytes());
    bytes[288] = 7;
    bytes.extend_from_slice(b"\0.text\0");

    let f = fixture();
    fs::remove_file(&f.config).unwrap();
    fs::write(&f.source, &bytes).unwrap();
    let options = ["--target", LINUX];
    let ok = run_init(&f, &options);
    assert!(ok.status.success(), "{ok:?}");
    bytes[192] = 7;
    fs::write(&f.source, &bytes).unwrap();
    let packaged = run_package(&f);
    fs::remove_file(&f.config).unwrap();
    let invalid = run_init(&f, &options);
    for result in [packaged, invalid] {
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("ELF section name"));
    }
    assert!(!f.config.exists() && !f.output.exists());
    assert_no_owned_staging_dirs(&f.project);
    assert_no_owned_staging_dirs(f.area.path());
}

#[test]
fn checks_the_selected_image_at_init_and_again_during_capture() {
    let linux = ["--target", LINUX];
    let mut wrong_machine = elf();
    wrong_machine[18] = 183;
    let mut overflow = elf();
    overflow[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
    let mut shared = elf();
    shared[16] = 3;
    let pe = fixture().executable;
    for (options, valid, invalid, message) in [
        (&linux[..], &elf()[..], pe.as_slice(), "ELF"),
        (&linux, &elf(), &wrong_machine, "ELF"),
        (&linux, &elf(), &overflow, "ELF"),
        (&linux, &elf(), &shared, "ELF"),
        (&linux, &elf(), &elf()[..63], "ELF"),
        (&[], &pe, &elf(), "PE"),
    ] {
        let f = fixture();
        fs::remove_file(&f.config).unwrap();
        fs::write(&f.source, invalid).unwrap();
        let init = run_init(&f, options);
        assert!(!f.config.exists());
        assert_no_owned_staging_dirs(&f.project);
        fs::write(&f.source, valid).unwrap();
        let ok = run_init(&f, options);
        assert!(ok.status.success(), "{ok:?}");
        fs::write(&f.source, invalid).unwrap();
        for result in [init, run_package(&f)] {
            assert_eq!(result.status.code(), Some(2), "{result:?}");
            assert!(result.stdout.is_empty());
            assert!(
                String::from_utf8_lossy(&result.stderr).contains(message),
                "{result:?}"
            );
        }
        assert!(!f.output.exists());
        assert_no_owned_staging_dirs(f.area.path());
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn real_linux_elf_produces_identical_archives_across_source_modes() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    fs::remove_file(&f.config).unwrap();
    let source = f.project.join("demo");
    fs::copy(crate::support::executable(), &source).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();
    let init = run_command(
        &[
            "init",
            "--name",
            "Demo",
            "--app-version",
            "1.2.3",
            "--config",
            f.config.to_str().unwrap(),
            "--executable",
            "demo",
            "--target",
            LINUX,
        ],
        &f.unrelated,
    );
    assert!(init.status.success(), "{init:?}");
    let first = run_package(&f);
    assert!(first.status.success(), "{first:?}");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o1755)).unwrap();
    assert_eq!(
        fs::metadata(&source).unwrap().permissions().mode() & 0o7777,
        0o1755
    );
    let second = bown::package(&f.config, &f.area.path().join("second")).unwrap();
    assert_eq!(second.target, LINUX);
    let zip = fs::read(&second.archive_path).unwrap();
    assert!(fs::read(f.output.join("candidate.zip")).unwrap() == zip);
    assert_eq!(
        fs::read(f.output.join("inventory.json")).unwrap(),
        fs::read(&second.inventory_path).unwrap()
    );
    let header = zip_layout(&zip).records[0].central;
    assert_eq!(zip[header + 5], 3);
    assert_eq!(read_u16(&zip, header + 40), 0o100755);
    assert_eq!(
        bown::verify(&second.inventory_path).unwrap().payload_count,
        1
    );
}
