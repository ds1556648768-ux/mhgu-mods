pub fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes())
}
pub fn timeline() -> Vec<u8> {
    let mut t = vec![0; 0x250];
    t[..4].copy_from_slice(b"TAE ");
    t[7] = 0xff;
    for (o, v) in [
        (8, 0x1000d),
        (12, 0x250),
        (16, 64),
        (32, 80),
        (48, 37),
        (0x54, 1),
        (0x58, 0xd0),
        (0x60, 0xe0),
        (0x70, 1),
        (0x78, 0x100),
        (0xa8, 0xb0),
        (0xd0, 12),
        (0xd8, 0x100),
        (0xe0, 1),
        (0xe8, 0xf0),
        (0xf0, 12),
        (0xf4, 12),
        (0xf8, 0xd0),
        (0x100, 0x160),
        (0x110, 0x140),
        (0x118, 0x130),
        (0x120, 4),
        (0x128, 4),
        (0x140, (52f32 / 60.).to_bits()),
        (0x144, (70f32 / 60.).to_bits()),
        (0x148, 0.101f32.to_bits()),
        (0x14c, 0.4f32.to_bits()),
        (0x1d8, 100),
        (0x1f0, 1),
        (0x1f4, 99),
        (0x220, 700),
        (0x224, 8),
        (0x248, 0xdfadbea1),
    ] {
        put(&mut t, o, v)
    }
    for (i, (at, ty, start, end)) in [
        (0x1c0, 1, 0, 1),
        (0x1e0, 129, 2, 2),
        (0x210, 96, 3, 0),
        (0x238, 997, 0, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let row = 0x160 + i * 24;
        put(&mut t, row, 0x140 + 4 * start);
        put(&mut t, row + 8, 0x140 + 4 * end);
        put(&mut t, row + 16, at);
        put(&mut t, at as usize, ty);
        put(&mut t, at as usize + 8, at + 16);
    }
    t
}

pub fn attack() -> Vec<u8> {
    let mut a = vec![0; 88 + 456];
    for (o, v) in [
        (0, 544),
        (8, 0x10004),
        (16, 544),
        (44, 0xcb018500),
        (48, 88),
        (64, 42),
        (72, 88),
        (88, 0.125f32.to_bits()),
        (88 + 4, 0.25f32.to_bits()),
        (88 + 44, 8 | (8 << 16)),
        (88 + 52, 0xffff | (9 << 16)),
        (88 + 80, 21),
    ] {
        put(&mut a, o, v)
    }
    a.extend(b"ATK_PARAM_ST\0");
    a
}
