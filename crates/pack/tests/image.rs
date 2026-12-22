//! Images of each kind a pack holds, decoded. The JPEG is written here bit by bit.

use placewright_pack::image::{decode, encode_png, Rgba};

/// A JPEG of 8 by 8 pixels of one colour: for each channel, whether it is 8 above the
/// middle. One channel is a grey image, three are a brightness and two of colour.
fn jpeg(channels: &[bool], width: u16) -> Vec<u8> {
    let count = channels.len() as u8;
    let mut out = b"\xff\xd8".to_vec();
    // One table to multiply by, of nothing but 8: a pixel is then 128 and the first
    // number of its block.
    out.extend(b"\xff\xdb\0\x43\0");
    out.extend([8; 64]);
    out.extend([0xff, 0xc0, 0, 8 + 3 * count, 8, 0, 8]);
    out.extend(width.to_be_bytes());
    out.push(count);
    (1..=count).for_each(|id| out.extend([id, 0x11, 0]));
    // Two codes for a block's first number, `0` for one of 4 bits and `10` for a
    // nought; one for the rest, `0` for no more.
    out.extend(b"\xff\xc4\0\x15\0\x01\x01");
    out.extend([0; 14]);
    out.extend([4, 0]);
    out.extend(b"\xff\xc4\0\x14\x10\x01");
    out.extend([0; 15]);
    out.push(0);
    out.extend([0xff, 0xda, 0, 6 + 2 * count, count]);
    (1..=count).for_each(|id| out.extend([id, 0]));
    out.extend([0, 63, 0]);
    let mut bits = String::new();
    for above in channels {
        bits += if *above { "010000" } else { "100" };
    }
    while !bits.len().is_multiple_of(8) {
        bits.push('1');
    }
    out.extend((0..bits.len() / 8).map(|at| u8::from_str_radix(&bits[at * 8..][..8], 2).unwrap()));
    out.extend(b"\xff\xd9");
    out
}

#[test]
fn a_jpeg_decodes_grey_or_in_colour() {
    let grey = decode(&jpeg(&[true], 8)).unwrap();
    assert_eq!((grey.width, grey.height), (8, 8));
    assert!(grey.rgba.chunks_exact(4).all(|p| p == [136, 136, 136, 255]));
    // More red than the middle: the standard's numbers give 139, 122 and 128.
    let red = decode(&jpeg(&[false, false, true], 8)).unwrap();
    for (got, wanted) in red.rgba[..4].iter().zip([139u8, 122, 128, 255]) {
        assert!(got.abs_diff(wanted) <= 1, "{:?}", &red.rgba[..4]);
    }
}

#[test]
fn an_image_is_told_by_its_bytes() {
    let rgba = vec![1, 2, 3, 4];
    let png = encode_png(1, 1, &rgba).unwrap();
    let image = Rgba {
        width: 1,
        height: 1,
        rgba,
    };
    assert_eq!(decode(&png), Ok(image));
    assert!(decode(b"").is_err());
    assert!(decode(b"GIF89a").is_err());
}

#[test]
fn an_image_far_too_large_is_refused_before_there_is_room_for_it() {
    assert!(decode(&jpeg(&[true], 9000)).is_err());
    // A PNG whose header alone claims the size, with the header's own checksum.
    let mut png = encode_png(1, 1, &[0; 4]).unwrap();
    png[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    let mut sum = !0u32;
    for byte in &png[12..29] {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = sum >> 1 ^ (0xedb8_8320 * (sum & 1));
        }
    }
    png[29..33].copy_from_slice(&(!sum).to_be_bytes());
    assert!(decode(&png).unwrap_err().contains("pixels a side"));
}

#[test]
fn a_damaged_jpeg_never_panics() {
    let whole = jpeg(&[true, false, true], 8);
    for at in 0..whole.len() {
        let _ = decode(&whole[..at]);
        for value in [0, 1, 0x7f, 0xff] {
            let mut changed = whole.clone();
            changed[at] = value;
            let _ = decode(&changed);
        }
    }
}
