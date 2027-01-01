use super::fixtures::{
    VerificationFixture, read_inventory, run_verify, run_verify_with, verification_fixture,
    verify_unchanged, write_inventory, write_u32,
};
use bown::{ImportReport, VerificationOptions, verify_with_options};

const OPTIONAL: usize = 0x98;
const SECTION: usize = OPTIONAL + 240;
const IMPORT: usize = OPTIONAL + 120;
const RAW: usize = 0x200;
const RVA: u32 = 0x2000;

// One PE32+ section, with the strings after the import directory.
pub(super) fn image(names: &[&str]) -> Vec<u8> {
    let table_size = (names.len() + 1) * 20;
    let size = table_size + names.iter().map(|name| name.len() + 1).sum::<usize>();
    let mut bytes = vec![0; RAW + size];
    bytes[..2].copy_from_slice(b"MZ");
    write_u32(&mut bytes, 60, 0x80);
    bytes[128..132].copy_from_slice(b"PE\0\0");
    bytes[132..134].copy_from_slice(&0x8664_u16.to_le_bytes());
    bytes[134] = 1;
    bytes[148] = 240;
    bytes[150] = 2;
    bytes[OPTIONAL..OPTIONAL + 2].copy_from_slice(&0x20b_u16.to_le_bytes());
    write_u32(&mut bytes, OPTIONAL + 60, RAW as u32);
    write_u32(&mut bytes, OPTIONAL + 108, 16);
    write_u32(&mut bytes, IMPORT, RVA);
    write_u32(&mut bytes, IMPORT + 4, table_size as u32);
    write_u32(&mut bytes, SECTION + 8, size as u32);
    write_u32(&mut bytes, SECTION + 12, RVA);
    write_u32(&mut bytes, SECTION + 16, size as u32);
    write_u32(&mut bytes, SECTION + 20, RAW as u32);
    let mut next = table_size;
    for (i, name) in names.iter().enumerate() {
        let descriptor = RAW + 20 * i;
        write_u32(&mut bytes, descriptor, RVA); // Deliberately self-referential thunk.
        write_u32(&mut bytes, descriptor + 12, RVA + next as u32);
        write_u32(&mut bytes, descriptor + 16, RVA);
        bytes[RAW + next..RAW + next + name.len()].copy_from_slice(name.as_bytes());
        next += name.len() + 1;
    }
    bytes
}

fn scan(fixture: &VerificationFixture) -> String {
    let result = verify_unchanged(fixture, &["--imports"]);
    assert!(result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("recorded integrity matches"));
    String::from_utf8(result.stderr).unwrap()
}

#[test]
fn reports_only_static_dll_locations_in_a_verified_candidate() {
    let pe = image(&[
        "Example.dll",
        "EXAMPLE.DLL",
        "Side.dll",
        "Away.dll",
        "api-ms-win-core-test-l1-1-0.dll",
        "KERNEL32.dll",
    ]);
    let fixture = verification_fixture(&[
        ("bin/App.exe", &pe),
        ("BIN/side.DLL", b"side"),
        ("bin/api-ms-win-core-test-l1-1-0.dll", b"contract"),
        ("sub/away.dll", b"away"),
        ("sub/SIDE.dll", b"second copy"),
    ]);
    assert!(run_verify(&fixture).stderr.is_empty());
    let text = scan(&fixture);
    assert_eq!(
        text.to_ascii_lowercase().matches("example.dll").count(),
        1,
        "{text}"
    );
    for expected in [
        "Example.dll: missing",
        "Side.dll: beside",
        "Away.dll: elsewhere",
        "api-ms-win-core-test-l1-1-0.dll: API set",
        "KERNEL32.dll: missing",
        "Windows can supply",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert_eq!(scan(&fixture), text);
    let mut inventory = read_inventory(&fixture);
    inventory["payload"].as_array_mut().unwrap().reverse();
    write_inventory(&fixture, &inventory);
    let report = verify_with_options(
        &fixture.inventory,
        VerificationOptions::default().with_imports(),
    )
    .unwrap();
    let Some(ImportReport::Complete(items)) = report.imports else {
        panic!("expected complete scan")
    };
    assert_eq!(
        items
            .iter()
            .map(|item| item.name.as_str())
            .collect::<Vec<_>>(),
        [
            "api-ms-win-core-test-l1-1-0.dll",
            "Away.dll",
            "Example.dll",
            "KERNEL32.dll",
            "Side.dll"
        ]
    );
    let sibling = verification_fixture(&[
        ("bin/App.exe", &pe),
        ("assets/example.dll", b"other"),
        ("bin/EXAMPLE.dll", b"copy"),
    ]);
    assert!(scan(&sibling).contains("Example.dll: beside"));
}

fn report(image: &[u8]) -> ImportReport {
    let fixture = verification_fixture(&[("app.exe", image), ("next.dll", b"next.dll\0")]);
    verify_with_options(
        &fixture.inventory,
        VerificationOptions::default().with_imports(),
    )
    .unwrap()
    .imports
    .unwrap()
}

#[test]
fn distinguishes_absent_empty_and_incomplete_directories() {
    let mut pe = image(&[]);
    assert_eq!(report(&pe), ImportReport::Complete(vec![]));
    write_u32(&mut pe, OPTIONAL + 108, 1);
    assert_eq!(report(&pe), ImportReport::Absent);
    write_u32(&mut pe, OPTIONAL + 108, 2);
    write_u32(&mut pe, IMPORT, 0);
    assert_eq!(report(&pe), ImportReport::Incomplete);
    write_u32(&mut pe, IMPORT + 4, 0);
    assert_eq!(report(&pe), ImportReport::Absent);
    assert_eq!(
        scan(&verification_fixture(&[("app.exe", &pe)])),
        "No static import directory.\n"
    );
    let non_pe = verification_fixture(&[("app.exe", b"arbitrary bytes")]);
    let plain = run_verify(&non_pe);
    assert!(plain.status.success() && plain.stderr.is_empty());
    assert!(scan(&non_pe).contains("warning: static import scan incomplete"));
}

#[test]
fn never_reports_malformed_or_adjacent_data_as_clean_imports() {
    let original = image(&["Example.dll"]);
    for (field, value) in [
        (0, 0),
        (60, u32::MAX),
        (128, 0),
        (132, 0),
        (148, 0x0002_0078),
        (OPTIONAL, 0x10b),
        (OPTIONAL + 108, 17),
        (OPTIONAL + 60, 8),
        (IMPORT, u32::MAX),
        (IMPORT + 4, 39),
        (IMPORT + 4, 0),
        (IMPORT + 4, u32::MAX),
        (SECTION + 8, 40),
        (SECTION + 12, u32::MAX),
        (SECTION + 16, 40),
        (SECTION + 20, u32::MAX),
        (SECTION + 20, RAW as u32 + 1),
        (RAW + 12, u32::MAX),
        (RAW + 12, 0),
        (RAW + 20, 1),
    ] {
        let mut pe = original.clone();
        write_u32(&mut pe, field, value);
        assert_eq!(
            report(&pe),
            ImportReport::Incomplete,
            "field {field}, value {value}"
        );
    }
    for length in [
        0,
        63,
        128,
        148,
        200,
        SECTION + 39,
        RAW + 39,
        original.len() - 1,
    ] {
        assert_eq!(report(&original[..length]), ImportReport::Incomplete);
    }
    for name in [
        "",
        "bad\x1b[31m.dll",
        "../file.dll",
        "D:\\file.dll",
        "\n.dll",
    ] {
        assert_eq!(report(&image(&[name])), ImportReport::Incomplete);
    }
    let mut no_nul = original.clone();
    *no_nul.last_mut().unwrap() = b'x';
    assert_eq!(report(&no_nul), ImportReport::Incomplete);
    let mut next = original.clone();
    let offset = (next.len() - RAW + 30 + "next.dll".len()) as u32;
    write_u32(&mut next, RAW + 12, RVA + offset);
    write_u32(&mut next, SECTION + 8, offset + 9);
    write_u32(&mut next, SECTION + 16, offset + 9);
    assert_eq!(report(&next), ImportReport::Incomplete);
    let mut overlap = original;
    overlap[134] = 2;
    overlap.copy_within(SECTION..SECTION + 40, SECTION + 40);
    write_u32(&mut overlap, SECTION + 40 + 16, 0);
    assert_eq!(report(&overlap), ImportReport::Incomplete);
    write_u32(&mut overlap, SECTION + 40 + 12, RVA * 2);
    write_u32(&mut overlap, SECTION + 40 + 16, 1);
    assert_eq!(report(&overlap), ImportReport::Incomplete);
}

#[test]
fn checks_exact_section_descriptor_and_nul_inclusive_name_limits() {
    let mut pe = image(&["one.dll"]);
    pe.splice(RAW..RAW, vec![0; 4096]);
    write_u32(&mut pe, SECTION + 20, RAW as u32 + 4096);
    write_u32(&mut pe, OPTIONAL + 60, RAW as u32 + 4096);
    pe[134] = 96;
    assert!(matches!(report(&pe), ImportReport::Complete(_)));
    pe[134] = 97;
    assert_eq!(report(&pe), ImportReport::Incomplete);
    assert!(matches!(
        report(&image(&vec!["one.dll"; 4095])),
        ImportReport::Complete(_)
    ));
    assert_eq!(
        report(&image(&vec!["one.dll"; 4096])),
        ImportReport::Incomplete
    );
    assert!(matches!(
        report(&image(&[&"a".repeat(255)])),
        ImportReport::Complete(_)
    ));
    assert_eq!(
        report(&image(&[&"a".repeat(256)])),
        ImportReport::Incomplete
    );
}

#[test]
fn reports_both_ordinal_and_named_dlls_without_following_thunks() {
    let mut pe = image(&["ordinal.dll", "named.dll"]);
    let end = pe.len() - RAW;
    pe.resize(RAW + end + 40, 0);
    for field in [SECTION + 8, SECTION + 16] {
        write_u32(&mut pe, field, end as u32 + 40);
    }
    for (index, offset) in [(0, 0), (1, 16)] {
        for field in [0, 16] {
            write_u32(&mut pe, RAW + index * 20 + field, RVA + end as u32 + offset);
        }
    }
    let thunk = RAW + end;
    pe[thunk..thunk + 8].copy_from_slice(&((1_u64 << 63) | 7).to_le_bytes());
    write_u32(&mut pe, thunk + 16, RVA + end as u32 + 32);
    pe[thunk + 34..thunk + 38].copy_from_slice(b"Func");
    let ImportReport::Complete(items) = report(&pe) else {
        panic!("expected both DLLs")
    };
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name, "named.dll");
    assert_eq!(items[1].name, "ordinal.dll");
}

#[test]
fn warns_about_dll_locations_beyond_the_display_limit() {
    let names = (0..19).map(|i| format!("f{i:02}.dll")).collect::<Vec<_>>();
    let pe = image(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let mut files = vec![("app.exe", pe.as_slice()), ("other/f17.dll", b"data")];
    for name in &names[..16] {
        files.push((name, b"data"));
    }
    files.push(("f18.dll", b"data"));
    let text = scan(&verification_fixture(&files));
    assert!(text.contains("3 additional import names omitted"), "{text}");
    assert!(text.contains("warning: 1 missing, 1 elsewhere"), "{text}");
    assert!(!text.contains("f16.dll"));
}

#[test]
fn bounds_diagnostics_and_keeps_required_checks_fatal() {
    let names = (0..31)
        .map(|i| format!("file{i:02}.dll"))
        .collect::<Vec<_>>();
    let pe = image(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let fixture = verification_fixture(&[("app.exe", &pe)]);
    let text = scan(&fixture);
    assert_eq!(text.matches(".dll: missing from the archive").count(), 16);
    assert!(text.contains("15 additional import names omitted"));
    assert!(text.contains("warning: 15 missing, 0 elsewhere"));
    std::fs::write(
        fixture.unrelated.join("rules.toml"),
        "schema_version=1\n[[files]]\npath='missing.dat'",
    )
    .unwrap();
    let check = |expected: &str| {
        let output = run_verify_with(&fixture, &["--imports", "--expect", "rules.toml"]);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(expected) && !error.contains("file00.dll"),
            "{error}"
        );
    };
    check("layout assertion file is missing");
    let mut bytes = std::fs::read(&fixture.archive).unwrap();
    bytes[80] ^= 1;
    std::fs::write(&fixture.archive, bytes).unwrap();
    check("archive SHA-256 does not match");
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn inspects_the_native_test_executable_as_read_only_data() {
    let bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    assert!(matches!(report(&bytes), ImportReport::Complete(items) if !items.is_empty()));
}
