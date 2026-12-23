pub const SCROLLBACK: usize = 5000;

pub const FOREGROUND: u32 = 0xd4d7dd;
pub const BACKGROUND: u32 = 0x0f1115;
pub const CURSOR: u32 = 0xd4d7dd;
pub const SELECTION: u32 = 0x2f4a73;

pub(crate) const ANSI: [u32; 16] = [
    0x1c2028, 0xff7b72, 0x7ee787, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xc9d1d9, 0x6e7681,
    0xffa198, 0xa5f0ad, 0xf2cc60, 0xa5d6ff, 0xe2c5ff, 0x76e3ea, 0xf0f6fc,
];

pub fn indexed(index: u8) -> u32 {
    match index {
        0..=15 => ANSI[index as usize],
        16..=231 => {
            let i = u32::from(index) - 16;
            let level = |n: u32| if n == 0 { 0 } else { 55 + n * 40 };
            level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
        }
        _ => {
            let gray = 8 + (u32::from(index) - 232) * 10;
            gray << 16 | gray << 8 | gray
        }
    }
}
