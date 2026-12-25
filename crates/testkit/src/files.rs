//! Small files of the types an asset may be, made in code.

/// The bits of a FLAC frame, highest first.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    left: u32,
}

impl Bits {
    fn put(&mut self, value: u64, count: u32) {
        for bit in (0..count).rev() {
            if self.left == 0 {
                self.bytes.push(0);
                self.left = 8;
            }
            self.left -= 1;
            let last = self.bytes.len() - 1;
            self.bytes[last] |= ((value >> bit & 1) as u8) << self.left;
        }
    }
}

/// What is left of dividing the bytes by a polynomial, as the FLAC format checks a frame.
fn check(bytes: &[u8], width: u32, by: u32) -> u32 {
    let top = 1 << (width - 1);
    let all = (top << 1) - 1;
    bytes.iter().fold(0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte) << (width - 8), |sum, _| {
            let next = sum << 1;
            (if sum & top == 0 { next } else { next ^ by }) & all
        })
    })
}

/// A FLAC sound of one channel at 8000 samples a second, `bits` bits each, 8, 16 or 24,
/// its samples written whole.
///
/// # Panics
/// With fewer than 16 samples or more than 256, or another number of bits.
pub fn flac(samples: &[i32], bits: u32) -> Vec<u8> {
    assert!((16..=256).contains(&samples.len()));
    let mut out = Bits::default();
    for byte in b"fLaC" {
        out.put(u64::from(*byte), 8);
    }
    // The one block of what the stream is, the last.
    out.put(0x80, 8);
    out.put(34, 24);
    out.put(256, 16);
    out.put(256, 16);
    out.put(0, 48);
    out.put(8000, 20);
    out.put(0, 3);
    out.put(u64::from(bits - 1), 5);
    out.put(samples.len() as u64, 36);
    out.put(0, 128 / 2);
    out.put(0, 128 / 2);
    let head = out.bytes.len();
    out.put(0xfff8, 16);
    // The number of samples is a byte after the head, less one; 8000 a second.
    out.put(0b0110_0100, 8);
    out.put(0, 4);
    let depth = match bits {
        8 => 1,
        16 => 4,
        24 => 6,
        other => panic!("{other} bits"),
    };
    out.put(depth, 3);
    out.put(0, 1);
    out.put(0, 8);
    out.put(samples.len() as u64 - 1, 8);
    let sum = check(&out.bytes[head..], 8, 0x07);
    out.put(u64::from(sum), 8);
    // One channel, written whole.
    out.put(0b0000_0010, 8);
    for sample in samples {
        out.put(*sample as u32 as u64 & ((1 << bits) - 1), bits);
    }
    let sum = check(&out.bytes[head..], 16, 0x8005);
    out.put(u64::from(sum), 16);
    out.bytes
}

/// A TGA image 2 by 2 of 32 bits a pixel, its bottom row first, as the format has it: red
/// and green over blue and half-clear white.
pub fn tga() -> Vec<u8> {
    let mut out = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 32, 8];
    // Blue, green, red, alpha.
    out.extend([255, 0, 0, 255, 255, 255, 255, 128]);
    out.extend([0, 0, 255, 255, 0, 255, 0, 255]);
    out
}

/// A BMP image, 2 by 2 of 24 bits a pixel: red and green over blue and white.
pub fn bmp() -> Vec<u8> {
    let mut out =
        b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x02\0\0\0\x01\0\x18\0".to_vec();
    out.extend([0; 24]);
    out.extend([255, 0, 0, 255, 255, 255, 0, 0]);
    out.extend([0, 0, 255, 0, 255, 0, 0, 0]);
    out
}
