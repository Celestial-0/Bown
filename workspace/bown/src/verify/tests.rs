use super::*;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::fs;
use std::io::{self, Cursor, Seek, SeekFrom, Write};
use std::path::PathBuf;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

// The marker is beyond this fixture's short local header and more than 1 MiB
// before its end, outside rawzip's default EOCD search space. After the first
// traversal reaches EOF, rereading it requires opening the payload stream.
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

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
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

// Bridge ordinary faulting content streams to rawzip without restoring a
// private cursor and potentially replacing the failure we want to preserve.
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
        // Return short reads without imposing a parser call or chunk schedule.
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
    let owner = ReadOnlyArchive::open(&fixture.inventory_path).unwrap();
    // Keep the acquired inventory and checked facts; substitute only the content
    // reader. The Windows tests below instead forward the acquired FileReader.
    ReadOnlyArchive {
        inventory: owner.inventory,
        _inventory_file: owner._inventory_file,
        reader: StandardReader(stream),
        archive_size: owner.archive_size,
    }
    .verify()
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
        let owner = ReadOnlyArchive::open(&fixture.inventory_path).unwrap();
        let result = ReadOnlyArchive {
            inventory: owner.inventory,
            _inventory_file: owner._inventory_file,
            reader: ObservedFile {
                inner: owner.reader,
                fixture,
                protection: &protection,
            },
            archive_size: owner.archive_size,
        }
        .verify();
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
