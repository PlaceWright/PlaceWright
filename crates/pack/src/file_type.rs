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
    Webp,
    Wav,
    Ogg,
    Mp3,
    Flac,
    Mesh,
    Fbx,
    /// A model file, binary or XML: a model, a module or an animation.
    Model,
    /// The list of a surface appearance's images, which its other properties name too.
    TexturePack,
    Font,
    Video,
    /// A web page, which is never an asset.
    Page,
    Unknown,
}

impl FileType {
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
        } else if starts(b"OggS") {
            FileType::Ogg
        } else if starts(b"fLaC") {
            FileType::Flac
        } else if starts(b"<roblox>") {
            FileType::TexturePack
        } else if starts(b"<roblox") {
            FileType::Model
        } else if starts(b"version ") && bytes.get(8).is_some_and(u8::is_ascii_digit) {
            FileType::Mesh
        } else if starts(b"Kaydara FBX") {
            FileType::Fbx
        } else if starts(b"\0\x01\0\0") || starts(b"OTTO") {
            FileType::Font
        } else if starts(b"\x1a\x45\xdf\xa3") || holds(4, b"ftyp") {
            FileType::Video
        } else if text("<!doctype html") || text("<html") {
            FileType::Page
        } else if starts(b"ID3")
            || matches!(bytes, [0xff, second, third, ..]
                if second & 0xe6 == 0xe2 && third & 0xf0 != 0xf0)
        {
            FileType::Mp3
        } else if starts(b"BM") && holds(6, &[0; 4]) {
            FileType::Bmp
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
            FileType::Webp => "webp",
            FileType::Wav => "wav",
            FileType::Ogg => "ogg",
            FileType::Mp3 => "mp3",
            FileType::Flac => "flac",
            FileType::Mesh => "mesh",
            FileType::Fbx => "fbx",
            FileType::Model => "rbxm",
            FileType::TexturePack => "xml",
            FileType::Font => "ttf",
            FileType::Video => "webm",
            FileType::Page => "html",
            FileType::Unknown => return None,
        })
    }

    /// The kind of pack asset the engine reads a file of this type as, or why it reads
    /// none.
    pub fn packed_as(self) -> Result<Kind, &'static str> {
        match self {
            FileType::Png | FileType::Jpeg => Ok(Kind::Image),
            FileType::Wav => Ok(Kind::Sound),
            FileType::Gif | FileType::Bmp | FileType::Webp => {
                Err("the engine draws PNG and JPEG images alone. Save it as a PNG to use it")
            }
            FileType::Ogg | FileType::Mp3 | FileType::Flac => {
                Err("the engine plays WAV sounds alone. Save it as a WAV to use it")
            }
            FileType::Mesh => Ok(Kind::Mesh),
            FileType::Fbx => Err("the engine reads mesh files, not models as they are made"),
            FileType::Model => {
                Err("the engine loads no models, modules or animations by asset id yet")
            }
            FileType::TexturePack => {
                Err("it only lists the images of a surface, which the place names one by one")
            }
            FileType::Font => Err("the engine draws text in its own fonts alone"),
            FileType::Video => Err("the engine plays no video"),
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
            FileType::Webp => "WebP image",
            FileType::Wav => "WAV sound",
            FileType::Ogg => "Ogg sound",
            FileType::Mp3 => "MP3 sound",
            FileType::Flac => "FLAC sound",
            FileType::Mesh => "mesh",
            FileType::Fbx => "FBX model",
            FileType::Model => "model file",
            FileType::TexturePack => "list of a surface's images",
            FileType::Font => "font",
            FileType::Video => "video",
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
            (b"version 2.00\n", FileType::Mesh),
            (b"<roblox>\n<", FileType::TexturePack),
            (b"<roblox!\x89\xff", FileType::Model),
            (b"\n<!DOCTYPE html><p>", FileType::Page),
            (b"hello", FileType::Unknown),
            (b"", FileType::Unknown),
            (b"\xff", FileType::Unknown),
        ] {
            assert_eq!(FileType::of(bytes), file_type, "{bytes:?}");
        }
    }
}
