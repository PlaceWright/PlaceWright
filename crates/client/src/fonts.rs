//! The fonts the interface's words are in, fetched from the game's pack as they are
//! first needed. Until one has come its words take their room and are not drawn.

use std::rc::Rc;

use placewright_pack::Loader;
use placewright_script::Gui;

/// Feeds an interface its fonts.
pub struct FontFeed {
    loader: Loader,
    /// Whether the fonts were told if the pack has some for the characters others lack.
    told: bool,
}

impl FontFeed {
    /// Takes fonts from a loader over the game's pack.
    pub fn new(loader: Loader) -> FontFeed {
        FontFeed {
            loader,
            told: false,
        }
    }

    /// Asks for the fonts first needed since the last call and hands over those that
    /// have come. `now` is the host's clock in seconds. Returns a warning for each that
    /// cannot be had.
    pub fn run(&mut self, gui: &mut Gui, now: f64) -> Vec<String> {
        if let (false, Some(index)) = (self.told, self.loader.index()) {
            self.told = true;
            gui.fonts
                .expect_fallback(|list| index.assets.contains_key(list));
        }
        for id in gui.fonts.take_wanted() {
            self.loader.request(&id);
        }
        let mut warnings = Vec::new();
        for loaded in self.loader.poll(now) {
            let taken = match loaded.result {
                Ok(bytes) => gui.fonts.supply(&loaded.id, Rc::from(&bytes[..])),
                Err(error) => {
                    gui.fonts.refuse(&loaded.id);
                    Err(error.to_string())
                }
            };
            if let Err(error) = taken {
                warnings.push(format!("cannot load the font `{}`: {error}", loaded.id));
            }
        }
        warnings
    }

    /// How many fonts are asked for and have not come.
    pub fn pending(&self) -> usize {
        self.loader.pending()
    }
}
