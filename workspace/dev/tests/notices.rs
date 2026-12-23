use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

fn package(name: &str, version: &str) -> Value {
    json!({
        "id": name, "name": name, "version": version, "source": "registry+test",
        "manifest_path": format!("{name}/Cargo.toml"), "license": "MIT", "license_file": null,
        "repository": null, "authors": ["André"]
    })
}

fn generate(root: &Path, mut packages: Vec<Value>, deps: Value) -> (Output, String, Value) {
    let mut app = package("app", "1.0.0");
    app["source"] = Value::Null;
    let mut nodes = vec![json!({"id":"app", "features":[], "deps":deps})];
    for package in &packages {
        let id = &package["id"];
        fs::create_dir_all(root.join(id.as_str().unwrap())).unwrap();
        nodes.push(json!({"id":id, "features":["z", "a"], "deps":[]}));
    }
    packages.push(app);
    let metadata = json!({"packages":packages, "resolve":{"root":"app", "nodes":nodes}});
    fs::write(root.join("metadata.json"), format!("\u{feff}{metadata}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_notices"))
        .current_dir(root)
        .args(["metadata.json", "text/notices.txt", "audit/ledger.json"])
        .output()
        .unwrap();
    let notices = fs::read_to_string(root.join("text/notices.txt"))
        .unwrap_or_else(|error| panic!("{error}: {output:?}"));
    let ledger =
        serde_json::from_slice(&fs::read(root.join("audit/ledger.json")).unwrap()).unwrap();
    (output, notices, ledger)
}

#[test]
fn missing_texts_fail_after_writing_evidence_for_review() {
    let dir = tempfile::tempdir().unwrap();
    let (output, notices, ledger) = generate(
        dir.path(),
        vec![package("mac", "0.1.2"), package("test-only", "1.0.0")],
        json!([
            {"pkg":"test-only", "dep_kinds":[{"kind":"dev"}]},
            {"pkg":"mac", "dep_kinds":[{"kind":"dev"}, {"kind":"build"}]}
        ]),
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"packages":1,"missingNoticeFiles":["mac 0.1.2"]})
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap().trim(),
        "Review missing license texts before redistributing the binary."
    );
    assert!(notices.contains("mac 0.1.2\nDeclared license: MIT\nAuthors from manifest: André\n"));
    assert_eq!(
        ledger,
        json!([{
            "name":"mac", "version":"0.1.2", "source":"registry+test", "license":"MIT",
            "authors":["André"],"repository":null,"features":["a","z"],"noticeFiles":[]
        }])
    );
}

#[test]
fn includes_declared_and_bundled_files_and_hashes_original_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("dep/vendor/Licences")).unwrap();
    fs::write(root.join("dep/terms"), "abc").unwrap();
    fs::write(root.join("dep/vendor/Licences/bsd"), [0xff]).unwrap();
    fs::write(root.join("dep/vendor/NOTICE.txt"), "notice").unwrap();
    fs::write(root.join("dep/README"), "ignored").unwrap();
    let mut dep = package("dep", "2.0.0");
    dep["license_file"] = json!("terms");
    let (output, notices, ledger) = generate(
        root,
        vec![dep],
        json!([{"pkg":"dep", "dep_kinds":[{"kind":null}]}]),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(notices.ends_with("--- terms ---\nabc\n\n\n--- vendor/Licences/bsd ---\n�\n\n\n--- vendor/NOTICE.txt ---\nnotice\n"));
    let files = ledger[0]["noticeFiles"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(
        files[0],
        json!({"path":"terms", "sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"})
    );
    assert_eq!(
        files[1]["sha256"],
        "a8100ae6aa1940d0b663bb31cd466142ebbdbd5187131b92d93818987832eb89"
    );
    let raw = fs::read_to_string(root.join("audit/ledger.json")).unwrap();
    assert!(raw.contains("Andr\\u00e9"));
}

#[test]
fn supplements_match_exact_versions_and_keep_provenance() {
    let dir = tempfile::tempdir().unwrap();
    let (output, notices, ledger) = generate(
        dir.path(),
        vec![package("zune-inflate", "0.2.54"), package("mac", "0.1.1")],
        json!([
            {"pkg":"zune-inflate", "dep_kinds":[{"kind":null}]},
            {"pkg":"mac", "dep_kinds":[{"kind":"build"}]}
        ]),
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        ledger[0]["noticeFiles"][0]["path"],
        "supplement/standard-MIT.txt"
    );
    assert!(notices.contains("MIT license terms."));
    let zune = &ledger[1]["noticeFiles"][0];
    assert_eq!(zune["path"], "supplement/zune.txt");
    assert!(
        zune["source"]
            .as_str()
            .unwrap()
            .contains("etemesi254/zune-image/")
    );
    assert!(notices.contains(&format!(
        "--- Supplement: {} ---",
        zune["source"].as_str().unwrap()
    )));
    assert!(notices.contains("\nApache License\n"));
}

#[test]
fn includes_ring_license_comments_even_in_inactive_sources() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("ring/arm")).unwrap();
    fs::write(
        root.join("ring/arm/code.S"),
        "// Copyright A\r\n// Permission granted\r\n\r\n/* copyright B license */\n// unrelated\n",
    )
    .unwrap();
    let (output, notices, ledger) = generate(
        root,
        vec![package("ring", "0.17.0")],
        json!([{"pkg":"ring", "dep_kinds":[{"kind":null}]}]),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(notices.ends_with("--- License comments: arm/code.S ---\n// Copyright A\n// Permission granted\n\n/* copyright B license */\n"));
    assert_eq!(
        ledger[0]["noticeFiles"][0]["path"],
        "arm/code.S (license comments)"
    );
}
