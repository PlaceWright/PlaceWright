//! A zip of a folder, written with nothing but DEFLATE, stored files and CRC-32: what any
//! operating system's own tools open. Every entry is dated 1980-01-01, so one folder
//! always zips to the same bytes, and a file marked runnable keeps its mode for tools
//! on Linux.

use std::fs::File;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use miniz_oxide::deflate::core::{
    compress_to_output, create_comp_flags_from_zip_params, CompressorOxide, TDEFLFlush, TDEFLStatus,
};
use placewright_assets::disk;
use placewright_pack::image::Effort;

/// One file to put in a zip: its path inside it, with `/`, where it is, how long it is,
/// and whether it is a program to run.
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub len: u64,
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
            let (len, elf) = look(&path).map_err(|error| disk::cannot_read(&path, &error))?;
            let runnable = name.ends_with(".exe") || elf;
            found.push(Entry {
                name,
                path,
                len,
                runnable,
            });
        }
    }
    Ok(())
}

/// How long a file is, and whether it starts as an ELF program does.
fn look(path: &Path) -> io::Result<(u64, bool)> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut start = Vec::new();
    file.take(4).read_to_end(&mut start)?;
    Ok((len, start == b"\x7fELF"))
}

/// How much of a file is compressed to tell whether the rest is worth compressing.
const SAMPLE: usize = 256 * 1024;

/// How much of a file is read at a time.
const CHUNK: usize = 256 * 1024;

/// Whether a file's bytes are stored as they are: a pack is compressed already, and
/// DEFLATE would spend seconds on each hundred megabytes of one to save nothing. A
/// sample from its middle that shrinks by less than a fiftieth says so. The file is left
/// at its start.
fn is_stored(file: &mut File, len: u64) -> io::Result<bool> {
    if len < 4 * SAMPLE as u64 {
        return Ok(false);
    }
    let mut sample = vec![0; SAMPLE];
    file.seek(SeekFrom::Start(len / 2))?;
    file.read_exact(&mut sample)?;
    file.rewind()?;
    let packed = miniz_oxide::deflate::compress_to_vec(&sample, 1);
    Ok(packed.len() * 50 > sample.len() * 49)
}

/// Writes a zip holding `entries`, each compressed with DEFLATE, or stored where that
/// would save nothing; `said` is told each entry, with its place, as it is begun. Files
/// are read and the zip is written a piece at a time. It is written beside `zip` and takes
/// its place once whole, so one that fails leaves what was there.
pub fn write(
    entries: &[Entry],
    zip: &Path,
    effort: Effort,
    said: &mut dyn FnMut(usize, &Entry),
) -> Result<(), String> {
    let mut part = zip.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let written = File::create(&part)
        .map_err(|error| disk::cannot_write(zip, &error))
        .and_then(|file| fill(entries, zip, file, effort, said))
        .and_then(|()| {
            std::fs::rename(&part, zip).map_err(|error| disk::cannot_write(zip, &error))
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

/// Writes the zip's bytes to `file`, which is closed before this returns. `zip` is what an
/// error calls it.
fn fill(
    entries: &[Entry],
    zip: &Path,
    file: File,
    effort: Effort,
    said: &mut dyn FnMut(usize, &Entry),
) -> Result<(), String> {
    let failed = |error: io::Error| disk::cannot_write(zip, &error);
    let level = match effort {
        Effort::Small => 6,
        Effort::Quick | Effort::Bare => 1,
    };
    let mut out = BufWriter::new(file);
    let mut at = 0;
    let mut central = Vec::new();
    for (n, entry) in entries.iter().enumerate() {
        said(n, entry);
        let unread = |error: io::Error| disk::cannot_read(&entry.path, &error);
        let mut from = File::open(&entry.path).map_err(unread)?;
        let stored = is_stored(&mut from, entry.len).map_err(unread)?;
        // DEFLATE, or stored; and the version of zip needed to read it.
        let (method, version) = if stored { (0, 10) } else { (8, 20) };
        let offset = small(at, &entry.name)?;
        let name = entry.name.as_bytes();
        // The local header, its checksum and sizes put in once the file is through.
        let mut header = Vec::new();
        put32(&mut header, 0x0403_4b50);
        put16(&mut header, version);
        put16(&mut header, 0x0800); // the name is UTF-8
        put16(&mut header, method);
        put16(&mut header, 0); // time
        put16(&mut header, 0x21); // date: 1980-01-01
        let sums_at = at + header.len() as u64;
        header.extend_from_slice(&[0; 12]);
        put16(&mut header, name.len() as u16);
        put16(&mut header, 0);
        header.extend_from_slice(name);
        out.write_all(&header).map_err(failed)?;
        let body = match stored {
            true => store(&mut from, &mut out),
            false => deflate(&mut from, &mut out, level),
        };
        let body = body.map_err(|stop| match stop {
            Stop::Read(error) => unread(error),
            Stop::Write(error) => failed(error),
        })?;
        at += header.len() as u64 + body.packed;
        let mut sums = Vec::new();
        put32(&mut sums, body.crc);
        put32(&mut sums, small(body.packed, &entry.name)?);
        put32(&mut sums, small(body.len, &entry.name)?);
        out.seek(SeekFrom::Start(sums_at)).map_err(failed)?;
        out.write_all(&sums).map_err(failed)?;
        out.seek(SeekFrom::Start(at)).map_err(failed)?;
        // Its record in the central directory, made by "Unix" so the mode is read.
        put32(&mut central, 0x0201_4b50);
        put16(&mut central, 0x0314);
        put16(&mut central, version);
        put16(&mut central, 0x0800);
        put16(&mut central, method);
        put16(&mut central, 0);
        put16(&mut central, 0x21);
        central.extend_from_slice(&sums);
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
    let start = small(at, "the zip")?;
    let size = small(central.len() as u64, "the zip")?;
    put32(&mut central, 0x0605_4b50);
    put16(&mut central, 0);
    put16(&mut central, 0);
    let count = u16::try_from(entries.len()).map_err(|_| "too many files to zip".to_owned())?;
    put16(&mut central, count);
    put16(&mut central, count);
    put32(&mut central, size);
    put32(&mut central, start);
    put16(&mut central, 0);
    out.write_all(&central).map_err(failed)?;
    out.flush().map_err(failed)
}

/// What went into a zip of one file.
struct Body {
    crc: u32,
    /// How long the file is, and what the zip holds of it.
    len: u64,
    packed: u64,
}

/// Why a file did not get into a zip: it could not be read, or the zip not written.
enum Stop {
    Read(io::Error),
    Write(io::Error),
}

/// Reads a file to its end, giving each chunk to `each`: its checksum and its length.
fn chunks(
    from: &mut impl Read,
    mut each: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<(u32, u64), Stop> {
    let mut chunk = vec![0; CHUNK];
    let mut crc = crc32fast::Hasher::new();
    let mut len = 0;
    loop {
        let read = match from.read(&mut chunk) {
            Ok(0) => return Ok((crc.finalize(), len)),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(Stop::Read(error)),
        };
        crc.update(&chunk[..read]);
        len += read as u64;
        each(&chunk[..read]).map_err(Stop::Write)?;
    }
}

/// Copies a file into a zip as it is.
fn store(from: &mut impl Read, out: &mut impl Write) -> Result<Body, Stop> {
    let (crc, len) = chunks(from, |chunk| out.write_all(chunk))?;
    Ok(Body {
        crc,
        len,
        packed: len,
    })
}

/// Compresses a file into a zip: to the bytes that compressing it whole would make.
fn deflate(from: &mut impl Read, out: &mut impl Write, level: i32) -> Result<Body, Stop> {
    let mut compressor = CompressorOxide::new(create_comp_flags_from_zip_params(level, 0, 0));
    let mut packed = 0;
    let mut press = |mut bytes: &[u8], flush, until| loop {
        let mut wrote = Ok(());
        let (status, taken) = compress_to_output(&mut compressor, bytes, flush, |made| {
            packed += made.len() as u64;
            wrote = out.write_all(made);
            wrote.is_ok()
        });
        wrote?;
        bytes = &bytes[taken..];
        if status == until && bytes.is_empty() {
            return Ok(());
        }
        if status != TDEFLStatus::Okay {
            return Err(io::Error::other("it could not be compressed"));
        }
    };
    let (crc, len) = chunks(from, |chunk| {
        press(chunk, TDEFLFlush::None, TDEFLStatus::Okay)
    })?;
    press(&[], TDEFLFlush::Finish, TDEFLStatus::Done).map_err(Stop::Write)?;
    Ok(Body { crc, len, packed })
}

/// A size or offset that a zip without its 64-bit extension holds.
fn small(n: u64, what: &str) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| format!("{what} is over 4 GiB, which this zip cannot hold"))
}

fn put16(out: &mut Vec<u8>, n: u16) {
    out.extend_from_slice(&n.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, n: u32) {
    out.extend_from_slice(&n.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes that no compressor shrinks.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        };
        (0..len).map(|_| next()).collect()
    }

    /// A folder of these files for one test, and its entries.
    fn folder(test: &str, files: &[(&str, &[u8])]) -> (PathBuf, Vec<Entry>) {
        let root = std::env::temp_dir().join(format!("placewright-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (name, bytes) in files {
            let path = root.join("in").join(name);
            disk::make_folder(path.parent().unwrap()).unwrap();
            disk::write(&path, bytes).unwrap();
        }
        let entries = entries(&root.join("in"), "Game").unwrap();
        (root, entries)
    }

    /// The two bytes and the four at a place in a zip.
    fn get16(zip: &[u8], at: usize) -> usize {
        usize::from(u16::from_le_bytes([zip[at], zip[at + 1]]))
    }

    fn get32(zip: &[u8], at: usize) -> usize {
        get16(zip, at) | get16(zip, at + 2) << 16
    }

    #[test]
    fn a_zip_holds_each_file_as_it_would_be_compressed_whole() {
        let pack = noise(4 * SAMPLE + 5);
        // Words, noise and a run, over many of the chunks a file is read in.
        let mut mixed = Vec::new();
        for n in 0..60_000_u32 {
            mixed.extend_from_slice(format!("line {} of {n}\n", n % 97).as_bytes());
        }
        mixed.extend_from_slice(&noise(SAMPLE + 77));
        mixed.resize(mixed.len() + 3 * CHUNK, b'a');
        let program = [b"\x7fELF", &noise(9000)[..]].concat();
        let files: [(&str, &[u8]); 5] = [
            ("Game-linux", &program),
            ("Game.pwpack", &pack),
            ("empty", b""),
            ("inner/mixed.dat", &mixed),
            ("readme.txt", b"how to start it"),
        ];
        let (root, entries) = folder("zip-whole", &files);
        for (effort, level) in [(Effort::Small, 6), (Effort::Quick, 1)] {
            let path = root.join("Game.zip");
            let mut said = Vec::new();
            write(&entries, &path, effort, &mut |n, entry| {
                said.push((n, entry.name.clone()));
            })
            .unwrap();
            let zip = std::fs::read(&path).unwrap();
            let end = zip.len() - 22;
            assert_eq!(get32(&zip, end), 0x0605_4b50);
            assert_eq!(get16(&zip, end + 10), files.len());
            let mut record = get32(&zip, end + 16);
            assert_eq!(record + get32(&zip, end + 12), end);
            let mut at = 0;
            for (n, (name, bytes)) in files.iter().enumerate() {
                let name = format!("Game/{name}");
                assert_eq!(said[n], (n, name.clone()));
                let stored = *name == *"Game/Game.pwpack";
                let whole = match stored {
                    true => bytes.to_vec(),
                    false => miniz_oxide::deflate::compress_to_vec(bytes, level),
                };
                assert_eq!(get32(&zip, at), 0x0403_4b50);
                assert_eq!(get16(&zip, at + 8), if stored { 0 } else { 8 }, "{name}");
                assert_eq!(get32(&zip, at + 14), crc32fast::hash(bytes) as usize);
                assert_eq!(get32(&zip, at + 18), whole.len());
                assert_eq!(get32(&zip, at + 22), bytes.len());
                let from = at + 30 + name.len();
                assert_eq!(&zip[at + 30..from], name.as_bytes());
                assert!(zip[from..from + whole.len()] == whole[..], "{name}");
                // Its record says the same, and where it is.
                assert_eq!(get32(&zip, record), 0x0201_4b50);
                assert_eq!(zip[record + 6..record + 28], zip[at + 4..at + 26]);
                let runs = *name == *"Game/Game-linux";
                let mode = if runs { 0o100_755 } else { 0o100_644 };
                assert_eq!(get16(&zip, record + 40), mode);
                assert_eq!(get32(&zip, record + 42), at);
                record += 46 + name.len();
                at = from + whole.len();
            }
            assert_eq!(record, end);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_zip_that_fails_leaves_the_one_that_was_there() {
        let (root, entries) = folder("zip-fails", &[("a", b"one"), ("b", b"two")]);
        let path = root.join("Game.zip");
        disk::write(&path, b"an earlier build's").unwrap();
        let missing = entries[1].path.clone();
        std::fs::remove_file(&missing).unwrap();
        let error = write(&entries, &path, Effort::Quick, &mut |_, _| {}).unwrap_err();
        assert!(
            error.contains(&format!("cannot read `{}`", missing.display())),
            "{error}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"an earlier build's");
        let left = std::fs::read_dir(&root).unwrap().count();
        assert_eq!(left, 2, "the files and the earlier zip");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
