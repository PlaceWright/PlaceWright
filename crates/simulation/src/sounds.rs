//! How long the sounds and the videos of a game are, for its server: that plays none, and
//! its pack holds none, but what its scripts play is to end there when it does for the
//! players.

use std::collections::HashMap;

use placewright_core::value::asset::canonical;
use placewright_core::video::{self, Facts};
use placewright_pack::{ids, Loader};
use placewright_script::Runtime;
use placewright_sound::read_lengths;

/// Brings a server's runtime the list its pack has.
#[derive(Default)]
pub struct SoundLengths {
    /// Until the list has come.
    loader: Option<Loader>,
    /// The videos, by content id, once it has.
    videos: Option<HashMap<String, Facts>>,
}

impl SoundLengths {
    /// Takes the list from a loader over the server's pack.
    pub fn new(mut loader: Loader) -> SoundLengths {
        loader.request(ids::SOUND_LENGTHS);
        SoundLengths {
            loader: Some(loader),
            videos: None,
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
        let mut videos = HashMap::new();
        if let Ok(bytes) = loaded.result {
            for (name, seconds) in read_lengths(&bytes) {
                let Some((content, size)) = video::from_list(&name) else {
                    runtime.sound_loaded(&name, seconds);
                    continue;
                };
                let facts = Facts {
                    seconds,
                    size,
                    sounds: false,
                };
                videos.insert(canonical(content), facts);
            }
        }
        self.videos = Some(videos);
    }

    /// Has the runtime's `VideoPlayer`s go on by so many seconds. One that is not in the
    /// list cannot be had.
    pub fn play_videos(&self, runtime: &Runtime, passed: f64) {
        runtime.play_videos(passed, &mut |content| {
            let videos = self.videos.as_ref()?;
            Some(videos.get(content).copied().ok_or(()))
        });
    }
}
