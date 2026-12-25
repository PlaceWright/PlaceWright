//! Images in a pack are PNG or JPEG, both already compressed. What the engine makes is
//! PNG: lossless, with alpha. A JPEG a game is given is kept as it is, as it would only
//! grow, and lose nothing it still has, by being written again as a PNG. An image of
//! another type a game is given is made a PNG before it is packed, by
//! `placewright_place::supply`, so a client decodes these two alone.

use std::io::Cursor;

use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::FileType;

/// The most pixels a side an image may have, far above what a game's images have, so
/// that a damaged or hostile file cannot ask for more memory than there is.
const MOST_SIDE: u32 = 8192;

/// An image as rows of RGBA bytes from the top, colour in sRGB, alpha straight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// How hard an image, or a pack's other pieces, are compressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effort {
    /// As small as the encoder makes it: for packs written ahead of time.
    #[default]
    Small,
    /// Quickly: for a pack made in memory as a program starts, and for a test's.
    Quick,
}

/// Encodes RGBA pixels as a small PNG. The same pixels always give the same bytes.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    encode_png_with(width, height, rgba, Effort::Small)
}

/// Encodes RGBA pixels as a PNG with the given effort.
pub fn encode_png_with(
    width: u32,
    height: u32,
    rgba: &[u8],
    effort: Effort,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(match effort {
        Effort::Small => png::Compression::High,
        Effort::Quick => png::Compression::Fast,
    });
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer
        .write_image_data(rgba)
        .map_err(|error| error.to_string())?;
    writer.finish().map_err(|error| error.to_string())?;
    Ok(out)
}

/// Decodes an image of either kind a pack holds, told by its first bytes.
pub fn decode(bytes: &[u8]) -> Result<Rgba, String> {
    if FileType::of(bytes) == FileType::Jpeg {
        decode_jpeg(bytes)
    } else {
        decode_png(bytes)
    }
}

/// Decodes a JPEG, baseline or progressive, grey or colour, to opaque 8-bit RGBA.
pub fn decode_jpeg(bytes: &[u8]) -> Result<Rgba, String> {
    let side = MOST_SIDE as usize;
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(side)
        .set_max_height(side);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let rgba = decoder.decode().map_err(|error| error.to_string())?;
    let (width, height) = decoder.dimensions().ok_or("the image has no size")?;
    if rgba.len() != width * height * 4 {
        return Err("the image's pixels do not fill it".to_owned());
    }
    Ok(Rgba {
        width: width as u32,
        height: height as u32,
        rgba,
    })
}

/// Decodes a PNG of 8 or 16 bits a channel, grey or colour, with alpha or without,
/// to 8-bit RGBA.
pub fn decode_png(bytes: &[u8]) -> Result<Rgba, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
    let info = reader.info();
    if info.width.max(info.height) > MOST_SIDE {
        return Err(format!("the image is over {MOST_SIDE} pixels a side"));
    }
    let size = reader
        .output_buffer_size()
        .ok_or("the image is too large")?;
    let mut buffer = vec![0; size];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| error.to_string())?;
    buffer.truncate(info.buffer_size());
    let pixels = (info.width as usize) * (info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buffer
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buffer.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return Err("an indexed image was not expanded".to_owned()),
    };
    if rgba.len() != pixels * 4 {
        return Err("the image's pixels do not fill it".to_owned());
    }
    Ok(Rgba {
        width: info.width,
        height: info.height,
        rgba,
    })
}
