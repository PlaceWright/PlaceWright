//! What the client's scripts ask for ahead of need, fetched from the game's pack and kept
//! until whatever shows or plays it asks for it.

use placewright_pack::{Fetches, Loader};

/// Feeds a client what its scripts preload.
pub struct ContentFeed {
    loader: Loader,
}

impl ContentFeed {
    /// Takes assets from a loader over the game's pack, which must report to the
    /// client's [`fetches`](crate::Client::fetches).
    pub fn new(loader: Loader) -> ContentFeed {
        ContentFeed { loader }
    }

    /// Asks for the assets `wanted` and keeps those that have come. `now` is the host's
    /// clock in seconds. Returns a warning for each that cannot be had.
    pub(crate) fn run(&mut self, wanted: Vec<String>, fetches: &Fetches, now: f64) -> Vec<String> {
        for id in wanted {
            self.loader.request(&id);
        }
        let mut warnings = Vec::new();
        for loaded in self.loader.poll(now) {
            match loaded.result {
                Ok(bytes) => fetches.keep(loaded.id, bytes),
                Err(error) => {
                    warnings.push(format!("cannot load the asset `{}`: {error}", loaded.id));
                }
            }
        }
        warnings
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use placewright_pack::{Kind, Location, MemoryFetch, PackBuilder, Side};
    use placewright_script::OutputLevel;
    use placewright_transport::{Connector, LoopbackNetwork};

    use super::*;
    use crate::Client;

    #[test]
    fn a_script_preloads_from_the_games_pack() {
        let network = LoopbackNetwork::new();
        let _listener = network.listen("game").unwrap();
        let connection = network.connector().connect("game").unwrap();
        let lines = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&lines);
        let said = move |_: OutputLevel, text: &str| sink.borrow_mut().push(text.to_owned());
        let mut client = Client::new(connection, said, || 0.0).unwrap();
        let mut pack = PackBuilder::new();
        pack.add("placewright://a", Kind::Image, vec![1, 2, 3]);
        let pack = pack.build("b", Side::Client.into()).unwrap();
        let loader = || {
            let mut fetch = MemoryFetch::new();
            fetch.insert_folder("p", pack.folder());
            Loader::new(Box::new(fetch), Location::Folder("p".to_owned()))
        };
        let shown = loader().report_to(client.fetches());
        client.set_content(ContentFeed::new(loader().report_to(client.fetches())));
        client.runtime.run_source(
            "Test",
            "game:GetService('ContentProvider'):PreloadAsync({'placewright://a', 'placewright://b'},
                function(id, status) print(id, status.Name) end)
            print('done')",
        );
        client.load_content();
        client.runtime.step(0.02);
        assert_eq!(
            lines.borrow()[..],
            [
                "client: cannot load the asset `placewright://b`: the game's files hold no such asset",
                "placewright://b Failure",
                "placewright://a Success",
                "done",
            ]
        );
        // What shows it has it without a fetch.
        let mut shown = shown;
        shown.request("placewright://a");
        assert_eq!(shown.poll(0.0)[0].result, Ok(vec![1, 2, 3]));
    }
}
