//! The game's icon: a square PNG the project names, made at most 256 pixels a side,
//! put in the packs for the game's window and into the Windows executables the
//! outputs hold, as the icon the system shows for the file and on the taskbar.
//!
//! The executable's icon is written as a resource with `editpe`, in pure Rust, from
//! an icon file made here: one image, held as PNG, as Windows reads icons from Vista
//! on.

use std::path::Path;

use editpe::Image;
use placewright_pack::image::{decode_png, encode_png};

/// The id the game's icon has in its packs. A client's pack carries it, as every
/// image; a server's does not.
pub const ICON_ID: &str = "placewright://game/icon";

/// The largest side of an icon: what Windows draws largest. A larger icon is made
/// this size.
pub const LARGEST: u32 = 256;

/// The smallest side an icon may have.
pub const SMALLEST: u32 = 16;

/// Reads the icon at `path`: a square PNG of at least 16 pixels a side, scaled down
/// to 256 if it is larger. Gives the PNG as the packs and executables hold it.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("cannot read the icon `{}`: {error}", path.display()))?;
    from_png(&bytes).map_err(|why| format!("the icon `{}` {why}", path.display()))
}

/// The icon from a PNG's bytes; see [`read`].
pub fn from_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let image = decode_png(bytes)
        .map_err(|_| "is not a PNG image. Give a square PNG, as 256 by 256 pixels".to_owned())?;
    if image.width != image.height || image.width < SMALLEST {
        return Err(format!(
            "is {} by {} pixels. Give a square PNG of at least {SMALLEST} pixels a side, \
             as 256 by 256",
            image.width, image.height
        ));
    }
    if image.width <= LARGEST {
        return Ok(bytes.to_owned());
    }
    let rgba = scale(&image.rgba, image.width, LARGEST);
    encode_png(LARGEST, LARGEST, &rgba)
}

/// Scales a square RGBA image of `from` pixels a side down to `to`, each pixel the
/// average of those it covers, weighted by their alpha so that clear pixels add no
/// colour.
fn scale(rgba: &[u8], from: u32, to: u32) -> Vec<u8> {
    let (from, to) = (from as usize, to as usize);
    let span = |i: usize| (i * from / to, ((i + 1) * from / to).max(i * from / to + 1));
    let mut out = Vec::with_capacity(to * to * 4);
    for y in 0..to {
        let (y0, y1) = span(y);
        for x in 0..to {
            let (x0, x1) = span(x);
            let mut sum = [0u64; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &rgba[(sy * from + sx) * 4..][..4];
                    let alpha = u64::from(p[3]);
                    for c in 0..3 {
                        sum[c] += u64::from(p[c]) * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u64;
            // Clear all over: no colour.
            let colour = |c: usize| (sum[c] + sum[3] / 2).checked_div(sum[3]).unwrap_or(0) as u8;
            out.extend_from_slice(&[
                colour(0),
                colour(1),
                colour(2),
                ((sum[3] + count / 2) / count) as u8,
            ]);
        }
    }
    out
}

/// An icon file (`.ico`) holding one image, the PNG `png` of `size` pixels a side.
pub fn ico(png: &[u8], size: u32) -> Vec<u8> {
    // A side of 256 is written as 0.
    let side = if size >= 256 { 0 } else { size as u8 };
    let mut out = Vec::with_capacity(22 + png.len());
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]); // reserved, an icon, one image
    out.extend_from_slice(&[side, side, 0, 0]); // width, height, no palette, reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // colour planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits a pixel
    out.extend_from_slice(&(png.len() as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes()); // where the image starts
    out.extend_from_slice(png);
    out
}

/// A Windows executable's bytes with `png`, an icon [`read`] made, as its main
/// icon. Everything else in it is kept, data after its sections among it.
pub fn set_exe_icon(exe: &[u8], png: &[u8]) -> Result<Vec<u8>, String> {
    let size = decode_png(png)?.width;
    let mut image = Image::parse(exe.to_vec())
        .map_err(|error| format!("it is not a Windows executable: {error}"))?;
    let mut resources = image.resource_directory().cloned().unwrap_or_default();
    resources
        .remove_main_icon()
        .and_then(|()| resources.set_main_icon(ico(png, size)))
        .map_err(|error| format!("cannot set its icon: {error}"))?;
    image
        .set_resource_directory(resources)
        .map_err(|error| format!("cannot set its icon: {error}"))?;
    Ok(image.data().to_vec())
}

/// The main icon of a Windows executable, as the image it holds: the PNG for an
/// icon [`set_exe_icon`] put there. `None` if it has none.
pub fn exe_icon(exe: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let image = Image::parse(exe.to_vec())
        .map_err(|error| format!("it is not a Windows executable: {error}"))?;
    match image.resource_directory() {
        None => Ok(None),
        Some(resources) => resources
            .get_main_icon()
            .map(|icon| icon.map(<[u8]>::to_vec))
            .map_err(|error| error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_icon_is_made_256_pixels_and_keeps_its_colour() {
        let side = 512;
        let mut rgba = Vec::new();
        for i in 0..side * side {
            // Red, with every other pixel clear and coloured green: the clear pixels
            // must not tint the result.
            if i % 2 == 0 {
                rgba.extend_from_slice(&[255, 0, 0, 255]);
            } else {
                rgba.extend_from_slice(&[0, 255, 0, 0]);
            }
        }
        let png = encode_png(side, side, &rgba).unwrap();
        let icon = decode_png(&from_png(&png).unwrap()).unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(&icon.rgba[..4], &[255, 0, 0, 128]);
    }

    #[test]
    fn an_icon_that_is_not_square_or_not_png_is_refused() {
        let png = encode_png(32, 16, &[0; 32 * 16 * 4]).unwrap();
        assert!(from_png(&png).unwrap_err().contains("is 32 by 16 pixels"));
        assert!(from_png(b"GIF89a").unwrap_err().contains("is not a PNG"));
        let small = encode_png(32, 32, &[9; 32 * 32 * 4]).unwrap();
        assert_eq!(from_png(&small).unwrap(), small);
    }

    #[test]
    fn an_icon_file_holds_the_png() {
        let png = encode_png(16, 16, &[1; 16 * 16 * 4]).unwrap();
        let file = ico(&png, 16);
        assert_eq!(&file[..8], &[0, 0, 1, 0, 1, 0, 16, 16]);
        assert_eq!(&file[22..], png.as_slice());
        assert_eq!(ico(&png, 256)[6..8], [0, 0]);
    }
}
