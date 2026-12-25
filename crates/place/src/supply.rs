//! Makes a file the developer supplies for one of a game's assets into what a pack holds:
//! an image into a PNG or a JPEG, a sound into one of the types the engine plays, a font
//! family's list of faces into lines of text. A model file is a [`ModelFile`].
//!
//! It runs as a game is packed, or as a place is played from its file: never in the
//! browser, whose client then has fewer kinds of file to read.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::io::Cursor;

use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use placewright_pack::{image as packed, FileType, Kind};
use skrifa::raw::TableProvider;

/// The most pixels a side an image may have. The public documentation takes images under
/// 8000.
const MOST_SIDE: u32 = 8192;

/// The most bytes a decoder may ask for.
const MOST_MEMORY: u64 = 1 << 30;

/// The first line of a font family as a pack holds it. The lines after are its faces:
/// `face <weight> <normal|italic> <reference to the font file>`.
pub const FONT_FAMILY: &str = "placewright-font-family 1";

/// What a file is packed as, and its bytes then: its own, where the engine reads its type
/// as it is. An error is why it is of no use. A model file's bytes are given as they are;
/// see [`ModelFile`](crate::ModelFile) for what they are made into.
pub fn supply(bytes: &[u8]) -> Result<(Kind, Cow<'_, [u8]>), String> {
    let file_type = FileType::of(bytes);
    let kind = file_type.packed_as()?;
    let made = match file_type {
        FileType::Gif => image_to_png(bytes, ImageFormat::Gif)?,
        FileType::Bmp => image_to_png(bytes, ImageFormat::Bmp)?,
        FileType::Tga => image_to_png(bytes, ImageFormat::Tga)?,
        FileType::Webp => image_to_png(bytes, ImageFormat::WebP)?,
        FileType::Flac => flac_to_wav(bytes)?,
        FileType::FontFamily => family_to_lines(bytes)?,
        FileType::Font => {
            let has_glyphs = skrifa::FontRef::from_index(bytes, 0)
                .is_ok_and(|font| font.maxp().is_ok_and(|maxp| maxp.num_glyphs() > 0));
            if !has_glyphs {
                return Err("it is damaged, or cut short".to_owned());
            }
            return Ok((kind, Cow::Borrowed(bytes)));
        }
        _ => return Ok((kind, Cow::Borrowed(bytes))),
    };
    Ok((kind, Cow::Owned(made)))
}

/// Reads an image and writes it as a PNG. Of one that moves, the first picture is taken.
fn image_to_png(bytes: &[u8], format: ImageFormat) -> Result<Vec<u8>, String> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    limits.max_alloc = Some(MOST_MEMORY);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|why| why.to_string())?;
    let (width, height) = decoder.dimensions();
    if width.max(height) > MOST_SIDE {
        return Err(format!("the image is over {MOST_SIDE} pixels a side"));
    }
    let image = image::DynamicImage::from_decoder(decoder).map_err(|why| why.to_string())?;
    packed::encode_png(width, height, image.into_rgba8().as_raw())
}

/// Reads a FLAC sound and writes it as a WAV of the same samples, which loses nothing.
fn flac_to_wav(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let from = bytes
        .windows(4)
        .position(|word| word == b"fLaC")
        .unwrap_or(0);
    let mut reader =
        claxon::FlacReader::new(Cursor::new(&bytes[from..])).map_err(|why| why.to_string())?;
    let info = reader.streaminfo();
    let bits = info.bits_per_sample;
    // Samples of 8 bits have no sign in a WAV, so those are widened; the rest take the
    // next whole number of bytes, at its top.
    let width = bits.div_ceil(8).max(2);
    let up = width * 8 - bits;
    let mut data = Vec::new();
    for sample in reader.samples() {
        let sample = sample.map_err(|why| why.to_string())? << up;
        data.extend_from_slice(&sample.to_le_bytes()[..width as usize]);
        if data.len() as u64 > MOST_MEMORY {
            return Err("the sound is too long".to_owned());
        }
    }
    let (channels, rate) = (info.channels, info.sample_rate);
    let frame = channels * width;
    let mut out = Vec::with_capacity(data.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(data.len() as u32 + 36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * frame).to_le_bytes());
    out.extend_from_slice(&(frame as u16).to_le_bytes());
    out.extend_from_slice(&((width * 8) as u16).to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    Ok(out)
}

/// One face of a font family.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FamilyFace {
    pub weight: u16,
    pub italic: bool,
    /// The reference to its font file.
    pub file: String,
}

/// The faces a font family's file lists, if it is one: each has a weight, a style and the
/// asset that is its font file.
pub fn family_faces(bytes: &[u8]) -> Result<Vec<FamilyFace>, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not text".to_owned())?;
    let text = text.trim_start_matches('\u{feff}');
    let json: serde_json::Value = serde_json::from_str(text).map_err(|why| why.to_string())?;
    let faces = json["faces"].as_array().ok_or("it lists no faces")?;
    let faces: Vec<FamilyFace> = faces
        .iter()
        .filter_map(|face| {
            let file = face["assetId"].as_str()?.trim();
            let weight = face["weight"].as_u64().unwrap_or(400);
            Some(FamilyFace {
                weight: weight.clamp(1, 1000) as u16,
                italic: face["style"]
                    .as_str()
                    .is_some_and(|style| style.eq_ignore_ascii_case("italic")),
                file: file.to_owned(),
            })
        })
        .filter(|face| !face.file.is_empty() && !face.file.contains(char::is_control))
        .collect();
    if faces.is_empty() {
        return Err("none of its faces names a font file".to_owned());
    }
    Ok(faces)
}

fn family_to_lines(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut lines = format!("{FONT_FAMILY}\n");
    for face in family_faces(bytes)? {
        let style = if face.italic { "italic" } else { "normal" };
        let _ = writeln!(lines, "face {} {style} {}", face.weight, face.file);
    }
    Ok(lines.into_bytes())
}
