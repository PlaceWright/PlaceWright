//! How long a sound file is, found without reading its samples: a game server plays no
//! sound, but its scripts are told when one has ended. Also the list a server's pack has
//! of them.

use nanomp3::VbrTag;

use crate::mp3;
use crate::ogg::Ogg;
use crate::read;

/// How long the sound in a file is, in seconds.
pub fn seconds(bytes: &[u8]) -> Result<f64, String> {
    let known = if bytes.starts_with(b"OggS") {
        of_ogg(bytes)?
    } else if mp3::is(bytes) {
        of_mp3(bytes)
    } else {
        None
    };
    match known {
        Some(seconds) => Ok(seconds),
        None => Ok(read(bytes)?.seconds()),
    }
}

/// The last page of an Ogg file says how many frames there are up to its end.
fn of_ogg(bytes: &[u8]) -> Result<Option<f64>, String> {
    let rate = Ogg::open(bytes.to_vec())?.rate();
    let last = bytes.windows(4).rposition(|four| four == b"OggS");
    let end = last.and_then(|at| bytes.get(at + 6..at + 14));
    let frames = end.map(|end| i64::from_le_bytes(std::array::from_fn(|i| end[i])));
    // A file whose last page ends no packet says less than nothing.
    let frames = frames.filter(|frames| *frames > 0);
    Ok(frames.map(|frames| frames as f64 / f64::from(rate)))
}

/// Every frame of an MP3 file says how long it is.
fn of_mp3(bytes: &[u8]) -> Option<f64> {
    let mut samples = 0;
    let mut added = 0;
    let mut rate = 0;
    for frame in nanomp3::frames(bytes) {
        if let Some(tag) = VbrTag::parse(frame.data).filter(|_| rate == 0) {
            let (delay, padding) = tag.encoder_delay_padding.unwrap_or_default();
            added = usize::from(delay) + usize::from(padding);
        } else {
            samples += mp3::samples_at(frame.sample_rate);
        }
        rate = frame.sample_rate;
    }
    let left = samples.checked_sub(added)?;
    (left > 0).then(|| left as f64 / f64::from(rate))
}

/// Sounds by content id, each with its seconds, as a server's pack has them: a line each.
pub fn write_lengths(lengths: &[(String, f64)]) -> Vec<u8> {
    let lines = lengths
        .iter()
        .map(|(id, seconds)| format!("{seconds} {id}\n"));
    lines.collect::<String>().into_bytes()
}

/// The sounds [`write_lengths`] wrote. A line that is none is passed over.
pub fn read_lengths(bytes: &[u8]) -> Vec<(String, f64)> {
    let text = String::from_utf8_lossy(bytes);
    let line = |line: &str| {
        let (seconds, id) = line.split_once(' ')?;
        Some((id.to_owned(), seconds.parse().ok()?))
    };
    text.lines().filter_map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_is_that_of_the_clip_read() {
        for bytes in [
            crate::DEATH_WAV,
            include_bytes!("../tests/death.ogg"),
            include_bytes!("../tests/death.mp3"),
            include_bytes!("../tests/surround.ogg"),
        ] {
            let (told, read) = (seconds(bytes).unwrap(), read(bytes).unwrap().seconds());
            assert!((told - read).abs() < 0.03, "{told} {read}");
        }
        assert!(seconds(b"no sound").is_err());
    }

    #[test]
    fn a_list_of_lengths_reads_as_it_was_written() {
        let list = [("a b".to_owned(), 1.5), ("c".to_owned(), 0.1)];
        assert_eq!(read_lengths(&write_lengths(&list)), list);
        assert!(read_lengths(b"\xff\n\nx y\n").is_empty());
    }
}
