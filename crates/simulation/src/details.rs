//! What a game's pack says of its assets, bundles, places and people, brought to a
//! runtime as it starts, on a game server and on a client alike.

use placewright_pack::{ids, Loader};
use placewright_script::Runtime;

/// Brings a runtime the list its pack has.
#[derive(Default)]
pub struct DetailFeed {
    loader: Option<Loader>,
    /// Whether the runtime was given it, or told that there is none.
    given: bool,
}

impl DetailFeed {
    /// Takes the list from a loader over the game's pack. The default feed has none.
    pub fn new(mut loader: Loader) -> DetailFeed {
        loader.request(ids::DETAILS);
        DetailFeed {
            loader: Some(loader),
            given: false,
        }
    }

    /// Hands the list over once it has come. `now` is the host's clock in seconds.
    pub fn run(&mut self, runtime: &Runtime, now: f64) {
        if self.given {
            return;
        }
        let list = match &mut self.loader {
            None => None,
            Some(loader) => match loader.poll(now).pop() {
                None => return,
                Some(loaded) => loaded.result.ok(),
            },
        };
        self.given = true;
        self.loader = None;
        runtime.details_loaded(list.as_deref());
    }
}
