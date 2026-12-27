use super::EXPECTED_BOWN_VERSION;
use crate::support::{
    assert_no_owned_staging_dirs, create_junction, digest, fixture, run_package, sparse_file,
    valid_config, with_files,
};
use std::fs;
use std::io::Read;
use std::process::Command;
use zip::ZipArchive;

#[test]
fn package_resolves_config_paths_and_emits_independently_checkable_candidate() {
    let fixture = fixture();
    let output = run_package(&fixture);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let archive_path = fixture.output.join("candidate.zip");
    let inventory_path = fixture.output.join("inventory.json");
    assert!(archive_path.is_file());
    assert!(inventory_path.is_file());
    assert_eq!(fs::read_dir(&fixture.output).unwrap().count(), 2);
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);

    let archive_bytes = fs::read(&archive_path).unwrap();
    let inventory_bytes = fs::read(&inventory_path).unwrap();
    let inventory: serde_json::Value = serde_json::from_slice(&inventory_bytes).unwrap();
    assert_eq!(inventory["schema_version"], 1);
    assert_eq!(inventory["application"]["name"], "Demo App");
    assert_eq!(inventory["application"]["version"], "1.2.3");
    assert_eq!(inventory["target"], "x86_64-pc-windows-msvc");
    assert_eq!(inventory["artifact"]["kind"], "zip");
    assert_eq!(inventory["artifact"]["filename"], "candidate.zip");
    assert_eq!(inventory["artifact"]["signed"], false);
    assert_eq!(
        inventory["artifact"]["size_bytes"],
        archive_bytes.len() as u64
    );
    assert_eq!(inventory["artifact"]["sha256"], digest(&archive_bytes));
    assert_eq!(
        inventory["artifact"]["sha256"],
        "3bf6cd44ab12f523c24d4b58dea44dd41e7df35c6804de1ee28bcb23d65e3081"
    );
    assert_eq!(inventory["executable"], "Demo App.exe");
    assert_eq!(inventory["payload"].as_array().unwrap().len(), 1);
    assert_eq!(inventory["payload"][0]["path"], "Demo App.exe");
    assert_eq!(
        inventory["payload"][0]["size_bytes"],
        fixture.executable.len() as u64
    );
    assert_eq!(
        inventory["payload"][0]["sha256"],
        digest(&fixture.executable)
    );
    assert_eq!(
        inventory["payload"][0]["sha256"],
        "75d43889224ddd35691a094d66332c08b84ae04407a212bce18e12643d047fd7"
    );
    assert_eq!(inventory["producer"]["name"], "bown");
    assert_eq!(inventory["producer"]["version"], EXPECTED_BOWN_VERSION);
    assert!(
        !String::from_utf8_lossy(&inventory_bytes).contains(&fixture.project.display().to_string())
    );

    let mut zip = ZipArchive::new(std::io::Cursor::new(&archive_bytes)).unwrap();
    assert_eq!(zip.len(), 1);
    let mut entry = zip.by_index(0).unwrap();
    assert_eq!(entry.name(), "Demo App.exe");
    assert_eq!(entry.compression(), zip::CompressionMethod::Stored);
    assert_eq!(entry.last_modified().expect("ZIP timestamp").year(), 1980);
    let mut payload = Vec::new();
    entry.read_to_end(&mut payload).unwrap();
    assert_eq!(payload, fixture.executable);
}

#[test]
fn rejects_unknown_configuration_fields_before_creating_output() {
    let fixture = fixture();
    let valid = fs::read_to_string(&fixture.config).unwrap();
    fs::write(&fixture.config, format!("{valid}\nignored_typo = true\n")).unwrap();

    let output = run_package(&fixture);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown field"));
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_complete_mapping_format_before_resolving_any_declared_source() {
    let fixture = fixture();
    fs::remove_file(&fixture.source).unwrap();
    fs::write(
        &fixture.config,
        valid_config().replace(
            "destination = \"Demo App.exe\"",
            "destination = \"../invalid.exe\"",
        ),
    )
    .unwrap();

    let invalid_executable_destination = run_package(&fixture);
    assert!(!invalid_executable_destination.status.success());
    let message = String::from_utf8_lossy(&invalid_executable_destination.stderr);
    assert!(message.contains("'..'"), "{message}");
    assert!(!message.contains("cannot read declared input"), "{message}");
    assert!(!fixture.output.exists());

    fs::write(&fixture.source, &fixture.executable).unwrap();
    fs::write(
        &fixture.config,
        with_files(&[
            ("missing-first.dat", "first.dat"),
            ("missing-later.dat", "../invalid.dat"),
        ]),
    )
    .unwrap();
    let invalid_later_mapping = run_package(&fixture);
    assert!(!invalid_later_mapping.status.success());
    let message = String::from_utf8_lossy(&invalid_later_mapping.stderr);
    assert!(message.contains("'..'"), "{message}");
    assert!(!message.contains("cannot read declared input"), "{message}");
    assert!(!fixture.output.exists());
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_non_x64_pe_without_publishing_or_mutating_input() {
    let fixture = fixture();
    let mut x86 = fixture.executable.clone();
    x86[132..134].copy_from_slice(&0x014c_u16.to_le_bytes());
    fs::write(&fixture.source, &x86).unwrap();

    let output = run_package(&fixture);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not x86-64"));
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), x86);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_pe_with_a_truncated_section_table() {
    let fixture = fixture();
    let mut truncated = vec![0_u8; 512];
    truncated[..2].copy_from_slice(b"MZ");
    truncated[0x3c..0x40].copy_from_slice(&350_u32.to_le_bytes());
    truncated[350..354].copy_from_slice(b"PE\0\0");
    truncated[354..356].copy_from_slice(&0x8664_u16.to_le_bytes());
    truncated[356..358].copy_from_slice(&1_u16.to_le_bytes());
    truncated[370..372].copy_from_slice(&112_u16.to_le_bytes());
    truncated[372..374].copy_from_slice(&0x0002_u16.to_le_bytes());
    truncated[374..376].copy_from_slice(&0x020b_u16.to_le_bytes());
    fs::write(&fixture.source, &truncated).unwrap();

    let output = run_package(&fixture);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("section table is truncated"));
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), truncated);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn refuses_existing_output_and_preserves_its_contents() {
    let fixture = fixture();
    fs::create_dir(&fixture.output).unwrap();
    let marker = fixture.output.join("keep.txt");
    fs::write(&marker, b"pre-existing output").unwrap();

    let output = run_package(&fixture);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("already exists"));
    assert_eq!(fs::read(&marker).unwrap(), b"pre-existing output");
    assert_eq!(fs::read_dir(&fixture.output).unwrap().count(), 1);
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_unknown_schema() {
    let fixture = fixture();
    fs::write(
        &fixture.config,
        valid_config().replace("schema_version = 1", "schema_version = 2"),
    )
    .unwrap();
    let unsupported_schema = run_package(&fixture);
    assert!(!unsupported_schema.status.success());
    assert!(
        String::from_utf8_lossy(&unsupported_schema.stderr)
            .contains("unsupported configuration schema_version")
    );
    assert!(!fixture.output.exists());

    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn packages_only_explicit_assets_dlls_and_notices_with_exact_inventory() {
    let fixture = fixture();
    let files = [
        (
            "release build/marker café.dat",
            "resources/marker.dat",
            b"abc".as_slice(),
        ),
        (
            "release build/helper.dll",
            "bin/helper.dll",
            b"declared DLL bytes\n".as_slice(),
        ),
        ("LICENSE.txt", "LICENSE.txt", b"MIT notice\n".as_slice()),
    ];
    for (source, _, bytes) in files {
        fs::write(fixture.project.join(source), bytes).unwrap();
    }
    fs::write(
        fixture.project.join("do-not-include.txt"),
        b"checkout secret",
    )
    .unwrap();
    fs::write(&fixture.config, with_files(&files.map(|(s, d, _)| (s, d)))).unwrap();
    let result = run_package(&fixture);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let archive_bytes = fs::read(fixture.output.join("candidate.zip")).unwrap();
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.output.join("inventory.json")).unwrap()).unwrap();
    assert_eq!(
        inventory["artifact"]["size_bytes"],
        archive_bytes.len() as u64
    );
    assert_eq!(inventory["artifact"]["sha256"], digest(&archive_bytes));
    assert_eq!(inventory["artifact"]["signed"], false);
    assert_eq!(inventory["executable"], "Demo App.exe");
    assert_eq!(inventory["producer"]["name"], "bown");
    assert_eq!(inventory["producer"]["version"], EXPECTED_BOWN_VERSION);
    let expected = [
        ("Demo App.exe", fixture.executable.as_slice()),
        ("LICENSE.txt", b"MIT notice\n".as_slice()),
        ("bin/helper.dll", b"declared DLL bytes\n".as_slice()),
        ("resources/marker.dat", b"abc".as_slice()),
    ];
    let mut archive = ZipArchive::new(std::io::Cursor::new(&archive_bytes)).unwrap();
    assert_eq!(archive.len(), expected.len());
    assert_eq!(
        inventory["payload"].as_array().unwrap().len(),
        expected.len()
    );
    for (index, (path, bytes)) in expected.into_iter().enumerate() {
        let mut entry = archive.by_index(index).unwrap();
        assert_eq!(entry.name(), path);
        assert!(entry.is_file());
        assert_eq!(entry.compression(), zip::CompressionMethod::Stored);
        let time = entry.last_modified().unwrap();
        assert_eq!(
            (
                time.year(),
                time.month(),
                time.day(),
                time.hour(),
                time.minute(),
                time.second()
            ),
            (1980, 1, 1, 0, 0, 0)
        );
        assert_eq!(entry.unix_mode(), Some(0o100644));
        let mut actual = Vec::new();
        entry.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, bytes);
        assert_eq!(inventory["payload"][index]["path"], path);
        assert_eq!(
            inventory["payload"][index]["size_bytes"],
            bytes.len() as u64
        );
        assert_eq!(inventory["payload"][index]["sha256"], digest(bytes));
    }
    assert_eq!(
        inventory["payload"][3]["sha256"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    for (source, _, bytes) in files {
        assert_eq!(fs::read(fixture.project.join(source)).unwrap(), bytes);
    }
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_unsupported_target_and_invalid_application_identity() {
    let fixture = fixture();
    let cases = [
        (
            valid_config().replace("x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"),
            "unsupported target",
        ),
        (
            valid_config().replace("name = \"Demo App\"", "name = \"Demo App/\""),
            "application name",
        ),
        (
            valid_config().replace("version = \"1.2.3\"", "version = \"release-next\""),
            "invalid application version",
        ),
    ];

    for (config, expected_error) in cases {
        fs::write(&fixture.config, config).unwrap();
        let output = run_package(&fixture);
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected_error),
            "expected {expected_error:?}, got {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!fixture.output.exists());
    }

    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_unsafe_and_missing_config_relative_inputs() {
    let fixture = fixture();
    fs::write(
        &fixture.config,
        valid_config().replace("release build/fixture café.exe", "../outside.exe"),
    )
    .unwrap();
    let escaped = run_package(&fixture);
    assert!(!escaped.status.success());
    assert!(String::from_utf8_lossy(&escaped.stderr).contains("'..'"));
    assert!(!fixture.output.exists());

    fs::write(&fixture.config, valid_config()).unwrap();
    fs::remove_file(&fixture.source).unwrap();
    let missing = run_package(&fixture);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("cannot read declared input path"));
    assert!(!fixture.output.exists());
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_destination_traversal_and_windows_reserved_names() {
    let fixture = fixture();
    fs::write(
        &fixture.config,
        valid_config().replace(
            "destination = \"Demo App.exe\"",
            "destination = \"../Demo.exe\"",
        ),
    )
    .unwrap();
    let traversal = run_package(&fixture);
    assert!(!traversal.status.success());
    assert!(String::from_utf8_lossy(&traversal.stderr).contains("'..'"));
    assert!(!fixture.output.exists());

    fs::write(
        &fixture.config,
        valid_config().replace("Demo App.exe", "CON.exe"),
    )
    .unwrap();
    let reserved = run_package(&fixture);
    assert!(!reserved.status.success());
    assert!(String::from_utf8_lossy(&reserved.stderr).contains("reserved Windows device name"));
    assert!(!fixture.output.exists());
}

#[test]
fn rejects_windows_directory_junctions_in_declared_source_paths() {
    let fixture = fixture();
    let external = fixture.area.path().join("external source");
    fs::create_dir_all(&external).unwrap();
    fs::copy(&fixture.source, external.join("fixture café.exe")).unwrap();
    let junction = fixture.project.join("release build").join("linked input");
    create_junction(&junction, &external);
    fs::write(
        &fixture.config,
        valid_config().replace(
            "release build/fixture café.exe",
            "release build/linked input/fixture café.exe",
        ),
    )
    .unwrap();

    let output = run_package(&fixture);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("reparse point"));
    assert!(!fixture.output.exists());
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_output_nested_in_input_tree() {
    let mut fixture = fixture();
    fixture.output = fixture.project.join("candidate");
    let output = run_package(&fixture);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("outside the configuration/input directory")
    );
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
}

#[test]
fn rejects_case_variant_output_aliases_inside_input_tree() {
    let mut fixture = fixture();
    fixture.output = fixture
        .project
        .with_file_name("project café with spaces")
        .join("candidate");
    let output = run_package(&fixture);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("outside the configuration/input directory")
    );
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
}

#[test]
fn identical_inputs_produce_identical_archive_and_inventory_bytes() {
    let mut fixture = fixture();
    fs::write(fixture.project.join("a.dat"), b"abc").unwrap();
    fs::write(fixture.project.join("b.dat"), b"notice").unwrap();
    let mappings = [("b.dat", "z/b.dat"), ("a.dat", "resources/a.dat")];
    fs::write(&fixture.config, with_files(&mappings)).unwrap();
    let first = run_package(&fixture);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let first_archive = fs::read(fixture.output.join("candidate.zip")).unwrap();
    let first_inventory = fs::read(fixture.output.join("inventory.json")).unwrap();

    let timestamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    for source in [
        &fixture.source,
        &fixture.project.join("a.dat"),
        &fixture.project.join("b.dat"),
    ] {
        fs::File::options()
            .write(true)
            .open(source)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(timestamp))
            .unwrap();
    }
    fs::write(&fixture.config, with_files(&[mappings[1], mappings[0]])).unwrap();

    fixture.output = fixture.area.path().join("candidate second");
    let second = run_package(&fixture);
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    assert_eq!(
        fs::read(fixture.output.join("candidate.zip")).unwrap(),
        first_archive
    );
    assert_eq!(
        fs::read(fixture.output.join("inventory.json")).unwrap(),
        first_inventory
    );
}

#[test]
fn producer_orders_original_destination_spelling_and_retains_version_text() {
    let fixture = fixture();
    fs::write(fixture.project.join("asset.dat"), b"abc").unwrap();
    let config = with_files(&[("asset.dat", "a.dat"), ("asset.dat", "Z.dat")])
        .replace("1.2.3", "1.2.3-RC.1+Build.007");
    fs::write(&fixture.config, config).unwrap();

    let result = run_package(&fixture);
    assert!(result.status.success(), "{result:?}");

    let archive_bytes = fs::read(fixture.output.join("candidate.zip")).unwrap();
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.output.join("inventory.json")).unwrap()).unwrap();
    assert_eq!(inventory["application"]["version"], "1.2.3-RC.1+Build.007");
    assert_eq!(inventory["artifact"]["sha256"], digest(&archive_bytes));
    let mut archive = ZipArchive::new(std::io::Cursor::new(&archive_bytes)).unwrap();
    assert_eq!(archive.len(), 3);
    for (index, (path, expected)) in [
        ("Demo App.exe", fixture.executable.as_slice()),
        ("Z.dat", b"abc".as_slice()),
        ("a.dat", b"abc".as_slice()),
    ]
    .into_iter()
    .enumerate()
    {
        let mut entry = archive.by_index(index).unwrap();
        assert_eq!(entry.name(), path);
        let mut actual = Vec::new();
        entry.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(inventory["payload"][index]["path"], path);
        assert_eq!(inventory["payload"][index]["size_bytes"], expected.len());
        assert_eq!(inventory["payload"][index]["sha256"], digest(expected));
    }
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn concurrent_packages_for_one_output_never_replace_the_winner() {
    let fixture = fixture();
    let unrelated_stage = fixture.area.path().join(".bown-stage-another-owner");
    fs::create_dir(&unrelated_stage).unwrap();
    fs::write(unrelated_stage.join("keep"), b"other owner").unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let output_path = fixture.output.clone();
    let cwd = fixture.unrelated.clone();
    let workers = (0..8)
        .map(|index| {
            let asset = format!("winner-{index}.txt");
            fs::write(fixture.project.join(&asset), format!("winner {index}")).unwrap();
            let config = fixture.project.join(format!("bown-{index}.toml"));
            fs::write(&config, with_files(&[(&asset, "winner.txt")])).unwrap();
            let output_path = output_path.clone();
            let cwd = cwd.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let result = Command::new(crate::support::executable())
                    .args([
                        "package",
                        "--config",
                        config.to_str().unwrap(),
                        "--output",
                        output_path.to_str().unwrap(),
                    ])
                    .current_dir(cwd)
                    .output()
                    .unwrap();
                (index, result)
            })
        })
        .collect::<Vec<_>>();
    let results = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        results
            .iter()
            .filter(|(_, result)| result.status.success())
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|(_, result)| !result.status.success())
            .count(),
        7
    );
    assert_eq!(fs::read_dir(&fixture.output).unwrap().count(), 2);
    let archive = fs::read(fixture.output.join("candidate.zip")).unwrap();
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.output.join("inventory.json")).unwrap()).unwrap();
    assert_eq!(inventory["artifact"]["sha256"], digest(&archive));
    let winner = results
        .iter()
        .find(|(_, result)| result.status.success())
        .unwrap()
        .0;
    let mut zip = ZipArchive::new(std::io::Cursor::new(&archive)).unwrap();
    let mut actual = String::new();
    zip.by_name("winner.txt")
        .unwrap()
        .read_to_string(&mut actual)
        .unwrap();
    assert_eq!(actual, format!("winner {winner}"));
    assert_eq!(inventory["payload"][1]["sha256"], digest(actual.as_bytes()));
    assert_eq!(
        fs::read(unrelated_stage.join("keep")).unwrap(),
        b"other owner"
    );
    let stages = fs::read_dir(fixture.area.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .filter(|n| n.to_string_lossy().starts_with(".bown-stage-"))
        .collect::<Vec<_>>();
    assert_eq!(stages, [unrelated_stage.file_name().unwrap()]);
}

#[test]
fn rejects_duplicate_case_and_file_directory_destination_conflicts() {
    let fixture = fixture();
    fs::write(fixture.project.join("asset.dat"), b"asset").unwrap();
    let cases = [
        vec![("asset.dat", "same.dat"), ("asset.dat", "same.dat")],
        vec![
            ("asset.dat", "Resources/Data"),
            ("asset.dat", "resources/data"),
        ],
        vec![("asset.dat", "resources"), ("asset.dat", "Resources/data")],
        vec![("asset.dat", "A/data"), ("asset.dat", "a")],
        vec![("asset.dat", "Demo App.exe")],
        vec![("asset.dat", "demo app.EXE")],
        vec![("asset.dat", "Demo App.exe/child")],
    ];
    for mappings in cases {
        fs::write(&fixture.config, with_files(&mappings)).unwrap();
        let result = run_package(&fixture);
        assert!(!result.status.success(), "accepted {mappings:?}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("destination collision"),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!fixture.output.exists());
        assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
        assert_no_owned_staging_dirs(fixture.area.path());
    }
}

#[test]
fn rejects_reparse_components_in_configuration_directory_before_canonicalizing() {
    let mut fixture = fixture();
    let alias = fixture.area.path().join("config junction");
    create_junction(&alias, &fixture.project);
    fixture.config = alias.join("bown-release.toml");
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("reparse point"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_more_than_1024_total_payload_mappings() {
    let fixture = fixture();
    let names = (0..1024)
        .map(|index| format!("asset-{index}.dat"))
        .collect::<Vec<_>>();
    let mappings = names
        .iter()
        .map(|name| ("release build/fixture café.exe", name.as_str()))
        .collect::<Vec<_>>();
    fs::write(&fixture.config, with_files(&mappings)).unwrap();
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("1024"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!fixture.output.exists());
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_unsafe_asset_paths_under_the_conservative_windows_policy() {
    let fixture = fixture();
    fs::write(fixture.project.join("asset.dat"), b"asset").unwrap();
    let invalid = [
        "",
        "/absolute",
        "C:/drive",
        "C:drive",
        "//server/share",
        r"\\server\share",
        "../escape",
        "a/../escape",
        "a/./file",
        "a//file",
        "a/",
        "data:stream",
        "NUL.txt",
        "con",
        "a/COM1.txt",
        "LPT9",
        "trailing.",
        "trailing ",
        "bad?name",
        "bad|name",
        "bad\u{1f}name",
    ];
    for path in invalid {
        for mappings in [[(path, "asset.dat")], [("asset.dat", path)]] {
            fs::write(&fixture.config, with_files(&mappings)).unwrap();
            let result = run_package(&fixture);
            assert!(!result.status.success(), "accepted {mappings:?}");
            assert!(!fixture.output.exists());
            assert_no_owned_staging_dirs(fixture.area.path());
        }
    }
    for source in ["CONIN$.txt", "conout$", "COM¹.log", "LPT²", "CON .txt"] {
        fs::write(&fixture.config, with_files(&[(source, "asset.dat")])).unwrap();
        let result = run_package(&fixture);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("reserved Windows device name"),
            "{source}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    for destination in [
        "café.dat".to_string(),
        "a".repeat(181),
        format!("{}/{}", "a".repeat(120), "b".repeat(120)),
    ] {
        fs::write(&fixture.config, with_files(&[("asset.dat", &destination)])).unwrap();
        assert!(!run_package(&fixture).status.success());
    }
    let source = (0..7)
        .map(|_| "a".repeat(150))
        .collect::<Vec<_>>()
        .join("/");
    fs::write(&fixture.config, with_files(&[(&source, "asset.dat")])).unwrap();
    let result = run_package(&fixture);
    assert!(String::from_utf8_lossy(&result.stderr).contains("1024 UTF-8 bytes"));
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_oversized_asset_before_copying_and_preserves_unrelated_material() {
    let fixture = fixture();
    let source = fixture.project.join("huge.dat");
    let file = sparse_file(&source, 2 * 1024 * 1024 * 1024 + 1);
    let unrelated = fixture.area.path().join(".bown-stage-not-owned");
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("keep"), b"belongs to another operation").unwrap();
    fs::write(&fixture.config, with_files(&[("huge.dat", "huge.dat")])).unwrap();
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("2 GiB"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!fixture.output.exists());
    assert_eq!(file.metadata().unwrap().len(), 2 * 1024 * 1024 * 1024 + 1);
    assert_eq!(
        fs::read(unrelated.join("keep")).unwrap(),
        b"belongs to another operation"
    );
    assert_eq!(fs::read_dir(fixture.area.path()).unwrap().count(), 3);
}

#[test]
fn rejects_total_payload_over_4_gib_before_opening_large_files() {
    let fixture = fixture();
    let _held_writer = sparse_file(&fixture.project.join("huge.dat"), 2 * 1024 * 1024 * 1024);
    fs::write(
        &fixture.config,
        with_files(&[("huge.dat", "a.dat"), ("huge.dat", "b.dat")]),
    )
    .unwrap();
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("4 GiB total"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_missing_nonregular_reparse_and_unknown_field_assets_without_publishing() {
    let fixture = fixture();
    fs::create_dir(fixture.project.join("directory.dat")).unwrap();
    let external = fixture.area.path().join("external");
    fs::create_dir(&external).unwrap();
    fs::write(external.join("asset.dat"), b"external bytes").unwrap();
    create_junction(&fixture.project.join("linked"), &external);
    let cases = [
        (
            with_files(&[("missing.dat", "asset.dat")]),
            "cannot read declared input",
        ),
        (
            with_files(&[("directory.dat", "asset.dat")]),
            "not a regular file",
        ),
        (
            with_files(&[("linked/asset.dat", "asset.dat")]),
            "reparse point",
        ),
        (with_files(&[("linked", "asset.dat")]), "reparse point"),
        (
            format!(
                "{}\nrecursive = true",
                with_files(&[("missing.dat", "asset.dat")])
            ),
            "unknown field",
        ),
    ];
    for (config, expected) in cases {
        fs::write(&fixture.config, config).unwrap();
        let result = run_package(&fixture);
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(expected),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(!fixture.output.exists());
        assert_eq!(
            fs::read(external.join("asset.dat")).unwrap(),
            b"external bytes"
        );
        assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
        assert_no_owned_staging_dirs(fixture.area.path());
    }
}

#[test]
fn accepts_1024_payloads_including_an_empty_asset() {
    let fixture = fixture();
    fs::write(fixture.project.join("empty.dat"), b"").unwrap();
    let names = (0..1023)
        .map(|index| format!("assets/{index:04}.dat"))
        .collect::<Vec<_>>();
    let mappings = names
        .iter()
        .map(|name| ("empty.dat", name.as_str()))
        .collect::<Vec<_>>();
    fs::write(&fixture.config, with_files(&mappings)).unwrap();
    let result = run_package(&fixture);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut zip =
        ZipArchive::new(fs::File::open(fixture.output.join("candidate.zip")).unwrap()).unwrap();
    assert_eq!(zip.len(), 1024);
    for index in 1..1024 {
        let entry = zip.by_index(index).unwrap();
        assert_eq!(entry.name(), format!("assets/{:04}.dat", index - 1));
        assert_eq!(entry.size(), 0);
    }
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture.output.join("inventory.json")).unwrap()).unwrap();
    assert_eq!(inventory["payload"].as_array().unwrap().len(), 1024);
    assert_eq!(
        inventory["payload"][1023]["sha256"],
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn rejects_asset_input_output_overlap_and_preserves_existing_output_file() {
    let mut fixture = fixture();
    fs::write(fixture.project.join("asset.dat"), b"asset").unwrap();
    fs::write(&fixture.config, with_files(&[("asset.dat", "asset.dat")])).unwrap();
    fixture.output = fixture.project.join("asset.dat").join("candidate");
    assert!(!run_package(&fixture).status.success());
    fixture.output = fixture.project.join("assets candidate");
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("outside the configuration/input directory")
    );
    fixture.output = fixture.area.path().join("existing file");
    fs::write(&fixture.output, b"unrelated file").unwrap();
    assert!(!run_package(&fixture).status.success());
    assert_eq!(fs::read(&fixture.output).unwrap(), b"unrelated file");
    assert_eq!(
        fs::read(fixture.project.join("asset.dat")).unwrap(),
        b"asset"
    );
    assert_no_owned_staging_dirs(fixture.area.path());
}

#[test]
fn copy_failure_cleans_only_its_stage_and_preserves_all_inputs() {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = fixture();
    let asset = fixture.project.join("busy.dat");
    fs::write(&asset, b"busy declared input").unwrap();
    fs::write(&fixture.config, with_files(&[("busy.dat", "z-busy.dat")])).unwrap();
    let other = fixture.area.path().join(".bown-stage-another-owner");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("keep"), b"other owner").unwrap();
    let held = fs::OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(&asset)
        .unwrap();
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("cannot open regular input file"));
    drop(held);
    assert!(!fixture.output.exists());
    assert_eq!(fs::read(&asset).unwrap(), b"busy declared input");
    assert_eq!(fs::read(&fixture.source).unwrap(), fixture.executable);
    assert_eq!(fs::read(other.join("keep")).unwrap(), b"other owner");
    assert_eq!(fs::read_dir(fixture.area.path()).unwrap().count(), 3);
}

#[test]
fn rejects_oversized_config_and_reparse_output_parent() {
    let mut fixture = fixture();
    fs::write(&fixture.config, " ".repeat(1024 * 1024 + 1)).unwrap();
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("configuration exceeds 1 MiB"));
    fs::write(&fixture.config, valid_config()).unwrap();
    let parent = fixture.area.path().join("output parent");
    fs::create_dir(&parent).unwrap();
    let alias = fixture.area.path().join("output junction");
    create_junction(&alias, &parent);
    fixture.output = alias.join("candidate");
    let result = run_package(&fixture);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("reparse point"));
    assert!(!fixture.output.exists());
    assert_eq!(fs::read_dir(parent).unwrap().count(), 0);
    assert_no_owned_staging_dirs(fixture.area.path());
}
