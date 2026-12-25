//! How long the sounds of a game are, for its server: that plays none, and its pack
//! holds none, but what its scripts play is to end there when it does for the players.

use placewright_pack::{ids, Loader};
use placewright_script::Runtime;
use placewright_sound::read_lengths;

/// Brings a server's runtime the list its pack has.
#[derive(Default)]
pub struct SoundLengths {
    /// Until the list has come.
    loader: Option<Loader>,
}

impl SoundLengths {
    /// Takes the list from a loader over the server's pack.
    pub fn new(mut loader: Loader) -> SoundLengths {
        loader.request(ids::SOUND_LENGTHS);
        SoundLengths {
            loader: Some(loader),
        }
    }

    /// Hands the list over once it has come. `now` is the host's clock in seconds.
    pub fn run(&mut self, runtime: &Runtime, now: f64) {
        let Some(loader) = &mut self.loader else {
            return;
        };
        let Some(loaded) = loader.poll(now).pop() else {
            return;
        };
        self.loader = None;
        // Without a list, sounds play there and never end.
        if let Ok(bytes) = loaded.result {
            for (content, seconds) in read_lengths(&bytes) {
                runtime.sound_loaded(&content, seconds);
            }
        }
    }
}
