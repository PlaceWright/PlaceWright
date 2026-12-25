//! What a file is, told from its contents, and what the engine reads it as.

use std::fmt;

use crate::Kind;

/// The type of a file, as its first bytes tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileType {
    Png,
    Jpeg,
    Gif,
    Bmp,
    Tga,
    Webp,
    /// A texture as a graphics card takes it, KTX or DDS.
    Texture,
    Wav,
    Ogg,
    Mp3,
    Flac,
    Mesh,
    Fbx,
    /// A glTF scene, as text or binary.
    Gltf,
    /// A model file, binary or XML: a model, a module or an animation.
    Model,
    /// The list of a surface appearance's images, which its other properties name too.
    TexturePack,
    Font,
    /// The list of a font family's faces, each naming the asset that is its font file.
    FontFamily,
    /// A WebM video, or one of its larger family, Matroska.
    Video,
    /// A video as uploads take it, MP4 or MOV.
    Mp4,
    /// A video in another container: AVI, Windows Media, Flash, MPEG or Ogg.
    OtherVideo,
    /// A web page, which is never an asset.
    Page,
    Unknown,
}

/// Whether a file is a Truevision TGA image. The format has no mark at its start: a newer
/// file has one at its end, and an older one is known by a head in which every field can be.
fn is_tga(bytes: &[u8]) -> bool {
    if bytes.len() > 18 && bytes.ends_with(b"TRUEVISION-XFILE.\0") {
        return true;
    }
    let [id_length, map_type, image_type, _, _, map_low, map_high, map_bits, _, _, _, _, w0, w1, h0, h1, bits, flags, rest @ ..] =
        bytes
    else {
        return false;
    };
    let size = |low: &u8, high: &u8| usize::from(u16::from_le_bytes([*low, *high]));
    let pixels = size(w0, w1) * size(h0, h1);
    let map = size(map_low, map_high) * usize::from(*map_bits).div_ceil(8);
    let fits = match image_type {
        1 | 9 => *map_type == 1 && *bits == 8 && [15, 16, 24, 32].contains(map_bits),
        2 | 10 => *map_type <= 1 && [15, 16, 24, 32].contains(bits),
        3 | 11 => *map_type == 0 && [8, 16].contains(bits),
        _ => false,
    };
    let head = usize::from(*id_length) + map;
    let stored = pixels * usize::from(*bits).div_ceil(8);
    // Two of the flags are always clear, and what is not packed has all its pixels.
    fits && pixels > 0
        && flags & 0xc0 == 0
        && rest.len() > head
        && (*image_type > 8 || rest.len() >= head + stored)
}

/// Whether a text is the list of a font family's faces.
fn is_font_family(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with('{') && text.contains("\"faces\"") && text.contains("\"assetId\"")
}

/// What follows the ID3v2 tags at the start of a sound file.
fn after_tags(mut bytes: &[u8]) -> &[u8] {
    while let [b'I', b'D', b'3', _, _, flags, a, b, c, d, ..] = *bytes {
        let size = [a, b, c, d]
            .iter()
            .fold(0, |size, part| (size << 7) | usize::from(part & 0x7f));
        // A flag says that the tag's head is repeated at its end.
        let ends = if flags & 0x10 == 0 { 10 } else { 20 };
        bytes = bytes.get(size + ends..).unwrap_or_default();
    }
    bytes
}

/// Whether a file starts with the head of a frame of MPEG audio, layer 3, of any
/// version. A version, bit rate, rate or emphasis that none has makes it another file.
fn is_mp3_frame(bytes: &[u8]) -> bool {
    matches!(*bytes, [0xff, second, third, fourth, ..]
        if second & 0xe6 == 0xe2
            && second & 0x18 != 0x08
            && third & 0xf0 != 0xf0
            && third & 0x0c != 0x0c
            && fourth & 0x03 != 0x02)
}

/// Whether the start of a text holds a word.
fn has_word(bytes: &[u8], word: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(1 << 20)];
    start.windows(word.len()).any(|at| at == word)
}

/// Whether a file is a video in a container that is neither WebM nor MP4.
fn is_other_video(bytes: &[u8]) -> bool {
    let holds = |at: usize, word: &[u8]| bytes.get(at..at + word.len()) == Some(word);
    // A transport stream is packets of one length, each starting with the same byte.
    let packets = |first: usize, length: usize| {
        (0..4).all(|packet| bytes.get(first + packet * length) == Some(&0x47))
    };
    (holds(0, b"RIFF") && holds(8, b"AVI "))
        || holds(0, b"\x30\x26\xb2\x75\x8e\x66\xcf\x11")
        || holds(0, b"FLV\x01")
        || holds(0, b"\0\0\x01\xba")
        || holds(0, b"\0\0\x01\xb3")
        || packets(0, 188)
        || packets(4, 192)
        // The first page of an Ogg file with pictures starts one of its streams with this.
        || (holds(0, b"OggS") && has_word(&bytes[..bytes.len().min(512)], b"\x80theora"))
}

impl FileType {
    /// Whether it is a video, of a type the engine plays or not.
    pub fn is_video(self) -> bool {
        matches!(self, FileType::Video | FileType::Mp4 | FileType::OtherVideo)
    }

    /// Tells a file's type from its contents.
    pub fn of(bytes: &[u8]) -> FileType {
        let starts = |head: &[u8]| bytes.starts_with(head);
        let holds = |at: usize, word: &[u8]| bytes.get(at..at + word.len()) == Some(word);
        let text = |word: &str| {
            let skip = bytes
                .iter()
                .take_while(|b| b.is_ascii_whitespace() || b"\xef\xbb\xbf".contains(b))
                .count();
            bytes
                .get(skip..skip + word.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(word.as_bytes()))
        };
        if starts(b"\x89PNG\r\n\x1a\n") {
            FileType::Png
        } else if starts(b"\xff\xd8\xff") {
            FileType::Jpeg
        } else if starts(b"GIF8") {
            FileType::Gif
        } else if starts(b"RIFF") && holds(8, b"WEBP") {
            FileType::Webp
        } else if starts(b"RIFF") && holds(8, b"WAVE") {
            FileType::Wav
        } else if is_other_video(bytes) {
            FileType::OtherVideo
        } else if starts(b"OggS") {
            FileType::Ogg
        } else if starts(b"fLaC") {
            FileType::Flac
        } else if text("<roblox>") {
            FileType::TexturePack
        } else if text("<roblox") || (text("<?xml") && has_word(bytes, b"<roblox ")) {
            FileType::Model
        } else if starts(b"version ") && bytes.get(8).is_some_and(u8::is_ascii_digit) {
            FileType::Mesh
        } else if starts(b"Kaydara FBX") {
            FileType::Fbx
        } else if starts(b"glTF")
            || (text("{") && has_word(bytes, b"\"asset\"") && has_word(bytes, b"\"meshes\""))
        {
            FileType::Gltf
        } else if starts(b"\xabKTX ") || starts(b"DDS ") {
            FileType::Texture
        } else if starts(b"\0\x01\0\0\0") || starts(b"OTTO") || starts(b"true\0") {
            FileType::Font
        } else if starts(b"\x1a\x45\xdf\xa3") {
            FileType::Video
        } else if holds(4, b"ftyp") || holds(4, b"moov") || holds(4, b"mdat") || holds(4, b"wide") {
            FileType::Mp4
        } else if text("<!doctype html") || text("<html") {
            FileType::Page
        } else if starts(b"ID3") {
            // The tag may stand before a sound of another type.
            match after_tags(bytes) {
                [b'f', b'L', b'a', b'C', ..] => FileType::Flac,
                // AAC.
                [0xff, second, ..] if second & 0xf6 == 0xf0 => FileType::Unknown,
                _ => FileType::Mp3,
            }
        } else if is_mp3_frame(bytes) {
            FileType::Mp3
        } else if starts(b"BM") && holds(6, &[0; 4]) {
            FileType::Bmp
        } else if is_font_family(bytes) {
            FileType::FontFamily
        } else if is_tga(bytes) {
            FileType::Tga
        } else {
            FileType::Unknown
        }
    }

    /// The extension a file of this type is given.
    pub fn extension(self) -> Option<&'static str> {
        Some(match self {
            FileType::Png => "png",
            FileType::Jpeg => "jpg",
            FileType::Gif => "gif",
            FileType::Bmp => "bmp",
            FileType::Tga => "tga",
            FileType::Webp => "webp",
            FileType::Texture => "ktx",
            FileType::Wav => "wav",
            FileType::Ogg => "ogg",
            FileType::Mp3 => "mp3",
            FileType::Flac => "flac",
            FileType::Mesh => "mesh",
            FileType::Fbx => "fbx",
            FileType::Gltf => "glb",
            FileType::Model => "rbxm",
            FileType::TexturePack => "xml",
            FileType::Font => "ttf",
            FileType::FontFamily => "json",
            FileType::Video => "webm",
            FileType::Mp4 => "mp4",
            FileType::Page => "html",
            FileType::OtherVideo | FileType::Unknown => return None,
        })
    }

    /// The kind of pack asset a file of this type is made into, or why it is made into
    /// none. `placewright_place::supply` makes it. A model file may be an animation too.
    pub fn packed_as(self) -> Result<Kind, &'static str> {
        match self {
            FileType::Png
            | FileType::Jpeg
            | FileType::Gif
            | FileType::Bmp
            | FileType::Tga
            | FileType::Webp => Ok(Kind::Image),
            FileType::Wav | FileType::Ogg | FileType::Mp3 | FileType::Flac => Ok(Kind::Sound),
            FileType::Texture => Err(
                "it is packed for one kind of graphics card, which no image asset is. Give the \
                 PNG, JPEG, BMP or TGA it was made from",
            ),
            FileType::Mesh => Ok(Kind::Mesh),
            FileType::Fbx | FileType::Gltf => Err(
                "it is a model as it was made. An asset's id stands for what was imported from \
                 it, a mesh or a model file with ids of its own: download that, or save it from \
                 Studio",
            ),
            FileType::Model => Ok(Kind::Model),
            FileType::TexturePack => {
                Err("it only lists the images of a surface, which the place names one by one")
            }
            FileType::Font | FileType::FontFamily => Ok(Kind::Font),
            FileType::Video => Ok(Kind::Video),
            FileType::Mp4 | FileType::OtherVideo => Err(
                "the engine plays a WebM of VP8 and Vorbis alone, which the packager converts \
                 it to",
            ),
            FileType::Page => Err("it is a web page and not an asset"),
            FileType::Unknown => Err("its type is not one this knows"),
        }
    }
}

impl fmt::Display for FileType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FileType::Png => "PNG image",
            FileType::Jpeg => "JPEG image",
            FileType::Gif => "GIF image",
            FileType::Bmp => "BMP image",
            FileType::Tga => "TGA image",
            FileType::Webp => "WebP image",
            FileType::Texture => "texture for a graphics card",
            FileType::Wav => "WAV sound",
            FileType::Ogg => "Ogg sound",
            FileType::Mp3 => "MP3 sound",
            FileType::Flac => "FLAC sound",
            FileType::Mesh => "mesh",
            FileType::Fbx => "FBX model",
            FileType::Gltf => "glTF model",
            FileType::Model => "model file",
            FileType::TexturePack => "list of a surface's images",
            FileType::Font => "font",
            FileType::FontFamily => "font family",
            FileType::Video => "WebM video",
            FileType::Mp4 | FileType::OtherVideo => "video",
            FileType::Page => "web page",
            FileType::Unknown => "file of an unknown type",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_type_is_told_from_its_contents() {
        for (bytes, file_type) in [
            (&b"\x89PNG\r\n\x1a\n...."[..], FileType::Png),
            (b"\xff\xd8\xff\xe0", FileType::Jpeg),
            (b"RIFF\0\0\0\0WAVEfmt ", FileType::Wav),
            (b"RIFF\0\0\0\0WEBPVP8 ", FileType::Webp),
            (b"OggS\0", FileType::Ogg),
            (b"ID3\x04", FileType::Mp3),
            (b"\xff\xfb\x90\x00", FileType::Mp3),
            // With a checksum; of MPEG-2; of MPEG-2.5.
            (b"\xff\xfa\x90\xc4", FileType::Mp3),
            (b"\xff\xf3\x40\xc4", FileType::Mp3),
            (b"\xff\xe3\x18\xc4", FileType::Mp3),
            // After one tag, and after two.
            (b"ID3\x04\0\0\0\0\0\x02..\xff\xfb\x90\0", FileType::Mp3),
            (b"ID3\x04\0\0\0\0\0\x02..fLaC", FileType::Flac),
            (
                b"ID3\x04\0\0\0\0\0\0ID3\x03\0\0\0\0\0\0fLaC",
                FileType::Flac,
            ),
            (b"ID3\x04\0\0\0\0\0\0\xff\xf1\x50\x80", FileType::Unknown),
            // AAC, layer 2, text in UTF-16, and heads no frame has.
            (b"\xff\xf1\x50\x80", FileType::Unknown),
            (b"\xff\xfd\x90\x00", FileType::Unknown),
            (b"\xff\xfeh\0i\0", FileType::Unknown),
            (b"\xff\xeb\x90\x00", FileType::Unknown),
            (b"\xff\xfb\xf0\x00", FileType::Unknown),
            (b"\xff\xfb\x9c\x00", FileType::Unknown),
            (b"\xff\xfb\x90\x02", FileType::Unknown),
            (b"version 2.00\n", FileType::Mesh),
            (b"<roblox>\n<", FileType::TexturePack),
            (b"<roblox!\x89\xff", FileType::Model),
            (b"\xef\xbb\xbf\n<roblox version=\"4\">", FileType::Model),
            (b"<?xml version=\"1.0\"?>\n<roblox ", FileType::Model),
            (b"\n<!DOCTYPE html><p>", FileType::Page),
            (b"GIF89a", FileType::Gif),
            (b"BM\x46\0\0\0\0\0\0\0", FileType::Bmp),
            // TGA: grey, packed colour, and one known only by its end.
            (
                b"\0\0\x03\0\0\0\0\0\0\0\0\0\x01\0\x01\0\x08\0\x7f",
                FileType::Tga,
            ),
            (
                b"\0\0\x0a\0\0\0\0\0\0\0\0\0\x02\0\x02\0\x20\x08\x83\x01\x02\x03\x04",
                FileType::Tga,
            ),
            (
                b"\0\0\x63..................TRUEVISION-XFILE.\0",
                FileType::Tga,
            ),
            // Too few pixels, and a depth none has.
            (
                b"\0\0\x03\0\0\0\0\0\0\0\0\0\x09\0\x09\0\x08\0\x7f",
                FileType::Unknown,
            ),
            (
                b"\0\0\x02\0\0\0\0\0\0\0\0\0\x01\0\x01\0\x07\0\x7f",
                FileType::Unknown,
            ),
            (b"\xabKTX 20\xbb\r\n\x1a\n", FileType::Texture),
            (b"DDS |\0\0\0", FileType::Texture),
            (b"glTF\x02\0\0\0", FileType::Gltf),
            (
                b"{\"asset\":{\"version\":\"2.0\"},\"meshes\":[]}",
                FileType::Gltf,
            ),
            (b"\0\x01\0\0\0\x0c", FileType::Font),
            (b"OTTO\0", FileType::Font),
            (
                b"{\"name\":\"A\",\"faces\":[{\"assetId\":\"rbxassetid://1\"}]}",
                FileType::FontFamily,
            ),
            (b"\x1a\x45\xdf\xa3\x9f", FileType::Video),
            (b"\0\0\0\x14ftypisom", FileType::Mp4),
            (b"\0\0\0\x08wide\0\0\0\0mdat", FileType::Mp4),
            (b"RIFF\x10\0\0\0AVI LIST", FileType::OtherVideo),
            (b"FLV\x01\x05", FileType::OtherVideo),
            (
                b"OggS\0\x02\0\0\0\0\x01\x2a\x80theora",
                FileType::OtherVideo,
            ),
            (b"hello", FileType::Unknown),
            (b"", FileType::Unknown),
            (b"\xff", FileType::Unknown),
        ] {
            assert_eq!(FileType::of(bytes), file_type, "{bytes:?}");
        }
    }

    #[test]
    fn every_type_an_asset_can_be_has_a_kind_or_says_why_not() {
        use FileType::*;
        for (types, kind) in [
            (&[Png, Jpeg, Gif, Bmp, Tga, Webp][..], Kind::Image),
            (&[Wav, Ogg, Mp3, Flac], Kind::Sound),
            (&[Mesh], Kind::Mesh),
            (&[Model], Kind::Model),
            (&[Font, FontFamily], Kind::Font),
            (&[Video], Kind::Video),
        ] {
            for file_type in types {
                assert_eq!(file_type.packed_as(), Ok(kind), "{file_type}");
                assert!(file_type.extension().is_some());
            }
        }
        for file_type in [
            Texture,
            Fbx,
            Gltf,
            TexturePack,
            Mp4,
            OtherVideo,
            Page,
            Unknown,
        ] {
            assert!(file_type.packed_as().is_err(), "{file_type}");
        }
    }
}
