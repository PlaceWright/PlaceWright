//! Where the client's content comes from: the game's client pack, read through the
//! loader from disk, over HTTP, or, given none, the engine's own pack made in memory.

use std::time::{Duration, Instant};

use placewright_core::DataModel;
use placewright_pack::{Loader, Side};
use placewright_rig::{bundled, Clip};
use placewright_roles::BUILD_ID;
use placewright_scene::images::ImageFeed;

/// How long the player waits at startup for what its first picture and its scripts
/// need, before it starts and lets the rest fill in.
pub const START_WAIT: Duration = Duration::from_secs(10);

/// How long it waits between two polls meanwhile.
const START_TURN: Duration = Duration::from_millis(2);

/// A loader over the pack at an address (a folder, a `.pwpack` file or an `http://`
/// URL), or over the engine's own pack if there is none.
pub fn open(address: Option<&str>) -> Result<Loader, String> {
    match address {
        Some(address) => {
            let (fetch, location) = placewright_assets::open(address)?;
            Ok(Loader::new(fetch, location)
                .expect_build(BUILD_ID)
                .expect_side(Side::Client))
        }
        None => placewright_assets::built_in(BUILD_ID, Side::Client),
    }
}

/// The default clips from the pack. One that cannot be had is warned of, and the
/// clip compiled into the engine plays in its place.
pub fn clips(loader: &mut Loader, started: Instant) -> Result<Vec<(String, Clip)>, String> {
    for (id, _) in bundled::CLIP_TEXTS {
        loader.request(id);
    }
    let mut clips = Vec::new();
    let until = started.elapsed() + START_WAIT;
    while loader.pending() > 0 && started.elapsed() < until {
        for loaded in loader.poll(started.elapsed().as_secs_f64()) {
            let clip = loaded
                .result
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    let text = String::from_utf8(bytes).map_err(|_| "it is not text".to_owned())?;
                    Clip::parse(&text).map_err(|error| error.to_string())
                });
            match clip {
                Ok(clip) => clips.push((loaded.id, clip)),
                Err(error) => eprintln!(
                    "placewright-player: cannot load the animation `{}`: {error}",
                    loaded.id
                ),
            }
        }
        if let Some(error) = loader.failure() {
            return Err(format!("cannot read the game's files: {error}"));
        }
        std::thread::sleep(START_TURN);
    }
    Ok(clips)
}

/// Asks for the images the client's first picture names and waits, at most
/// [`START_WAIT`], for them to come, as a loading screen would.
pub fn first_images(feed: &mut ImageFeed, model: &DataModel, started: Instant) {
    feed.want(
        &placewright_scene::blocks(model),
        &placewright_scene::lighting(model),
    );
    let until = started.elapsed() + START_WAIT;
    loop {
        for warning in feed.poll(started.elapsed().as_secs_f64()) {
            eprintln!("placewright-player: {warning}");
        }
        if feed.pending() == 0 || started.elapsed() >= until {
            break;
        }
        std::thread::sleep(START_TURN);
    }
}
