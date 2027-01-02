//! The fonts of the player's own system, found as the characters no font of ours has are
//! first needed.
//!
//! The system itself is asked which font it draws a character with, on a thread of its own:
//! DirectWrite on Windows, the font matcher on Android and `fc-match` on Linux. The file is
//! mapped where it is, so only what is drawn is read. Nothing of it is kept or copied.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use placewright_text::{FontWish, SystemFont, SystemFonts};

#[cfg(target_os = "android")]
#[path = "system_fonts/android.rs"]
mod system;
#[cfg(target_os = "linux")]
#[path = "system_fonts/linux.rs"]
mod system;
#[cfg(windows)]
#[path = "system_fonts/windows.rs"]
mod system;

/// A system that is not asked.
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
mod system {
    pub struct Finder;

    impl Finder {
        pub fn new() -> Option<Finder> {
            None
        }

        pub fn find(&self, _: &super::FontWish) -> Option<super::Place> {
            None
        }
    }
}

/// Where a font is, as the system says.
#[derive(Debug)]
struct Place {
    file: PathBuf,
    index: u32,
    weight: u16,
    italic: bool,
}

/// What finds fonts of this system's.
pub fn finder() -> Box<dyn SystemFonts> {
    Box::new(Asked::default())
}

type Answer = (FontWish, Option<SystemFont>);

/// The caller's side of the thread, which starts with the first wish: most players never
/// need it. It ends as this is dropped.
#[derive(Default)]
struct Asked {
    thread: Option<(Sender<FontWish>, Receiver<Answer>)>,
    /// What cannot be looked for, as the thread did not start.
    refused: Vec<Answer>,
}

impl SystemFonts for Asked {
    fn look_for(&mut self, wish: FontWish) {
        if self.thread.is_none() {
            self.thread = start();
        }
        let sent = match &self.thread {
            Some((wishes, _)) => wishes.send(wish).map_err(|unsent| unsent.0),
            None => Err(wish),
        };
        if let Err(wish) = sent {
            self.refused.push((wish, None));
        }
    }

    fn found(&mut self) -> Vec<Answer> {
        let mut found = std::mem::take(&mut self.refused);
        if let Some((_, answers)) = &self.thread {
            found.extend(answers.try_iter());
        }
        found
    }
}

fn start() -> Option<(Sender<FontWish>, Receiver<Answer>)> {
    let (wishes, asked) = channel::<FontWish>();
    let (answers, found) = channel();
    let look = move || {
        let finder = system::Finder::new();
        let mut maps = HashMap::new();
        for wish in asked {
            let place = finder.as_ref().and_then(|finder| finder.find(&wish));
            let font = place.and_then(|place| open(&mut maps, place));
            if answers.send((wish, font)).is_err() {
                return;
            }
        }
    };
    let thread = std::thread::Builder::new().name("system fonts".to_owned());
    match thread.spawn(look) {
        Ok(_) => Some((wishes, found)),
        Err(error) => {
            eprintln!("warning: the system's fonts are not used: {error}");
            None
        }
    }
}

type Mapped = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// Maps a font's file, once however many fonts it holds.
fn open(maps: &mut HashMap<PathBuf, Mapped>, place: Place) -> Option<SystemFont> {
    let name = format!("{}#{}", place.file.display(), place.index);
    let data = match maps.get(&place.file) {
        Some(data) => Arc::clone(data),
        None => {
            let data = map(&place.file).ok()?;
            maps.insert(place.file, Arc::clone(&data));
            data
        }
    };
    Some(SystemFont {
        name,
        data,
        index: place.index,
        weight: place.weight,
        italic: place.italic,
    })
}

#[allow(unsafe_code)]
fn map(file: &Path) -> std::io::Result<Mapped> {
    let file = File::open(file)?;
    // SAFETY: a mapped file must not be cut short while it is read. These are the fonts the
    // system has installed and draws with itself, which are replaced and not written to.
    let map = unsafe { memmap2::Mmap::map(&file)? };
    Ok(Arc::new(map))
}

#[cfg(test)]
mod tests;
