pub(crate) fn executable() -> Vec<u8> {
    let mut executable = vec![0_u8; 512];
    executable[..2].copy_from_slice(b"MZ");
    executable[0x3c..0x40].copy_from_slice(&128_u32.to_le_bytes());
    executable[128..132].copy_from_slice(b"PE\0\0");
    executable[132..134].copy_from_slice(&0x8664_u16.to_le_bytes());
    executable[134..136].copy_from_slice(&1_u16.to_le_bytes());
    executable[148..150].copy_from_slice(&240_u16.to_le_bytes());
    executable[150..152].copy_from_slice(&2_u16.to_le_bytes());
    executable[152..154].copy_from_slice(&0x20b_u16.to_le_bytes());
    executable
}
