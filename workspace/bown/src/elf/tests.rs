use super::validate_x64_elf;
use std::io::Cursor;

fn validate(image: &[u8]) -> anyhow::Result<()> {
    validate_x64_elf(Cursor::new(image), image.len() as u64)
}

fn put<const N: usize>(image: &mut [u8], offset: usize, bytes: [u8; N]) {
    image[offset..offset + N].copy_from_slice(&bytes);
}

// Sectionless ET_EXEC, one executable load segment, entry at file offset 256.
fn executable() -> [u8; 512] {
    let mut image = [0; 512];
    put(&mut image, 0, *b"\x7fELF\x02\x01\x01");
    put(&mut image, 16, 2_u16.to_le_bytes());
    put(&mut image, 18, 62_u16.to_le_bytes());
    put(&mut image, 20, 1_u32.to_le_bytes());
    put(&mut image, 24, 0x4100_u64.to_le_bytes());
    put(&mut image, 32, 64_u64.to_le_bytes());
    put(&mut image, 52, 64_u16.to_le_bytes());
    put(&mut image, 54, 56_u16.to_le_bytes());
    put(&mut image, 56, 1_u16.to_le_bytes());
    put(&mut image, 64, 1_u32.to_le_bytes());
    put(&mut image, 68, 5_u32.to_le_bytes());
    put(&mut image, 80, 0x4000_u64.to_le_bytes());
    put(&mut image, 96, 320_u64.to_le_bytes());
    put(&mut image, 104, 512_u64.to_le_bytes());
    put(&mut image, 112, 4096_u64.to_le_bytes());
    image
}

#[test]
fn accepts_little_endian_linux_elf64_only() {
    let mut image = executable();
    validate(&image).unwrap();
    image[7] = 3; // GNU ABI
    validate(&image).unwrap();
    for (offset, value) in [
        (0, 0),
        (4, 1),
        (5, 2),
        (6, 0),
        (7, 9),
        (16, 1),
        (18, 3),
        (20, 0),
        (52, 32),
        (54, 32),
    ] {
        let mut bad = image;
        bad[offset] = value;
        assert!(validate(&bad).is_err(), "offset {offset}");
    }
}

fn rejects<const N: usize>(image: &[u8], offset: usize, bytes: [u8; N]) {
    let mut bad = image.to_vec();
    put(&mut bad, offset, bytes);
    assert!(validate(&bad).is_err(), "offset {offset}, bytes {bytes:?}");
}

#[test]
fn requires_entry_in_file_backed_executable_segment() {
    let image = executable();
    for (offset, value) in [
        (24, 0_u64),
        (24, 0x4140),
        (32, u64::MAX),
        (32, 0),
        (72, u64::MAX),
        (80, u64::MAX),
        (96, 513),
        (104, 319),
        (104, u64::MAX),
        (112, 3),
        (72, 1),
    ] {
        rejects(&image, offset, value.to_le_bytes());
    }
    for (offset, value) in [(56, 0), (64, 0), (68, 4)] {
        rejects(&image, offset, [value]);
    }
    for length in [0, 63, 64, 119, 319] {
        assert!(validate(&image[..length]).is_err());
    }
    let mut large = image.to_vec();
    large.resize(64 + 1171 * 56, 0);
    put(&mut large, 56, 1170_u16.to_le_bytes());
    validate(&large).unwrap();
    rejects(&large, 56, 1171_u16.to_le_bytes());
    rejects(&large, 56, u16::MAX.to_le_bytes());
}

fn pie() -> [u8; 512] {
    let mut image = executable();
    image[16] = 3;
    image[56] = 3;
    // PT_DYNAMIC with DT_FLAGS_1 and DT_NULL.
    put(&mut image, 120, 2_u32.to_le_bytes());
    put(&mut image, 128, 272_u64.to_le_bytes());
    put(&mut image, 136, 0x4110_u64.to_le_bytes());
    put(&mut image, 152, 32_u64.to_le_bytes());
    put(&mut image, 160, 32_u64.to_le_bytes());
    put(&mut image, 272, 0x6ffffffb_u64.to_le_bytes());
    put(&mut image, 280, 0x08000000_u64.to_le_bytes());
    // PT_INTERP. Never open this path.
    put(&mut image, 176, 3_u32.to_le_bytes());
    put(&mut image, 184, 304_u64.to_le_bytes());
    put(&mut image, 192, 0x4130_u64.to_le_bytes());
    put(&mut image, 208, 4_u64.to_le_bytes());
    put(&mut image, 216, 4_u64.to_le_bytes());
    put(&mut image, 304, *b"/ld\0");
    image
}

#[test]
fn requires_pie_flag_before_dynamic_terminator() {
    let image = pie();
    validate(&image).unwrap();
    for (offset, value) in [
        (120, 0),
        (120, 3),
        (176, 2),
        (283, 0),
        (288, 1),
        (152, 17),
        (152, 16),
        (136, 17),
        (307, 1),
        (305, 0),
        (208, 1),
    ] {
        rejects(&image, offset, [value]);
    }
    let mut unordered = executable();
    unordered[56] = 2;
    rejects(&unordered, 120, [1]);
}

#[test]
fn sections_must_describe_the_loaded_entry() {
    let mut image = executable();
    put(&mut image, 40, 320_u64.to_le_bytes());
    image[58] = 64;
    image[60] = 2;
    image[388] = 1; // SHT_PROGBITS
    image[392] = 6; // SHF_ALLOC | SHF_EXECINSTR
    put(&mut image, 400, 0x4100_u64.to_le_bytes());
    put(&mut image, 408, 256_u64.to_le_bytes());
    image[416] = 64;
    validate(&image).unwrap();
    for (offset, value) in [
        (58, 0),
        (60, 0),
        (62, 1),
        (62, 2),
        (384, 1), // A nonzero sh_name requires a section name table.
        (388, 8),
        (392, 2),
        (392, 4),
        (400, 1),
        (408, 1),
        (416, 65),
        (424, 2),
        (432, 3),
    ] {
        rejects(&image, offset, [value]);
    }
    for offset in [40, 400, 408, 416] {
        rejects(&image, offset, u64::MAX.to_le_bytes());
    }
    for offset in [60, 62] {
        rejects(&image, offset, u16::MAX.to_le_bytes());
    }
    assert!(validate(&image[..447]).is_err());
    rejects(&executable(), 62, [1]);
}

#[test]
fn preserves_stream_errors_and_honors_declared_bounds() {
    let image = executable();
    let err = validate_x64_elf(Cursor::new(&image[..99]), 512).unwrap_err();
    assert_eq!(
        err.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
    let mut file = Cursor::new(image);
    assert!(validate_x64_elf(&mut file, 119).is_err());
    assert!(file.position() <= 119);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn accepts_native_executable_as_data() {
    let path = std::env::var_os("BOWN_EXE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::current_exe().unwrap());
    let file = std::fs::File::open(path).unwrap();
    validate_x64_elf(&file, file.metadata().unwrap().len()).unwrap();
}
