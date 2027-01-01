#[cfg(test)]
mod tests;

use anyhow::{Context, ensure};
use std::io::{Read, Seek, SeekFrom};

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

pub(crate) fn validate_x64_elf(mut file: impl Read + Seek, file_size: u64) -> anyhow::Result<()> {
    ensure!(file_size >= 64, "ELF header is truncated");
    file.seek(SeekFrom::Start(0))?;
    let mut h = [0; 64];
    file.read_exact(&mut h)?;
    ensure!(
        &h[..7] == b"\x7fELF\x02\x01\x01" && matches!(h[7], 0 | 3) && u32_at(&h, 20) == 1,
        "expected a little-endian Linux ELF64 executable"
    );
    let kind = u16_at(&h, 16);
    ensure!(
        matches!(kind, 2 | 3) && u16_at(&h, 18) == 62,
        "ELF input must be an x86-64 executable"
    );
    ensure!(
        u16_at(&h, 52) == 64 && u16_at(&h, 54) == 56,
        "invalid ELF header sizes"
    );
    let entry = u64_at(&h, 24);
    ensure!(entry != 0, "ELF entry point is zero");
    let offset = u64_at(&h, 32);
    let count = u16_at(&h, 56);
    let bytes = u64::from(count) * 56;
    ensure!(
        offset >= 64 && (1..=65536).contains(&bytes),
        "invalid ELF program table"
    );
    check_range(offset, bytes, file_size)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut loads = Vec::<Region>::new();
    let mut executable = None;
    let mut interpreter = None;
    let mut dynamic = None;
    for _ in 0..count {
        let mut p = [0; 56];
        file.read_exact(&mut p)?;
        let tag = u32_at(&p, 0);
        if tag == 0 {
            continue;
        }
        let data = Region {
            offset: u64_at(&p, 8),
            address: u64_at(&p, 16),
            size: u64_at(&p, 32),
        };
        let memory = u64_at(&p, 40);
        let alignment = u64_at(&p, 48);
        check_range(data.offset, data.size, file_size)?;
        ensure!(
            data.size <= memory && data.address.checked_add(memory).is_some(),
            "invalid ELF segment size"
        );
        ensure!(
            alignment == 0 || alignment.is_power_of_two(),
            "invalid ELF segment alignment"
        );
        match tag {
            1 => {
                // PT_LOAD
                ensure!(
                    alignment <= 1 || data.address % alignment == data.offset % alignment,
                    "misaligned ELF load segment"
                );
                ensure!(
                    loads.last().is_none_or(|s| s.address <= data.address),
                    "ELF load segments are out of order"
                );
                if u32_at(&p, 4) & 1 != 0 && data.contains(entry) {
                    executable = Some(data);
                }
                loads.push(data);
            }
            2 => ensure!(
                dynamic.replace(data).is_none(),
                "multiple ELF dynamic tables"
            ),
            3 => ensure!(
                interpreter.replace(data).is_none(),
                "multiple ELF interpreters"
            ),
            _ => {}
        }
    }
    if let Some(region) = interpreter {
        ensure!(
            (2..=4096).contains(&region.size),
            "invalid ELF interpreter length"
        );
        let mut buf = [0; 4096];
        let path = &mut buf[..region.size as usize];
        file.seek(SeekFrom::Start(region.offset))?;
        file.read_exact(path)?;
        ensure!(
            path.last() == Some(&0) && !path[..path.len() - 1].contains(&0),
            "invalid ELF interpreter path"
        );
    }
    // ET_DYN also covers shared libraries. Requiring DF_1_PIE excludes older unmarked binaries.
    if kind == 3 {
        let table = dynamic.context("ELF PIE has no dynamic table")?;
        ensure!(
            loads.iter().any(|load| load.maps(table)),
            "ELF dynamic table is outside loaded file data"
        );
        check_pie(&mut file, table)?;
    }
    let executable = executable.context("ELF entry point is outside executable file data")?;
    check_sections(file, file_size, &h, entry, executable)
}

fn check_range(offset: u64, size: u64, limit: u64) -> anyhow::Result<()> {
    ensure!(
        offset.checked_add(size).is_some_and(|end| end <= limit),
        "ELF range exceeds file size"
    );
    Ok(())
}

#[derive(Clone, Copy)]
struct Region {
    offset: u64,
    address: u64,
    size: u64,
}

impl Region {
    fn maps(self, other: Region) -> bool {
        let Some(delta) = other.address.checked_sub(self.address) else {
            return false;
        };
        self.offset.checked_add(delta) == Some(other.offset)
            && delta
                .checked_add(other.size)
                .is_some_and(|end| end <= self.size)
    }

    fn contains(self, address: u64) -> bool {
        address
            .checked_sub(self.address)
            .is_some_and(|delta| delta < self.size)
    }
}

fn check_pie(mut file: impl Read + Seek, table: Region) -> anyhow::Result<()> {
    const DT_FLAGS_1: u64 = 0x6fff_fffb;
    const DF_1_PIE: u64 = 0x0800_0000;
    ensure!(
        (16..=65536).contains(&table.size) && table.size.is_multiple_of(16),
        "invalid ELF dynamic table length"
    );
    file.seek(SeekFrom::Start(table.offset))?;
    let mut marked = false;
    for _ in 0..table.size / 16 {
        let mut record = [0; 16];
        file.read_exact(&mut record)?;
        match u64_at(&record, 0) {
            0 => {
                ensure!(marked, "ELF shared object lacks the PIE marker");
                return Ok(());
            }
            DT_FLAGS_1 => marked = u64_at(&record, 8) & DF_1_PIE != 0,
            _ => {}
        }
    }
    anyhow::bail!("ELF dynamic table has no terminator")
}

fn check_sections(
    mut file: impl Read + Seek,
    file_size: u64,
    h: &[u8; 64],
    entry: u64,
    load: Region,
) -> anyhow::Result<()> {
    let offset = u64_at(h, 40);
    let count = u16_at(h, 60);
    let names = u16_at(h, 62);
    if offset == 0 {
        ensure!(count == 0 && names == 0, "ELF section table is missing");
        return Ok(());
    }
    ensure!(
        offset >= 64 && u16_at(h, 58) == 64 && (1..0xff00).contains(&count) && names < count,
        "invalid or extended ELF section numbering"
    );
    check_range(offset, u64::from(count) * 64, file_size)?;
    file.seek(SeekFrom::Start(offset))?;
    // The string table may follow the sections that reference it.
    let mut largest_name = 0;
    let mut names_size = 0;
    let mut found = false;
    for index in 0..count {
        let mut s = [0; 64];
        file.read_exact(&mut s)?;
        let kind = u32_at(&s, 4);
        let flags = u64_at(&s, 8);
        let data = Region {
            address: u64_at(&s, 16),
            offset: u64_at(&s, 24),
            size: u64_at(&s, 32),
        };
        let alignment = u64_at(&s, 48);
        if index == 0 {
            ensure!(
                s == [0; 64],
                "invalid ELF null section or extended numbering"
            );
            continue;
        }
        largest_name = largest_name.max(u32_at(&s, 0));
        if names == index {
            ensure!(kind == 3, "ELF section name table is not a string table");
            names_size = data.size;
        }
        ensure!(
            u32_at(&s, 40) < u32::from(count),
            "invalid ELF linked section index"
        );
        // For relocations and SHF_INFO_LINK, sh_info is also a section index.
        if matches!(kind, 4 | 9) || flags & 0x40 != 0 {
            ensure!(
                u32_at(&s, 44) < u32::from(count),
                "invalid ELF target section index"
            );
        }
        ensure!(
            alignment <= 1
                || (alignment.is_power_of_two() && data.address.is_multiple_of(alignment)),
            "invalid ELF section alignment"
        );
        ensure!(
            data.address.checked_add(data.size).is_some(),
            "ELF section address overflow"
        );
        if matches!(kind, 0 | 8) {
            continue;
        } // SHT_NULL, SHT_NOBITS
        check_range(data.offset, data.size, file_size)?;
        if flags & 6 == 6 && data.contains(entry) && load.maps(data) {
            found = true;
        }
    }
    ensure!(
        largest_name == 0 || u64::from(largest_name) < names_size,
        "invalid ELF section name index"
    );
    ensure!(found, "ELF entry point lacks a matching executable section");
    Ok(())
}
