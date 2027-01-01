use anyhow::{Context, ensure};
use rawzip::ReaderAt;
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;

struct Headers {
    optional: Range<u64>,
    section_table_end: u64,
    sections: u16,
}

pub(crate) fn validate_x64_pe(mut file: impl Read + Seek, file_size: u64) -> anyhow::Result<()> {
    headers(file_size, |offset, bytes| {
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(bytes)?;
        Ok(())
    })
    .map(|_| ())
}

fn headers(
    file_size: u64,
    mut read: impl FnMut(u64, &mut [u8]) -> anyhow::Result<()>,
) -> anyhow::Result<Headers> {
    ensure!(
        file_size >= 64,
        "executable is not a valid PE file (missing DOS header)"
    );
    let mut dos = [0_u8; 64];
    read(0, &mut dos)?;
    ensure!(
        &dos[..2] == b"MZ",
        "executable is not a valid PE file (missing MZ signature)"
    );
    let pe_offset = u32::from_le_bytes(dos[0x3c..0x40].try_into().unwrap()) as u64;
    ensure!(
        pe_offset.checked_add(6).is_some_and(|end| end <= file_size),
        "executable is not a valid PE file (PE header offset is out of bounds)"
    );
    let mut header = [0_u8; 24];
    read(pe_offset, &mut header)?;
    ensure!(
        &header[..4] == b"PE\0\0",
        "executable is not a valid PE file (missing PE signature)"
    );
    let machine = u16::from_le_bytes([header[4], header[5]]);
    ensure!(
        machine == 0x8664,
        "executable PE architecture is not x86-64 (machine 0x{machine:04x})"
    );
    let section_count = u16::from_le_bytes([header[6], header[7]]);
    ensure!(section_count > 0, "executable PE image has no sections");
    let optional_header_size = u16::from_le_bytes([header[20], header[21]]) as u64;
    let optional_header_start = pe_offset + 24;
    ensure!(
        optional_header_size >= 112
            && optional_header_start
                .checked_add(optional_header_size)
                .is_some_and(|end| end <= file_size),
        "executable is not a valid PE file (optional header is truncated or incomplete)"
    );
    let section_table_start = optional_header_start + optional_header_size;
    // The u32 PE offset, u16 header size and u16 section count bound the sum well below u64::MAX.
    let section_table_end = section_table_start + u64::from(section_count) * 40;
    ensure!(
        section_table_end <= file_size,
        "executable is not a valid PE file (section table is truncated)"
    );
    let characteristics = u16::from_le_bytes([header[22], header[23]]);
    ensure!(
        characteristics & 0x0002 != 0 && characteristics & 0x2000 == 0,
        "PE input must be an executable image, not a DLL"
    );
    let mut magic = [0_u8; 2];
    read(optional_header_start, &mut magic)?;
    ensure!(
        u16::from_le_bytes(magic) == 0x020b,
        "executable PE optional header is not x86-64 PE32+"
    );
    Ok(Headers {
        optional: optional_header_start..section_table_start,
        section_table_end,
        sections: section_count,
    })
}

const MAX_SECTIONS: u16 = 96;
const MAX_DESCRIPTORS: u32 = 4096;
const DESCRIPTOR_SIZE: u32 = 20;
const MAX_NAME: usize = 256;

// Bad offsets are format errors. Short reads inside the entry are archive I/O errors.
struct Image<'a, R> {
    reader: &'a R,
    range: Range<u64>,
}

impl<R: ReaderAt> Image<'_, R> {
    fn read(&self, offset: u64, bytes: &mut [u8]) -> anyhow::Result<()> {
        let start = self
            .range
            .start
            .checked_add(offset)
            .context("invalid PE offset")?;
        ensure!(
            start
                .checked_add(bytes.len() as u64)
                .is_some_and(|end| end <= self.range.end),
            "truncated PE data"
        );
        self.reader
            .read_exact_at(bytes, start)
            .context("cannot read archived executable")
    }
}

struct Section {
    virtual_range: Range<u32>,
    raw: Range<u32>,
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn overlaps(a: &Range<u32>, b: &Range<u32>) -> bool {
    !a.is_empty() && !b.is_empty() && a.start < b.end && b.start < a.end
}

// Raw padding and virtual zero fill cannot supply import names.
fn file_span(sections: &[Section], rva: u32) -> anyhow::Result<(u64, u32)> {
    let section = sections
        .iter()
        .find(|s| s.virtual_range.contains(&rva))
        .context("unmapped RVA")?;
    let delta = rva - section.virtual_range.start;
    let offset = section
        .raw
        .start
        .checked_add(delta)
        .context("PE offset overflow")?;
    ensure!(offset < section.raw.end, "RVA in zero fill");
    Ok((
        u64::from(offset),
        (section.raw.end - offset).min(section.virtual_range.end - rva),
    ))
}

/// An absent directory is distinct from a declared but empty descriptor list.
pub(crate) fn imports(
    reader: &impl ReaderAt,
    range: Range<u64>,
) -> anyhow::Result<Option<BTreeMap<String, String>>> {
    let size = range
        .end
        .checked_sub(range.start)
        .context("invalid executable range")?;
    let image = Image { reader, range };
    let header = headers(size, |offset, bytes| image.read(offset, bytes))?;
    ensure!(
        header.optional.start >= 64 + 24 && header.sections <= MAX_SECTIONS,
        "unsupported PE headers"
    );
    let mut optional = [0; 128];
    let optional_size = header.optional.end - header.optional.start;
    let available = optional_size.min(optional.len() as u64) as usize;
    image.read(header.optional.start, &mut optional[..available])?;
    let directories = word(&optional, 108);
    ensure!(
        u64::from(directories) <= (optional_size - 112) / 8,
        "truncated PE directories"
    );
    let headers_size = u64::from(word(&optional, 60));
    ensure!(
        headers_size >= header.section_table_end && headers_size <= size,
        "invalid PE header extent"
    );
    let mut sections: Vec<Section> = Vec::with_capacity(header.sections as usize);
    for index in 0..header.sections {
        let mut bytes = [0; 40];
        image.read(header.optional.end + u64::from(index) * 40, &mut bytes)?;
        let rva = word(&bytes, 12);
        let start = word(&bytes, 20);
        let virtual_range = rva..rva
            .checked_add(word(&bytes, 8))
            .context("PE RVA overflow")?;
        let raw = start
            ..start
                .checked_add(word(&bytes, 16))
                .context("PE raw range overflow")?;
        ensure!(
            raw.is_empty() || (u64::from(start) >= headers_size && u64::from(raw.end) <= size),
            "invalid PE raw range"
        );
        ensure!(
            virtual_range.is_empty() || u64::from(rva) >= headers_size,
            "PE section overlaps headers"
        );
        ensure!(
            !sections
                .iter()
                .any(|other| overlaps(&other.virtual_range, &virtual_range)
                    || overlaps(&other.raw, &raw)),
            "overlapping PE sections"
        );
        sections.push(Section { virtual_range, raw });
    }
    if directories < 2 {
        return Ok(None);
    }
    let rva = word(&optional, 120);
    let length = word(&optional, 124);
    if rva == 0 && length == 0 {
        return Ok(None);
    }
    let (directory, span) = file_span(&sections, rva)?;
    ensure!(
        rva != 0 && length >= DESCRIPTOR_SIZE && length <= span,
        "invalid import directory"
    );
    let mut names = BTreeMap::new();
    for index in 0..(length / DESCRIPTOR_SIZE).min(MAX_DESCRIPTORS) {
        let mut descriptor = [0; DESCRIPTOR_SIZE as usize];
        image.read(
            directory + u64::from(index * DESCRIPTOR_SIZE),
            &mut descriptor,
        )?;
        if descriptor == [0; DESCRIPTOR_SIZE as usize] {
            return Ok(Some(names));
        }
        // The descriptor names the DLL even for ordinal imports. Never follow thunk pointers.
        let (offset, span) = file_span(&sections, word(&descriptor, 12))?;
        let mut bytes = [0; MAX_NAME];
        let bytes = &mut bytes[..MAX_NAME.min(span as usize)];
        image.read(offset, bytes)?;
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .context("unterminated import name")?;
        let name = std::str::from_utf8(&bytes[..end])?;
        ensure!(
            !name.is_empty()
                && !name.ends_with([' ', '.'])
                && name.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b' ' | b'+')
                }),
            "unsupported import name"
        );
        names
            .entry(name.to_ascii_lowercase())
            .or_insert_with(|| name.to_owned());
    }
    anyhow::bail!("import descriptor limit or missing terminator")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rawzip::FileReader;
    use std::io::Write;

    #[test]
    fn entry_extent_is_enforced_before_an_archive_read() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"beforeimageafter").unwrap();
        let reader = FileReader::from(file);
        let image = Image {
            reader: &reader,
            range: 6..11,
        };
        let mut bytes = [0; 5];
        image.read(0, &mut bytes).unwrap();
        assert_eq!(&bytes, b"image");
        for offset in [1, 5, u64::MAX] {
            assert!(image.read(offset, &mut bytes).is_err());
            assert_eq!(&bytes, b"image");
        }
        let failure = imports(&reader, 6..70).unwrap_err();
        assert_eq!(
            failure.downcast_ref::<std::io::Error>().unwrap().kind(),
            std::io::ErrorKind::UnexpectedEof
        );
    }
}
