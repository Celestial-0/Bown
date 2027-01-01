use super::fixtures::{VerificationFixture, verification_fixture, verify_unchanged as verify};
use std::fs;
use std::process::Command;

pub(super) const PRINCIPAL: &str = "release@example.org";
const OPTIONS: [&str; 6] = [
    "--signature",
    "inventory.sig",
    "--allowed-signers",
    "allow",
    "--principal",
    PRINCIPAL,
];

fn options_with_revocations() -> Vec<&'static str> {
    [OPTIONS.as_slice(), &["--revoked-keys", "revoked"]].concat()
}

// Drop the private key before running Bown.
pub(super) fn sign(fixture: &VerificationFixture, namespace: &str, hash: &str) -> String {
    let keys = tempfile::tempdir().unwrap();
    let keygen = |args: &[&str]| {
        let result = Command::new("ssh-keygen")
            .current_dir(keys.path())
            .args(args)
            .output()
            .expect("OpenSSH ssh-keygen is required for publisher interoperability");
        assert!(result.status.success(), "{result:?}");
    };
    keygen(&[
        "-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f", "key",
    ]);
    keygen(&[
        "-q",
        "-Y",
        "sign",
        "-f",
        "key",
        "-n",
        namespace,
        "-O",
        &format!("hashalg={hash}"),
        fixture.inventory.to_str().unwrap(),
    ]);
    fs::rename(
        fixture.inventory.with_extension("json.sig"),
        fixture.unrelated.join("inventory.sig"),
    )
    .unwrap();
    let key = fs::read_to_string(keys.path().join("key.pub")).unwrap();
    fs::write(
        fixture.unrelated.join("allow"),
        format!("{PRINCIPAL} {key}"),
    )
    .unwrap();
    key.trim().to_owned()
}

pub(super) fn fails(fixture: &VerificationFixture, options: &[&str], message: &str) {
    let result = verify(fixture, options);
    assert_eq!(result.status.code(), Some(2), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.contains(message), "expected {message:?} in {error:?}");
    assert!(
        !error.contains("AAAAC3") && !error.contains('\x1b'),
        "{error:?}"
    );
}

#[test]
fn authenticates_every_byte_at_the_inventory_limit() {
    let fixture = verification_fixture(&[("App.exe", b"independent")]);
    let mut bytes = fs::read(&fixture.inventory).unwrap();
    bytes.resize(1024 * 1024, b' ');
    fs::write(&fixture.inventory, &bytes).unwrap();
    sign(&fixture, "bown-inventory", "sha512");
    assert!(verify(&fixture, &OPTIONS).status.success());

    *bytes.last_mut().unwrap() = b'\n';
    fs::write(&fixture.inventory, &bytes).unwrap();
    assert!(verify(&fixture, &[]).status.success());
    fails(&fixture, &OPTIONS, "signature does not match the inventory");
}

#[test]
fn authenticates_the_exact_inventory_before_parsing_it() {
    let fixture = verification_fixture(&[("App.exe", b"independent")]);
    sign(&fixture, "bown-inventory", "sha512");
    let result = verify(&fixture, &OPTIONS);
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{result:?}"
    );
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("Authenticated publisher release@example.org")
    );

    let mut bytes = fs::read(&fixture.inventory).unwrap();
    bytes.push(b' ');
    fs::write(&fixture.inventory, &bytes).unwrap();
    assert!(verify(&fixture, &[]).status.success());
    fails(&fixture, &OPTIONS, "signature does not match the inventory");
    fs::write(&fixture.inventory, b"invalid JSON").unwrap();
    fs::remove_file(&fixture.archive).unwrap();
    fails(&fixture, &OPTIONS, "signature does not match the inventory");
}

#[test]
fn any_current_grant_suffices_unless_the_key_is_revoked() {
    let fixture = verification_fixture(&[("App.exe", b"independent")]);
    let key = sign(&fixture, "bown-inventory", "sha256");
    let other = sign(
        &verification_fixture(&[("App.exe", b"other")]),
        "bown-inventory",
        "sha512",
    );
    let policy = fixture.unrelated.join("allow");
    let revoked = fixture.unrelated.join("revoked");
    let signature = fixture.unrelated.join("inventory.sig");
    let expired = format!("{PRINCIPAL} valid-before=\"20000101000000Z\" {key}");
    let future = format!("{PRINCIPAL} valid-after=\"99990101000000Z\" {key}");
    let current = format!(
        "dev,{PRINCIPAL}\tnamespaces=\"git,bown-inventory\",valid-after=\"20000101000000Z\",valid-before=\"99990101000000Z\"  {key}"
    );
    for (line, diagnostic) in [
        (expired.clone(), "expired"),
        (future.clone(), "not yet valid"),
        (format!("{PRINCIPAL} namespaces=\"git\" {key}"), "namespace"),
        (
            format!("other {key}\n{PRINCIPAL} {other}"),
            "principal is not authorized",
        ),
        (
            format!("{PRINCIPAL} {other}"),
            "key is not in the allowed signers",
        ),
    ] {
        fs::write(&policy, line).unwrap();
        fails(&fixture, &OPTIONS, diagnostic);
    }
    fs::write(
        &policy,
        format!(
            "  # comment\r\n\n{expired}\n{current}\n{current}\n{future}\n{PRINCIPAL} {other}\n"
        ),
    )
    .unwrap();
    fs::write(&revoked, format!("# retired\n{other}\n")).unwrap();
    let options = options_with_revocations();
    let result = verify(&fixture, &options);
    assert!(
        result.status.success() && result.stderr.is_empty(),
        "{result:?}"
    );
    let check = || {
        bown::verify_with_options(
            &fixture.inventory,
            bown::VerificationOptions::default().with_publisher(bown::PublisherPolicy {
                signature: &signature,
                allowed_signers: &policy,
                principal: PRINCIPAL,
                revoked_keys: Some(&revoked),
            }),
        )
    };
    assert_eq!(check().unwrap().publisher.unwrap().principal, PRINCIPAL);
    fs::write(
        &revoked,
        format!(
            "{other}\n{}\n",
            key.replace(" fixture", "\tchanged comment")
        ),
    )
    .unwrap();
    fails(&fixture, &options, "key is revoked");
    assert!(check().err().unwrap().to_string().contains("revoked"));
}

#[test]
fn publisher_checks_never_replace_archive_or_payload_checks() {
    let fixture = verification_fixture(&[("App.exe", b"original")]);
    sign(&fixture, "bown-inventory", "sha512");
    let mut archive = fs::read(&fixture.archive).unwrap();
    archive[35] ^= 1;
    fs::write(&fixture.archive, &archive).unwrap();
    fails(&fixture, &OPTIONS, "archive SHA-256 does not match");
    fs::write(&fixture.archive, &archive[..30]).unwrap();
    fails(&fixture, &OPTIONS, "archive size does not match");

    let replacement = verification_fixture(&[("App.exe", b"replacement")]);
    fs::copy(&replacement.archive, &fixture.archive).unwrap();
    fs::copy(&replacement.inventory, &fixture.inventory).unwrap();
    assert!(verify(&fixture, &[]).status.success());
    fails(&fixture, &OPTIONS, "signature does not match the inventory");

    let mut inventory = super::fixtures::read_inventory(&replacement);
    inventory["payload"][0]["sha256"] = serde_json::json!("0".repeat(64));
    super::fixtures::write_inventory(&replacement, &inventory);
    sign(&replacement, "bown-inventory", "sha256");
    fails(&replacement, &OPTIONS, "ZIP payload SHA-256 does not match");
}

#[test]
fn rejects_incomplete_requests_and_invalid_principals_without_falling_back() {
    let fixture = verification_fixture(&[("App.exe", b"app")]);
    let key = sign(&fixture, "bown-inventory", "sha512");
    let all = options_with_revocations();
    let (pairs, trailing) = all.as_chunks::<2>();
    assert!(trailing.is_empty());
    // Exercise every nonempty subset except the two complete requests.
    for mask in 1..16 {
        if mask & 7 == 7 {
            continue;
        }
        let mut options = Vec::new();
        for (index, pair) in pairs.iter().enumerate() {
            if mask & (1 << index) != 0 {
                options.extend_from_slice(pair);
            }
        }
        fails(
            &fixture,
            &options,
            "requires --signature, --allowed-signers and --principal together",
        );
    }
    let mut options = OPTIONS;
    let longest = "a".repeat(255);
    options[5] = &longest;
    fs::write(fixture.unrelated.join("allow"), format!("{longest} {key}")).unwrap();
    assert!(verify(&fixture, &options).status.success());
    let too_long = "a".repeat(256);
    for name in [
        "",
        "dev,release",
        "*",
        "!denied",
        "x y",
        "x\x1b[1m",
        &too_long,
    ] {
        options[5] = name;
        fails(&fixture, &options, "invalid expected publisher principal");
    }
}

#[test]
fn rejects_wrong_namespace_malformed_armor_and_changed_signature() {
    let git = verification_fixture(&[("App.exe", b"app")]);
    sign(&git, "git", "sha512");
    fails(&git, &OPTIONS, "wrong publisher signature namespace");

    let fixture = verification_fixture(&[("App.exe", b"app")]);
    sign(&fixture, "bown-inventory", "sha512");
    let path = fixture.unrelated.join("inventory.sig");
    let armor = fs::read_to_string(&path).unwrap();
    for malformed in [
        String::new(),
        format!("preamble\n{armor}"),
        format!("{armor}trailing"),
        format!("{armor}{armor}"),
        armor.replace("SSH SIGNATURE", "OTHER"),
        "x".repeat(65536),
    ] {
        fs::write(&path, malformed).unwrap();
        fails(
            &fixture,
            &OPTIONS,
            "malformed or unsupported publisher signature",
        );
    }
    fs::write(&path, vec![0; 65537]).unwrap();
    fails(&fixture, &OPTIONS, "signature file exceeds 65536 bytes");

    // Leave the padding intact so the signature still decodes.
    let tail = armor.find("-----END").unwrap();
    let index = armor[..tail]
        .bytes()
        .enumerate()
        .rev()
        .filter(|(_, c)| c.is_ascii_alphanumeric())
        .nth(8)
        .unwrap()
        .0;
    let mut bytes = armor.into_bytes();
    bytes[index] = if bytes[index] == b'A' { b'B' } else { b'A' };
    fs::write(&path, bytes).unwrap();
    fails(&fixture, &OPTIONS, "signature does not match the inventory");
}

#[test]
fn validates_the_entire_policy_even_after_a_matching_grant() {
    let fixture = verification_fixture(&[("App.exe", b"app")]);
    let key = sign(&fixture, "bown-inventory", "sha512");
    let allow = fixture.unrelated.join("allow");
    let grant = format!("{PRINCIPAL} {key}\n");
    for bad in [
        "*",
        "dev,*",
        "dev,",
        "a?",
        "!dev",
        "dev cert-authority",
        "dev unknown=\"v\"",
        "dev namespaces=\"\"",
        "dev namespaces=\"*,git\"",
        "dev namespaces=\"git,\"",
        "dev namespaces=git",
        "dev namespaces=\"git\",",
        "dev namespaces=\"git\",namespaces=\"git\"",
        "dev valid-after=\"20250101000000Z\",valid-after=\"20250101000000Z\"",
        "dev valid-before=\"20250101000000Z\",valid-before=\"20250101000000Z\"",
        "dev valid-before=\"20000101000000Z\",valid-after=\"20250101000000Z\"",
        "dev valid-before=\"20250229000000Z\"",
        "dev valid-before=\"20250101000000\"",
        "dev valid-before=\"20250101240000Z\"",
        "dev valid-after=\"20250101Z\"",
        "dev ssh-ed25519-cert-v01@openssh.com",
        "dev ssh-rsa",
        "dev ssh-ed25519 invalid",
    ] {
        fs::write(&allow, format!("{grant}{bad} {key}\n")).unwrap();
        fails(
            &fixture,
            &OPTIONS,
            "malformed or unsupported allowed signers policy at line 2",
        );
    }
    fs::write(&allow, &grant).unwrap();
    let mut options = OPTIONS.to_vec();
    options.extend(["--revoked-keys", "revoked"]);
    let revoked = fixture.unrelated.join("revoked");
    for bad in [
        "SSHKRL\n",
        "@revoked",
        "ssh-rsa invalid",
        "ssh-ed25519 truncated",
    ] {
        fs::write(&revoked, format!("{key}\n{bad}\n")).unwrap();
        fails(
            &fixture,
            &options,
            "malformed or unsupported revoked keys policy at line 2",
        );
    }
    fs::write(&revoked, "SSHKRL\n\0").unwrap();
    fails(&fixture, &options, "malformed revoked keys policy");

    for (path, prefix, label) in [
        (&revoked, "#", "revoked keys"),
        (&allow, &*grant, "allowed signers"),
    ] {
        fs::write(path, [0xff]).unwrap();
        fails(
            &fixture,
            &options,
            &format!("{label} file is not valid UTF-8"),
        );
        let mut bytes = prefix.as_bytes().to_vec();
        bytes.resize(1024 * 1024, b' ');
        fs::write(path, &bytes).unwrap();
        assert!(verify(&fixture, &options).status.success());
        bytes.push(b' ');
        fs::write(path, bytes).unwrap();
        fails(
            &fixture,
            &options,
            &format!("{label} file exceeds 1048576 bytes"),
        );
        fs::write(path, prefix).unwrap();
    }
}

#[test]
fn every_policy_input_requires_a_checked_regular_file() {
    let fixture = verification_fixture(&[("App.exe", b"app")]);
    sign(&fixture, "bown-inventory", "sha512");
    let mut options = OPTIONS.to_vec();
    options.extend(["--revoked-keys", "revoked"]);
    fs::write(fixture.unrelated.join("revoked"), "# empty").unwrap();
    let link = fixture.area.path().join("linked");
    crate::support::create_directory_link(&link, &fixture.unrelated);
    for (index, label) in [
        (1, "publisher signature"),
        (3, "allowed signers"),
        (7, "revoked keys"),
    ] {
        let name = options[index];
        let original = fixture.unrelated.join(name);
        let other = link.join(name);
        let mut linked = options.clone();
        linked[index] = other.to_str().unwrap();
        fails(&fixture, &linked, &format!("invalid {label} file"));
        let saved = original.with_extension("saved");
        fs::rename(&original, &saved).unwrap();
        fails(&fixture, &options, &format!("missing {label} file"));
        fs::create_dir(&original).unwrap();
        fails(&fixture, &options, &format!("invalid {label} file"));
        fs::remove_dir(&original).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&saved, &original).unwrap();
            fails(&fixture, &options, &format!("invalid {label} file"));
            fs::remove_file(&original).unwrap();
        }
        fs::rename(saved, original).unwrap();
    }
}
