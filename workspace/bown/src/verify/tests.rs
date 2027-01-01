use super::*;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::fs;
use std::io::{self, Cursor, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

// Keep the marker outside the local header and rawzip's 1 MiB end-record search
// so a reread after the first hash identifies payload inspection.
const INTERIOR: u64 = 512 * 1024;

struct Fixture {
    area: tempfile::TempDir,
    inventory_path: PathBuf,
    archive_path: PathBuf,
    inventory_bytes: Vec<u8>,
    archive_bytes: Vec<u8>,
}

impl Fixture {
    fn new() -> Self {
        let area = tempfile::tempdir().unwrap();
        let inventory_path = area.path().join("inventory.json");
        let archive_path = area.path().join("candidate.zip");
        let payload = vec![b'a'; 2 * 1024 * 1024];
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "Demo.exe",
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .unix_permissions(0o644),
        )
        .unwrap();
        zip.write_all(&payload).unwrap();
        let archive_bytes = zip.finish().unwrap().into_inner();
        let inventory = serde_json::json!({
            "schema_version": 1,
            "application": { "name": "Demo", "version": "1.2.3" },
            "target": "x86_64-pc-windows-msvc",
            "artifact": {
                "kind": "zip",
                "filename": "candidate.zip",
                "size_bytes": archive_bytes.len(),
                "sha256": digest(&archive_bytes),
                "signed": false,
            },
            "executable": "Demo.exe",
            "payload": [{
                "path": "Demo.exe",
                "size_bytes": payload.len(),
                "sha256": digest(&payload),
            }],
            "producer": { "name": "bown", "version": "3.2.1" },
        });
        let inventory_bytes = serde_json::to_vec_pretty(&inventory).unwrap();
        fs::write(&inventory_path, &inventory_bytes).unwrap();
        fs::write(&archive_path, &archive_bytes).unwrap();
        Self {
            area,
            inventory_path,
            archive_path,
            inventory_bytes,
            archive_bytes,
        }
    }

    fn assert_preserved(&self) {
        assert_eq!(
            fs::read(&self.inventory_path).unwrap(),
            self.inventory_bytes
        );
        assert_eq!(fs::read(&self.archive_path).unwrap(), self.archive_bytes);
        assert_eq!(fs::read_dir(self.area.path()).unwrap().count(), 2);
    }
}

#[test]
fn public_options_report_layout_evidence_without_changing_integrity_report() {
    let fixture = Fixture::new();
    let rules = fixture.area.path().join("rules.toml");
    fs::write(
        &rules,
        "schema_version = 1\n\n[[files]]\npath = \"Demo.exe\"\nmin_size_bytes = 1\n",
    )
    .unwrap();
    let inventory_before = fs::read(&fixture.inventory_path).unwrap();
    let archive_before = fs::read(&fixture.archive_path).unwrap();

    let report = verify_with_options(
        &fixture.inventory_path,
        VerificationOptions::default().with_expected_layout(&rules),
    )
    .unwrap();

    assert_eq!(report.integrity.payload_count, 1);
    assert_eq!(
        report.integrity.archive_size_bytes,
        archive_before.len() as u64
    );
    assert_eq!(report.layout.unwrap().files_checked, 1);
    assert_eq!(fs::read(&fixture.inventory_path).unwrap(), inventory_before);
    assert_eq!(fs::read(&fixture.archive_path).unwrap(), archive_before);
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn combined_fixture(target: &str, schema_version: u64) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let area = tempfile::tempdir().unwrap();
    let inventory_path = area.path().join("inventory.json");
    let archive_path = area.path().join("candidate.zip");
    let payload = [
        ("bin/App.exe", b"not a PE image".as_slice()),
        ("bin/resources/marker.dat", b"runtime".as_slice()),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in payload {
        let mode = if schema_version == 2 && path == "bin/App.exe" {
            0o755
        } else {
            0o644
        };
        zip.start_file(
            path,
            SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .unix_permissions(mode),
        )
        .unwrap();
        zip.write_all(bytes).unwrap();
    }
    let mut archive_bytes = zip.finish().unwrap().into_inner();
    if schema_version == 2 {
        let mut central = archive_bytes
            .windows(4)
            .position(|bytes| bytes == b"PK\x01\x02")
            .unwrap();
        for (path, _) in payload {
            let name_len = usize::from(u16::from_le_bytes(
                archive_bytes[central + 28..central + 30]
                    .try_into()
                    .unwrap(),
            ));
            let extra_len = usize::from(u16::from_le_bytes(
                archive_bytes[central + 30..central + 32]
                    .try_into()
                    .unwrap(),
            ));
            let comment_len = usize::from(u16::from_le_bytes(
                archive_bytes[central + 32..central + 34]
                    .try_into()
                    .unwrap(),
            ));
            archive_bytes[central + 5] = 3;
            let mode = if path == "bin/App.exe" {
                0o100755_u16
            } else {
                0o100644_u16
            };
            archive_bytes[central + 40..central + 42].copy_from_slice(&mode.to_le_bytes());
            central += 46 + name_len + extra_len + comment_len;
        }
    }
    fs::write(&archive_path, &archive_bytes).unwrap();
    let inventory = serde_json::json!({
        "schema_version": schema_version,
        "application": { "name": "Demo", "version": "1.2.3" },
        "target": target,
        "artifact": {
            "kind": "zip",
            "filename": "candidate.zip",
            "size_bytes": archive_bytes.len(),
            "sha256": digest(&archive_bytes),
            "signed": false,
        },
        "executable": "bin/App.exe",
        "payload": payload.iter().map(|(path, bytes)| serde_json::json!({
            "path": path,
            "size_bytes": bytes.len(),
            "sha256": digest(bytes),
        })).collect::<Vec<_>>(),
        "producer": { "name": "bown", "version": "0.0.1" },
    });
    fs::write(
        &inventory_path,
        serde_json::to_vec_pretty(&inventory).unwrap(),
    )
    .unwrap();
    let rules_path = area.path().join("rules.toml");
    fs::write(
        &rules_path,
        "schema_version = 1\n\n[[files]]\npath = \"resources/marker.dat\"\nmin_size_bytes = 7\n",
    )
    .unwrap();
    (area, inventory_path, rules_path)
}

fn sign_fixture(inventory: &Path, area: &Path) -> (PathBuf, PathBuf) {
    const PRINCIPAL: &str = "release@example.org";
    let keys = tempfile::tempdir().unwrap();
    let key = keys.path().join("key");
    let keygen = Command::new("ssh-keygen")
        .current_dir(keys.path())
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "fixture", "-f"])
        .arg(&key)
        .output()
        .expect("OpenSSH ssh-keygen is required for publisher interoperability");
    assert!(keygen.status.success(), "{keygen:?}");
    let signed = Command::new("ssh-keygen")
        .current_dir(keys.path())
        .args(["-q", "-Y", "sign", "-f"])
        .arg(&key)
        .args(["-n", "bown-inventory", "-O", "hashalg=sha512"])
        .arg(inventory)
        .output()
        .expect("OpenSSH ssh-keygen is required for publisher interoperability");
    assert!(signed.status.success(), "{signed:?}");
    let signature = area.join("inventory.sig");
    fs::rename(inventory.with_file_name("inventory.json.sig"), &signature).unwrap();
    let policy = area.join("allow");
    fs::write(
        &policy,
        format!(
            "{PRINCIPAL} {}",
            fs::read_to_string(keys.path().join("key.pub")).unwrap()
        ),
    )
    .unwrap();
    drop(keys);
    (signature, policy)
}

#[test]
fn public_options_apply_publisher_layout_and_import_checks_without_cli_features() {
    for (target, schema_version, expected_imports) in [
        ("x86_64-pc-windows-msvc", 1, ImportReport::Incomplete),
        ("x86_64-unknown-linux-gnu", 2, ImportReport::Unavailable),
    ] {
        let (area, inventory, rules) = combined_fixture(target, schema_version);
        let (signature, allowed_signers) = sign_fixture(&inventory, area.path());
        let inputs = [
            fs::read(&inventory).unwrap(),
            fs::read(inventory.with_file_name("candidate.zip")).unwrap(),
            fs::read(&rules).unwrap(),
            fs::read(&signature).unwrap(),
            fs::read(&allowed_signers).unwrap(),
        ];

        let report = verify_with_options(
            &inventory,
            VerificationOptions::default()
                .with_publisher(PublisherPolicy {
                    signature: &signature,
                    allowed_signers: &allowed_signers,
                    principal: "release@example.org",
                    revoked_keys: None,
                })
                .with_expected_layout(&rules)
                .with_imports(),
        )
        .unwrap();

        assert_eq!(report.publisher.unwrap().principal, "release@example.org");
        assert_eq!(report.layout.unwrap().files_checked, 1);
        assert!(matches!(
            (report.imports.unwrap(), expected_imports),
            (ImportReport::Incomplete, ImportReport::Incomplete)
                | (ImportReport::Unavailable, ImportReport::Unavailable)
        ));
        assert_eq!(fs::read(&inventory).unwrap(), inputs[0]);
        assert_eq!(
            fs::read(inventory.with_file_name("candidate.zip")).unwrap(),
            inputs[1]
        );
        assert_eq!(fs::read(&rules).unwrap(), inputs[2]);
        assert_eq!(fs::read(&signature).unwrap(), inputs[3]);
        assert_eq!(fs::read(&allowed_signers).unwrap(), inputs[4]);
        assert_eq!(fs::read_dir(area.path()).unwrap().count(), 5);
    }
}

#[derive(Debug, Default)]
struct Reads {
    initial_eof: bool,
    payload_revisited: bool,
    restarted: bool,
    final_bytes: u64,
}

impl Reads {
    fn restarting(&self, offset: u64) -> bool {
        self.payload_revisited && !self.restarted && offset == 0
    }

    fn record(&mut self, offset: u64, requested: usize, read: usize, archive_size: u64) {
        if requested == 0 {
            return;
        }
        if self.restarting(offset) {
            self.restarted = true;
        }
        if self.restarted {
            self.final_bytes += read as u64;
        } else if self.initial_eof && covers_interior(offset, read) {
            self.payload_revisited = true;
        }
        if read == 0 && offset == archive_size {
            self.initial_eof = true;
        }
    }
}

fn covers_interior(offset: u64, count: usize) -> bool {
    offset <= INTERIOR && offset + count as u64 > INTERIOR
}

// Restoring the cursor could mask the original stream error.
struct StandardReader<'a, R>(&'a RefCell<R>);

impl<R: Read + Seek> ReaderAt for StandardReader<'_, R> {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        let mut stream = self.0.borrow_mut();
        stream.seek(SeekFrom::Start(offset))?;
        stream.read(buffer)
    }
}

#[derive(Debug, Clone, Copy)]
enum Fault {
    PayloadInterrupted,
    HeaderRead,
    HeaderSeek,
    FinalRead,
    FinalMutation,
    FinalGrowth,
}

struct FaultingStream {
    bytes: Cursor<Vec<u8>>,
    original_size: u64,
    reads: Reads,
    fault: Fault,
    fired: bool,
}

impl FaultingStream {
    fn new(bytes: Vec<u8>, fault: Fault) -> Self {
        Self {
            original_size: bytes.len() as u64,
            bytes: Cursor::new(bytes),
            reads: Reads::default(),
            fault,
            fired: false,
        }
    }
}

impl Read for FaultingStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let offset = self.bytes.position();
        let capacity = buffer.len().min(4093);
        if matches!(self.fault, Fault::HeaderRead) && self.reads.initial_eof && offset < 30 {
            self.fired = true;
            return Err(io::Error::from_raw_os_error(1117));
        }
        if matches!(self.fault, Fault::PayloadInterrupted)
            && !self.fired
            && self.reads.initial_eof
            && covers_interior(offset, capacity)
        {
            self.fired = true;
            return Err(io::ErrorKind::Interrupted.into());
        }
        if self.reads.restarting(offset) && !self.fired {
            match self.fault {
                Fault::FinalMutation => {
                    self.bytes.get_mut()[INTERIOR as usize] ^= 1;
                    self.fired = true;
                }
                Fault::FinalGrowth => {
                    self.bytes.get_mut().push(b'x');
                    self.fired = true;
                }
                _ => {}
            }
        }
        if matches!(self.fault, Fault::FinalRead) && self.reads.final_bytes >= 32 * 1024 {
            self.fired = true;
            return Err(io::Error::from_raw_os_error(1117));
        }
        let count = self.bytes.read(&mut buffer[..capacity])?;
        self.reads
            .record(offset, buffer.len(), count, self.original_size);
        Ok(count)
    }
}

impl Seek for FaultingStream {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        if matches!(self.fault, Fault::HeaderSeek)
            && self.reads.initial_eof
            && matches!(position, SeekFrom::Start(offset) if offset < 30)
        {
            self.fired = true;
            return Err(io::Error::from_raw_os_error(25));
        }
        self.bytes.seek(position)
    }
}

fn verify_stream(
    fixture: &Fixture,
    stream: &RefCell<FaultingStream>,
) -> anyhow::Result<IntegrityReport> {
    let owner = ReadOnlyArchive::open(&fixture.inventory_path, None).unwrap();
    ReadOnlyArchive {
        publisher: owner.publisher,
        inventory: owner.inventory,
        _inventory_file: owner._inventory_file,
        reader: StandardReader(stream),
    }
    .verify(VerificationOptions::default())
    .map(|report| report.integrity)
}

fn assert_io_cause(error: &anyhow::Error, code: i32) {
    let cause = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<io::Error>())
        .expect("original typed I/O cause");
    assert_eq!(cause.raw_os_error(), Some(code), "{error:#}");
}

#[test]
fn complete_owner_retries_interrupted_payload_and_streams_short_reads() {
    let fixture = Fixture::new();
    let stream = RefCell::new(FaultingStream::new(
        fixture.archive_bytes.clone(),
        Fault::PayloadInterrupted,
    ));

    let report = verify_stream(&fixture, &stream).unwrap();

    assert_eq!(report.archive_filename, "candidate.zip");
    assert_eq!(
        report.archive_size_bytes,
        fixture.archive_bytes.len() as u64
    );
    assert_eq!(report.payload_count, 1);
    let stream = stream.borrow();
    assert!(stream.fired, "payload interruption must be reached");
    assert!(stream.reads.initial_eof && stream.reads.payload_revisited && stream.reads.restarted);
    assert_eq!(stream.reads.final_bytes, fixture.archive_bytes.len() as u64);
    fixture.assert_preserved();
}

#[test]
fn complete_owner_preserves_typed_inspection_read_and_seek_failures() {
    for (fault, code) in [(Fault::HeaderRead, 1117), (Fault::HeaderSeek, 25)] {
        let fixture = Fixture::new();
        let stream = RefCell::new(FaultingStream::new(fixture.archive_bytes.clone(), fault));

        let error = verify_stream(&fixture, &stream).unwrap_err();

        assert!(format!("{error:#}").contains("invalid ZIP local header for \"Demo.exe\""));
        assert!(error.chain().any(|cause| cause.is::<rawzip::Error>()));
        assert_io_cause(&error, code);
        let stream = stream.borrow();
        assert!(stream.fired && stream.reads.initial_eof, "{fault:?}");
        assert!(!stream.reads.restarted, "inspection cannot yield a report");
        fixture.assert_preserved();
    }
}

#[test]
fn complete_owner_rejects_final_hash_failures_and_changed_bytes() {
    for fault in [Fault::FinalRead, Fault::FinalMutation, Fault::FinalGrowth] {
        let fixture = Fixture::new();
        let stream = RefCell::new(FaultingStream::new(fixture.archive_bytes.clone(), fault));

        let error = verify_stream(&fixture, &stream).unwrap_err();

        if matches!(fault, Fault::FinalRead) {
            assert!(format!("{error:#}").contains("after ZIP inspection"));
            assert_io_cause(&error, 1117);
        } else {
            assert!(
                error
                    .to_string()
                    .contains("archive changed during verification")
            );
        }
        let stream = stream.borrow();
        assert!(stream.fired, "{fault:?} must be reached");
        assert!(
            stream.reads.initial_eof && stream.reads.payload_revisited && stream.reads.restarted
        );
        assert!(
            stream.reads.final_bytes > 0,
            "final hash must make progress"
        );
        if matches!(fault, Fault::FinalGrowth) {
            assert_eq!(
                stream.reads.final_bytes,
                fixture.archive_bytes.len() as u64 + 1
            );
        }
        fixture.assert_preserved();
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs::OpenOptions;

    #[derive(Debug, Default)]
    struct Protection {
        reads: Reads,
        checked_start: bool,
        checked_payload_reread: bool,
        checked_restart: bool,
    }

    struct ObservedFile<'a> {
        inner: FileReader,
        fixture: &'a Fixture,
        protection: &'a RefCell<Protection>,
    }

    impl ReaderAt for ObservedFile<'_> {
        fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
            if buffer.is_empty() {
                return self.inner.read_at(buffer, offset);
            }
            let mut protection = self.protection.borrow_mut();
            if !protection.checked_start && offset == 0 {
                assert_protected(self.fixture);
                protection.checked_start = true;
            }
            if !protection.checked_payload_reread
                && protection.reads.initial_eof
                && covers_interior(offset, buffer.len())
            {
                assert_protected(self.fixture);
                protection.checked_payload_reread = true;
            }
            if protection.reads.restarting(offset) {
                assert_protected(self.fixture);
                protection.checked_restart = true;
            }
            let count = self.inner.read_at(buffer, offset)?;
            protection.reads.record(
                offset,
                buffer.len(),
                count,
                self.fixture.archive_bytes.len() as u64,
            );
            Ok(count)
        }
    }

    fn assert_protected(fixture: &Fixture) {
        for path in [&fixture.archive_path, &fixture.inventory_path] {
            assert_eq!(
                OpenOptions::new()
                    .write(true)
                    .open(path)
                    .unwrap_err()
                    .raw_os_error(),
                Some(32),
                "write sharing must be denied for {path:?}",
            );
            assert_eq!(fs::remove_file(path).unwrap_err().raw_os_error(), Some(32));
            assert_eq!(
                fs::rename(path, path.with_extension("moved"))
                    .unwrap_err()
                    .raw_os_error(),
                Some(32),
            );
        }
    }

    fn verify_observed(fixture: &Fixture) -> (anyhow::Result<IntegrityReport>, Protection) {
        let protection = RefCell::new(Protection::default());
        let owner = ReadOnlyArchive::open(&fixture.inventory_path, None).unwrap();
        let result = ReadOnlyArchive {
            publisher: owner.publisher,
            inventory: owner.inventory,
            _inventory_file: owner._inventory_file,
            reader: ObservedFile {
                inner: owner.reader,
                fixture,
                protection: &protection,
            },
        }
        .verify(VerificationOptions::default())
        .map(|report| report.integrity);
        (result, protection.into_inner())
    }

    fn assert_released(fixture: &Fixture) {
        fixture.assert_preserved();
        for path in [&fixture.archive_path, &fixture.inventory_path] {
            drop(OpenOptions::new().write(true).open(path).unwrap());
            let moved = path.with_extension("moved");
            fs::rename(path, &moved).unwrap();
            fs::rename(&moved, path).unwrap();
        }
        fixture.assert_preserved();
        for path in [&fixture.archive_path, &fixture.inventory_path] {
            fs::remove_file(path).unwrap();
        }
        assert_eq!(fs::read_dir(fixture.area.path()).unwrap().count(), 0);
    }

    #[test]
    fn complete_owner_holds_protected_inputs_until_success() {
        let fixture = Fixture::new();

        let (result, protection) = verify_observed(&fixture);

        let report = result.unwrap();
        assert_eq!(
            report.archive_size_bytes,
            fixture.archive_bytes.len() as u64
        );
        assert!(protection.checked_start);
        assert!(protection.checked_payload_reread);
        assert!(protection.checked_restart);
        assert_eq!(
            protection.reads.final_bytes,
            fixture.archive_bytes.len() as u64
        );
        assert_released(&fixture);
        eprintln!(
            "Windows success: both files denied write/delete/rename at {protection:?}; both released unchanged"
        );
    }

    #[test]
    fn complete_owner_releases_protected_inputs_after_payload_sha_failure() {
        let mut fixture = Fixture::new();
        let mut inventory: serde_json::Value =
            serde_json::from_slice(&fixture.inventory_bytes).unwrap();
        inventory["payload"][0]["sha256"] = serde_json::json!("0".repeat(64));
        fixture.inventory_bytes = serde_json::to_vec_pretty(&inventory).unwrap();
        fs::write(&fixture.inventory_path, &fixture.inventory_bytes).unwrap();

        let (result, protection) = verify_observed(&fixture);

        let error = result.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("ZIP payload SHA-256 does not match its inventory")
        );
        assert!(protection.checked_start);
        assert!(protection.checked_payload_reread);
        assert!(!protection.checked_restart);
        assert_released(&fixture);
        eprintln!(
            "Windows payload SHA failure: both files denied write/delete/rename at {protection:?}; both released unchanged"
        );
    }
}

#[cfg(unix)]
#[test]
fn fifo_without_a_writer_cannot_stall_verification() {
    use std::time::{Duration, Instant};
    const PROBE: &str = "BOWN_TEST_FIFO_INPUT";
    // A test filter matching nothing also exits 0.
    const REJECTED: i32 = 42;
    if let Some(path) = std::env::var_os(PROBE) {
        let error = crate::verify(Path::new(&path)).unwrap_err();
        assert!(format!("{error:#}").contains("not a regular file"));
        std::process::exit(REJECTED);
    }

    for name in ["candidate.zip", "inventory.json"] {
        let fixture = Fixture::new();
        let fifo = fixture.area.path().join(name);
        fs::remove_file(&fifo).unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "verify::tests::fifo_without_a_writer_cannot_stall_verification",
            ])
            .env(PROBE, &fixture.inventory_path)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert_eq!(status.code(), Some(REJECTED), "FIFO: {fifo:?}");
                break;
            }
            if Instant::now() > deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("verification blocked opening {fifo:?}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(unix)]
#[test]
fn verification_uses_the_open_archive_even_if_the_path_is_replaced() {
    let fixture = Fixture::new();
    let owner = ReadOnlyArchive::open(&fixture.inventory_path, None).unwrap();
    fs::remove_file(&fixture.archive_path).unwrap();
    fs::write(&fixture.archive_path, b"replacement").unwrap();
    assert_eq!(
        owner
            .verify(VerificationOptions::default())
            .unwrap()
            .integrity
            .payload_count,
        1
    );
    assert!(verify(&fixture.inventory_path).is_err());
    assert_eq!(fs::read(fixture.archive_path).unwrap(), b"replacement");
}
