//! Bounded inspection of the executable shape shared by initialization and packaging.

use anyhow::{Context, ensure};
use std::io::{Read, Seek, SeekFrom};

pub(crate) fn validate_x64_pe(mut file: impl Read + Seek, file_size: u64) -> anyhow::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    ensure!(
        file_size >= 64,
        "executable is not a valid PE file (missing DOS header)"
    );
    let mut dos = [0_u8; 64];
    file.read_exact(&mut dos)?;
    ensure!(
        &dos[..2] == b"MZ",
        "executable is not a valid PE file (missing MZ signature)"
    );
    let pe_offset = u32::from_le_bytes(dos[0x3c..0x40].try_into().unwrap()) as u64;
    ensure!(
        pe_offset.checked_add(6).is_some_and(|end| end <= file_size),
        "executable is not a valid PE file (PE header offset is out of bounds)"
    );
    file.seek(SeekFrom::Start(pe_offset))?;
    let mut header = [0_u8; 24];
    file.read_exact(&mut header)?;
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
    let section_table_bytes = u64::from(section_count)
        .checked_mul(40)
        .context("PE section table size overflow")?;
    ensure!(
        section_table_start
            .checked_add(section_table_bytes)
            .is_some_and(|end| end <= file_size),
        "executable is not a valid PE file (section table is truncated)"
    );
    let characteristics = u16::from_le_bytes([header[22], header[23]]);
    ensure!(
        characteristics & 0x0002 != 0 && characteristics & 0x2000 == 0,
        "PE input must be an executable image, not a DLL"
    );
    file.seek(SeekFrom::Start(optional_header_start))?;
    let mut magic = [0_u8; 2];
    file.read_exact(&mut magic)?;
    ensure!(
        u16::from_le_bytes(magic) == 0x020b,
        "executable PE optional header is not x86-64 PE32+"
    );
    Ok(())
}
