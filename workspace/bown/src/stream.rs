use crate::contract::MAX_PAYLOAD_FILE_BYTES;
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom, Write};

/// Start with an empty buffer. Read and UTF-8 errors take precedence over the size limit.
pub(crate) fn read_document<R: Read, T>(
    reader: R,
    limit: u64,
    mut buffer: T,
    read: fn(&mut std::io::Take<R>, &mut T) -> std::io::Result<usize>,
) -> std::io::Result<Option<T>> {
    let count = read(&mut reader.take(limit.saturating_add(1)), &mut buffer)?;
    Ok((count as u64 <= limit).then_some(buffer))
}

#[derive(Debug)]
pub(crate) struct Measurement {
    pub(crate) size_bytes: u64,
    pub(crate) sha256: String,
}

pub(crate) fn capture_payload(
    reader: impl Read,
    writer: impl Write,
    metadata_size: u64,
    remaining: u64,
) -> anyhow::Result<Measurement> {
    ensure!(
        metadata_size <= MAX_PAYLOAD_FILE_BYTES,
        "declared file exceeds the 2 GiB package input limit"
    );
    ensure!(
        metadata_size <= remaining,
        "release input exceeds the 4 GiB total payload limit"
    );
    let measured = copy_measured(reader, writer, MAX_PAYLOAD_FILE_BYTES.min(remaining))?;
    ensure!(
        measured.size_bytes == metadata_size,
        "declared file changed while it was being copied"
    );
    Ok(measured)
}

/// Reads at most one byte past the limit to detect excess input.
pub(crate) fn copy_measured(
    mut reader: impl Read,
    mut writer: impl Write,
    limit: u64,
) -> anyhow::Result<Measurement> {
    let mut digest = Sha256::new();
    let mut total = 0_u64;
    // Avoid clearing 64 KiB for each small entry.
    let buffer: &mut [u8] = if limit < 4096 {
        &mut [0; 4096]
    } else {
        &mut [0; 64 * 1024]
    };
    loop {
        let capacity = limit
            .saturating_sub(total)
            .saturating_add(1)
            .min(buffer.len() as u64);
        let count = match reader.read(&mut buffer[..capacity as usize]) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            break;
        }
        total = total
            .checked_add(count as u64)
            .context("stream size overflow")?;
        ensure!(total <= limit, "stream exceeds its supported size bound");
        writer.write_all(&buffer[..count])?;
        digest.update(&buffer[..count]);
    }
    Ok(Measurement {
        size_bytes: total,
        sha256: hex::encode(digest.finalize()),
    })
}

pub(crate) fn hash_reader(mut reader: impl Read + Seek, limit: u64) -> anyhow::Result<Measurement> {
    reader.seek(SeekFrom::Start(0))?;
    copy_measured(reader, std::io::sink(), limit).context("cannot hash bounded release archive")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    #[test]
    fn documents_accept_exact_limits_and_consume_only_one_excess_byte() {
        for limit in [64 * 1024, 1024 * 1024] {
            let mut data = vec![0xff; limit as usize];
            let exact = read_document(&data[..], limit, Vec::new(), Read::read_to_end).unwrap();
            assert!(exact.as_deref() == Some(data.as_slice()));

            data.extend_from_slice(b"xy");
            let mut input = Cursor::new(data);
            let over = read_document(&mut input, limit, Vec::new(), Read::read_to_end).unwrap();
            assert!(over.is_none());
            assert_eq!(input.position(), limit + 1);
        }
    }

    struct InterruptedShortRead {
        bytes: Cursor<&'static [u8]>,
        interrupted: bool,
    }

    impl Read for InterruptedShortRead {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            self.bytes.read(&mut buffer[..1])
        }
    }

    impl Seek for InterruptedShortRead {
        fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
            self.bytes.seek(position)
        }
    }

    #[test]
    fn measures_short_reads_after_an_interruption() {
        let reader = InterruptedShortRead {
            bytes: Cursor::new(b"abc"),
            interrupted: false,
        };
        assert_eq!(
            hash_reader(reader, 3).unwrap().sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn bounded_copy_measures_written_bytes_and_stops_at_the_bound() {
        let mut written = Vec::new();
        let measured = copy_measured(&b"abc"[..], &mut written, 3).unwrap();
        assert_eq!(written, b"abc");
        assert_eq!(measured.size_bytes, 3);
        assert_eq!(
            measured.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        for limit in [3, 4095, 4096, 64 * 1024] {
            let mut source = Cursor::new(vec![b'x'; limit + 2]);
            let mut written = Vec::new();
            let error = copy_measured(&mut source, &mut written, limit as u64).unwrap_err();
            assert!(error.to_string().contains("size bound"));
            assert_eq!(source.position(), limit as u64 + 1);
            assert!(written.len() <= limit);
        }
    }

    #[test]
    fn capture_rejects_changed_lengths_and_checks_metadata_before_reading() {
        for input in [&b"ab"[..], &b"abcd"[..]] {
            let error = capture_payload(input, Vec::new(), 3, 10).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("changed while it was being copied")
            );
        }
        let mut input = Cursor::new(b"never read");
        let error = capture_payload(&mut input, Vec::new(), 4, 3).unwrap_err();
        assert!(error.to_string().contains("4 GiB total"));
        assert_eq!(input.position(), 0);
        let error = capture_payload(&mut input, Vec::new(), MAX_PAYLOAD_FILE_BYTES + 1, u64::MAX)
            .unwrap_err();
        assert!(error.to_string().contains("2 GiB"));
        assert_eq!(input.position(), 0);
    }

    struct FailingRead(Cursor<&'static [u8]>);

    impl Read for FailingRead {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0.position() == self.0.get_ref().len() as u64 {
                return Err(io::Error::from_raw_os_error(1117));
            }
            self.0.read(buffer)
        }
    }

    struct ShortWriter {
        bytes: Vec<u8>,
        interrupted: bool,
        fail_after: Option<usize>,
    }

    impl Write for ShortWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            if self.fail_after == Some(self.bytes.len()) {
                return Err(io::Error::from_raw_os_error(112));
            }
            self.bytes.push(bytes[0]);
            Ok(1)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn capture_preserves_read_and_write_failures_after_actual_progress() {
        let mut written = Vec::new();
        let error =
            capture_payload(FailingRead(Cursor::new(b"ab")), &mut written, 3, 3).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().raw_os_error(),
            Some(1117)
        );
        assert_eq!(written, b"ab");

        let mut writer = ShortWriter {
            bytes: Vec::new(),
            interrupted: false,
            fail_after: Some(1),
        };
        let error = capture_payload(&b"abc"[..], &mut writer, 3, 3).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().raw_os_error(),
            Some(112)
        );
        assert_eq!(writer.bytes, b"a");
    }

    #[test]
    fn capture_retries_interrupted_short_reads_and_writes_and_accepts_exact_bounds() {
        let reader = InterruptedShortRead {
            bytes: Cursor::new(b"abc"),
            interrupted: false,
        };
        let mut writer = ShortWriter {
            bytes: Vec::new(),
            interrupted: false,
            fail_after: None,
        };
        let measured = capture_payload(reader, &mut writer, 3, 3).unwrap();
        assert_eq!(writer.bytes, b"abc");
        assert_eq!(measured.size_bytes, 3);
        assert_eq!(
            measured.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let empty = capture_payload(io::empty(), Vec::new(), 0, 0).unwrap();
        assert_eq!(empty.size_bytes, 0);
        assert_eq!(
            empty.sha256,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert!(capture_payload(&b"a"[..], Vec::new(), 0, 0).is_err());
    }

    struct FailingSeek(Cursor<&'static [u8]>);
    impl Read for FailingSeek {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.0.read(buffer)
        }
    }
    impl Seek for FailingSeek {
        fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
            Err(io::Error::from_raw_os_error(25))
        }
    }

    #[test]
    fn archive_hash_rewinds_bounds_actual_bytes_and_preserves_seek_failure() {
        let mut reader = Cursor::new(b"abc");
        reader.set_position(2);
        let measured = hash_reader(&mut reader, 3).unwrap();
        assert_eq!(measured.size_bytes, 3);
        assert_eq!(
            measured.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut oversized = Cursor::new(b"abc never read");
        assert!(hash_reader(&mut oversized, 2).is_err());
        assert_eq!(oversized.position(), 3);
        let error = hash_reader(FailingSeek(Cursor::new(b"abc")), 3).unwrap_err();
        assert_eq!(
            error.downcast_ref::<io::Error>().unwrap().raw_os_error(),
            Some(25)
        );
    }

    #[test]
    fn content_buffers_never_exceed_64_kib() {
        struct LimitedRead(io::Take<io::Repeat>);
        impl Read for LimitedRead {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                assert!(buffer.len() <= 64 * 1024);
                self.0.read(buffer)
            }
        }
        let size = 128 * 1024 + 5;
        let measured = capture_payload(
            LimitedRead(io::repeat(b'a').take(size)),
            io::sink(),
            size,
            size,
        )
        .unwrap();
        assert_eq!(measured.size_bytes, size);
    }
}
