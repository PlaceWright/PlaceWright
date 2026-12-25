//! A zip of a folder, written with nothing but DEFLATE and CRC-32: what any
//! operating system's own tools open. Every entry is dated 1980-01-01, so one folder
//! always zips to the same bytes, and a file marked runnable keeps its mode for tools
//! on Linux.

use std::path::Path;

use placewright_assets::disk;
use placewright_pack::image::Effort;

/// One file to put in a zip: its path inside it, with `/`, its bytes, and whether it
/// is a program to run.
pub struct Entry {
    pub name: String,
    pub bytes: Vec<u8>,
    pub runnable: bool,
}

/// The entries of every file under `folder`, named from `prefix`, sorted by name.
/// A file is runnable if it ends `.exe` or has no extension and starts with the
/// four bytes of an ELF program.
pub fn entries(folder: &Path, prefix: &str) -> Result<Vec<Entry>, String> {
    let mut found = Vec::new();
    walk(folder, prefix, &mut found)?;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

fn walk(folder: &Path, prefix: &str, found: &mut Vec<Entry>) -> Result<(), String> {
    let failed = |error| disk::cannot_read(folder, &error);
    for item in std::fs::read_dir(folder).map_err(failed)? {
        let item = item.map_err(failed)?;
        let path = item.path();
        let name = format!("{prefix}/{}", item.file_name().to_string_lossy());
        if path.is_dir() {
            walk(&path, &name, found)?;
        } else {
            let bytes = disk::read(&path)?;
            let runnable = name.ends_with(".exe") || bytes.starts_with(b"\x7fELF");
            found.push(Entry {
                name,
                bytes,
                runnable,
            });
        }
    }
    Ok(())
}

/// The bytes of a zip holding `entries`, each compressed with DEFLATE.
pub fn write(entries: &[Entry], effort: Effort) -> Result<Vec<u8>, String> {
    let level = match effort {
        Effort::Small => 6,
        Effort::Quick => 1,
    };
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let packed = miniz_oxide::deflate::compress_to_vec(&entry.bytes, level);
        let crc = crc32fast::hash(&entry.bytes);
        let offset = small(out.len(), &entry.name)?;
        let name = entry.name.as_bytes();
        let sizes = [
            small(packed.len(), &entry.name)?,
            small(entry.bytes.len(), &entry.name)?,
        ];
        // The local header.
        put32(&mut out, 0x0403_4b50);
        put16(&mut out, 20); // version needed: 2.0, for DEFLATE
        put16(&mut out, 0x0800); // the name is UTF-8
        put16(&mut out, 8); // DEFLATE
        put16(&mut out, 0); // time
        put16(&mut out, 0x21); // date: 1980-01-01
        put32(&mut out, crc);
        put32(&mut out, sizes[0]);
        put32(&mut out, sizes[1]);
        put16(&mut out, name.len() as u16);
        put16(&mut out, 0);
        out.extend_from_slice(name);
        out.extend_from_slice(&packed);
        // Its record in the central directory, made by "Unix" so the mode is read.
        put32(&mut central, 0x0201_4b50);
        put16(&mut central, 0x0314);
        put16(&mut central, 20);
        put16(&mut central, 0x0800);
        put16(&mut central, 8);
        put16(&mut central, 0);
        put16(&mut central, 0x21);
        put32(&mut central, crc);
        put32(&mut central, sizes[0]);
        put32(&mut central, sizes[1]);
        put16(&mut central, name.len() as u16);
        put16(&mut central, 0); // extra
        put16(&mut central, 0); // comment
        put16(&mut central, 0); // disk
        put16(&mut central, 0); // internal attributes
        let mode: u32 = if entry.runnable { 0o100_755 } else { 0o100_644 };
        put32(&mut central, mode << 16);
        put32(&mut central, offset);
        central.extend_from_slice(name);
    }
    let start = small(out.len(), "the zip")?;
    let size = small(central.len(), "the zip")?;
    out.extend_from_slice(&central);
    put32(&mut out, 0x0605_4b50);
    put16(&mut out, 0);
    put16(&mut out, 0);
    let count = u16::try_from(entries.len()).map_err(|_| "too many files to zip".to_owned())?;
    put16(&mut out, count);
    put16(&mut out, count);
    put32(&mut out, size);
    put32(&mut out, start);
    put16(&mut out, 0);
    Ok(out)
}

/// A size or offset that a zip without its 64-bit extension holds.
fn small(n: usize, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("{what} is over 4 GiB, which this zip cannot hold"))
}

fn put16(out: &mut Vec<u8>, n: u16) {
    out.extend_from_slice(&n.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, n: u32) {
    out.extend_from_slice(&n.to_le_bytes());
}
