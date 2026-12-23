//! Keys of what a shadow map is drawn from: two maps drawn from the same things have
//! the same key.

/// The key of nothing yet.
pub(crate) const KEY: u64 = 0xcbf2_9ce4_8422_2325;

/// One number stirred into a key.
pub(crate) fn stir(key: u64, value: u64) -> u64 {
    (key ^ value)
        .wrapping_mul(0x0000_0100_0000_01b3)
        .rotate_left(29)
}

/// One key of several.
pub(crate) fn key(of: [u64; 3]) -> u64 {
    of.into_iter().fold(KEY, stir)
}
