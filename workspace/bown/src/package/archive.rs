use crate::contract::Payload;
use crate::stream::copy_measured;
use anyhow::{Context, ensure};
use std::io::{self, Read, Seek, SeekFrom, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

pub(super) struct CandidateArchive<W: Write + Seek> {
    archive: ZipWriter<ArchiveOutput<W>>,
}

// A failed ZIP backpatch may leave the writer before its payload. zip's Drop retries
// finalization and otherwise can panic calculating that payload's length. Once a
// real output operation fails, prevent retries from using its now-unknown position.
// The first error is returned intact; the underlying resource is still dropped.
struct ArchiveOutput<W> {
    inner: W,
    failed: bool,
}

impl<W> ArchiveOutput<W> {
    fn available(&self) -> io::Result<()> {
        if self.failed {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "archive output is unusable after an earlier I/O failure",
            ));
        }
        Ok(())
    }

    fn record<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        if let Err(error) = &result {
            self.failed |= error.kind() != io::ErrorKind::Interrupted;
        }
        result
    }
}

impl<W: Write> Write for ArchiveOutput<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.available()?;
        let result = self.inner.write(bytes).and_then(|count| {
            if count == 0 && !bytes.is_empty() {
                return Err(io::Error::from(io::ErrorKind::WriteZero));
            }
            Ok(count)
        });
        self.record(result)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.available()?;
        let result = self.inner.flush();
        self.record(result)
    }
}

impl<W: Seek> Seek for ArchiveOutput<W> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.available()?;
        let result = loop {
            match self.inner.seek(position) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => break result,
            }
        };
        self.record(result)
    }
}

impl<W: Write + Seek> CandidateArchive<W> {
    pub(super) fn new(output: W) -> Self {
        Self {
            archive: ZipWriter::new(ArchiveOutput {
                inner: output,
                failed: false,
            }),
        }
    }

    pub(super) fn add(&mut self, input: impl Read, expected: &Payload) -> anyhow::Result<()> {
        let timestamp = DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0)
            .map_err(|error| anyhow::anyhow!("cannot construct fixed ZIP timestamp: {error}"))?;
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .last_modified_time(timestamp)
            .unix_permissions(0o644);
        self.archive.start_file(expected.path().as_str(), options)?;
        let measured = copy_measured(input, &mut self.archive, expected.size_bytes())
            .with_context(|| {
                format!("cannot archive staged input {:?}", expected.path().as_str())
            })?;
        ensure!(
            measured.size_bytes == expected.size_bytes() && measured.sha256 == expected.sha256(),
            "staged input bytes changed before archiving"
        );
        Ok(())
    }

    pub(super) fn finish(self) -> anyhow::Result<W> {
        Ok(self.archive.finish()?.inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{self, Cursor, SeekFrom};
    use std::rc::Rc;

    fn expected() -> Payload {
        Payload::record(
            crate::contract::ArchivePath::parse("asset.dat").unwrap(),
            crate::stream::Measurement {
                size_bytes: 3,
                sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            },
        )
        .unwrap()
    }

    #[test]
    fn assembly_rechecks_staged_digest_truncation_and_growth_with_a_bound() {
        for changed in [&b"ab"[..], &b"axc"[..], &b"abcd unread tail"[..]] {
            let mut archive = CandidateArchive::new(Cursor::new(Vec::new()));
            let mut input = Cursor::new(changed);
            let error = archive.add(&mut input, &expected()).unwrap_err();
            assert!(format!("{error:#}").contains("staged input"));
            assert!(input.position() <= 4);
        }
    }

    struct InterruptedShortInput {
        input: Cursor<&'static [u8]>,
        interrupted: bool,
        fail_after_prefix: bool,
    }

    impl Read for InterruptedShortInput {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            if self.fail_after_prefix && self.input.position() >= 1 {
                return Err(io::Error::from_raw_os_error(1117));
            }
            self.input.read(&mut buffer[..1])
        }
    }

    #[test]
    fn assembly_streams_short_interrupted_reads_and_preserves_read_failure() {
        let mut archive = CandidateArchive::new(Cursor::new(Vec::new()));
        archive
            .add(
                InterruptedShortInput {
                    input: Cursor::new(b"abc"),
                    interrupted: false,
                    fail_after_prefix: false,
                },
                &expected(),
            )
            .unwrap();
        let bytes = archive.finish().unwrap().into_inner();
        let mut parsed = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut entry = parsed.by_index(0).unwrap();
        assert_eq!(entry.name(), "asset.dat");
        assert_eq!(entry.compression(), CompressionMethod::Stored);
        assert_eq!(entry.unix_mode(), Some(0o100644));
        let timestamp = entry.last_modified().unwrap();
        assert_eq!(
            (
                timestamp.year(),
                timestamp.month(),
                timestamp.day(),
                timestamp.hour(),
                timestamp.minute(),
                timestamp.second()
            ),
            (1980, 1, 1, 0, 0, 0)
        );
        let mut payload = Vec::new();
        entry.read_to_end(&mut payload).unwrap();
        assert_eq!(payload, b"abc");

        let mut archive = CandidateArchive::new(Cursor::new(Vec::new()));
        let error = archive
            .add(
                InterruptedShortInput {
                    input: Cursor::new(b"abc"),
                    interrupted: false,
                    fail_after_prefix: true,
                },
                &expected(),
            )
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().raw_os_error(),
            Some(1117)
        );
    }

    struct FallibleOutput {
        bytes: Cursor<Vec<u8>>,
        fail_write: Rc<Cell<bool>>,
        fail_seek: Rc<Cell<bool>>,
    }

    impl Write for FallibleOutput {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.fail_write.replace(false) {
                return Err(io::Error::from_raw_os_error(112));
            }
            self.bytes.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.bytes.flush()
        }
    }

    impl Seek for FallibleOutput {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            if self.fail_seek.replace(false) {
                return Err(io::Error::from_raw_os_error(25));
            }
            self.bytes.seek(position)
        }
    }

    fn assert_io_cause(error: anyhow::Error, code: i32) {
        let cause = error
            .chain()
            .find_map(|cause| cause.downcast_ref::<io::Error>())
            .expect("typed content IO cause");
        assert_eq!(cause.raw_os_error(), Some(code));
    }

    #[test]
    fn assembly_preserves_write_and_seek_failures_including_zip_finalization() {
        for code in [112, 25] {
            for at_finish in [false, true] {
                let fail_write = Rc::new(Cell::new(false));
                let fail_seek = Rc::new(Cell::new(false));
                let output = FallibleOutput {
                    bytes: Cursor::new(Vec::new()),
                    fail_write: fail_write.clone(),
                    fail_seek: fail_seek.clone(),
                };
                let mut archive = CandidateArchive::new(output);
                if at_finish {
                    archive.add(&b"abc"[..], &expected()).unwrap();
                }
                if code == 112 {
                    fail_write.set(true);
                } else {
                    fail_seek.set(true);
                }
                let error = if at_finish {
                    archive.finish().err().expect("failed finalization")
                } else {
                    archive.add(&b"abc"[..], &expected()).unwrap_err()
                };
                assert_io_cause(error, code);
            }
        }
    }
}
