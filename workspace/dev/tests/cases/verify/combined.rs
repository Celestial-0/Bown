use super::fixtures::{
    VerificationFixture, read_inventory, verification_fixture, verify_unchanged, write_inventory,
};
use super::{imports, linux, publisher};
use std::fs;

const REQUESTED_CHECKS: [&str; 9] = [
    "--signature",
    "inventory.sig",
    "--allowed-signers",
    "allow",
    "--principal",
    publisher::PRINCIPAL,
    "--expect",
    "rules.toml",
    "--imports",
];

fn sign_with_layout_rules(fixture: &VerificationFixture) {
    fs::write(
        fixture.unrelated.join("rules.toml"),
        "schema_version = 1\n\n[[files]]\npath = \"resources/marker.dat\"\nmin_size_bytes = 7\n",
    )
    .unwrap();
    publisher::sign(fixture, "bown-inventory", "sha512");
}

fn windows_fixture() -> VerificationFixture {
    let pe = imports::image(&["Missing.dll"]);
    verification_fixture(&[
        ("bin/App.exe", &pe),
        ("bin/resources/marker.dat", b"runtime"),
    ])
}

fn linux_fixture() -> VerificationFixture {
    let pe = imports::image(&["Missing.dll"]);
    linux::linux_pair(&[
        ("bin/demo.exe", &pe),
        ("bin/resources/marker.dat", b"runtime"),
    ])
}

fn check_candidate(fixture: &VerificationFixture) -> String {
    sign_with_layout_rules(fixture);
    let result = verify_unchanged(fixture, &REQUESTED_CHECKS);
    assert!(result.status.success(), "{result:?}");
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stdout.contains("recorded integrity matches"), "{stdout}");
    assert!(
        stdout.contains("Authenticated publisher release@example.org"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Checked 1 independent layout assertion."),
        "{stdout}"
    );
    stderr
}

#[test]
fn combines_publisher_layout_and_import_checks_for_both_targets() {
    let windows = windows_fixture();
    let linux = linux_fixture();
    let stderr = check_candidate(&windows);
    assert!(stderr.contains("Missing.dll: missing"), "{stderr}");
    assert_eq!(
        check_candidate(&linux),
        "Static import scan unavailable for this target.\n"
    );

    for fixture in [&windows, &linux] {
        let reject = |path: &std::path::Path, bytes: &[u8], message: &str| {
            let original = fs::read(path).unwrap();
            fs::write(path, bytes).unwrap();
            publisher::fails(fixture, &REQUESTED_CHECKS, message);
            fs::write(path, original).unwrap();
        };
        reject(
            &fixture.unrelated.join("inventory.sig"),
            b"malformed",
            "malformed or unsupported publisher signature",
        );
        reject(
            &fixture.unrelated.join("allow"),
            format!("{} ssh-ed25519 invalid\n", publisher::PRINCIPAL).as_bytes(),
            "malformed or unsupported allowed signers policy",
        );
        reject(
            &fixture.unrelated.join("rules.toml"),
            b"schema_version = 1\n\n[[files]]\npath = \"missing.dat\"\n",
            "layout assertion file is missing from archive",
        );
        let mut archive = fs::read(&fixture.archive).unwrap();
        archive[80] ^= 1;
        reject(
            &fixture.archive,
            &archive,
            "release archive SHA-256 does not match its inventory",
        );
        let mut inventory = fs::read(&fixture.inventory).unwrap();
        inventory.push(b' ');
        reject(
            &fixture.inventory,
            &inventory,
            "signature does not match the inventory",
        );
    }
}

#[test]
fn authenticated_inventory_cannot_mask_a_payload_digest_mismatch() {
    for fixture in [windows_fixture(), linux_fixture()] {
        let mut inventory = read_inventory(&fixture);
        inventory["payload"][1]["sha256"] = serde_json::json!("0".repeat(64));
        write_inventory(&fixture, &inventory);
        sign_with_layout_rules(&fixture);
        publisher::fails(
            &fixture,
            &REQUESTED_CHECKS,
            "ZIP payload SHA-256 does not match its inventory",
        );
    }
}
