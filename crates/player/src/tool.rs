//! What a program made of this library adds to a game that it plays from its source, as the
//! [inspector](../../inspect) does. `placewright-player` itself adds [nothing](Tools::default),
//! and a game from a pack is given nothing whichever program plays it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use placewright_core::InstanceId;
use placewright_native::clock::GameClock;
use placewright_project::{Alone, Source};
use placewright_roles::PlaceId;
use placewright_script::{InputEvent, Runtime};

use crate::client::Client;
use crate::host::Beside;

/// A game server that has started, as [`Tools::servers`] is told of it.
pub struct Started<'a> {
    pub place: PlaceId,
    pub alone: &'a Alone,
    /// The file the whole place is in, where it is no project, and all that was in it.
    pub file: Option<(&'a Path, HashSet<InstanceId>)>,
    /// Where each of its instances came from. Empty for a place file.
    pub sources: HashMap<InstanceId, Source>,
    /// The number each had where the place was [copied](placewright_project::Copying), if it
    /// is played from a copy.
    pub numbers: HashMap<InstanceId, u64>,
    /// The clock it runs by.
    pub clock: &'a GameClock,
}

/// What is beside each game server. It is called on the server's own thread, and what it makes
/// stays there.
pub trait OfServers: Send + Sync {
    /// Before any script of the server starts, which runs the place of this name by `clock`.
    fn before(&self, _runtime: &Runtime, _place: &str, _clock: &GameClock) {}

    /// Makes what has a look at the server each turn.
    fn started(&self, started: Started<'_>) -> Box<dyn Beside>;
}

pub type ServerTool = Arc<dyn OfServers>;

/// What is beside the game in its window.
pub trait WindowTool {
    /// Before any script of a client starts, which runs by `clock`: once for each game server
    /// that the player is in.
    fn before(&mut self, _runtime: &Runtime, _clock: &GameClock) {}

    /// Each frame of the game, shown or not.
    fn turn(&mut self, client: &Client, clock: &GameClock);

    /// Whether an input is the tool's own and not the game's to hear. `pointer` is where the
    /// mouse is, in the layout's points.
    fn takes(&mut self, event: &InputEvent, pointer: [f32; 2]) -> bool;

    /// Whether it is shown.
    fn is_open(&self) -> bool;

    /// Whether the pointer is the tool's, and the game may not hold it.
    fn has_pointer(&self) -> bool;

    /// Draws it over the game, which it is asked to only while it is open. `dark` is whether
    /// the system shows its programs dark.
    fn show(&mut self, ui: &mut egui::Ui, client: &Client, clock: &GameClock, dark: bool);
}

/// The one of a window, which the game and what draws it share.
pub(crate) type Shared = Rc<RefCell<Box<dyn WindowTool>>>;

/// Where among several windows side by side one is: its number from 0, and how many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub number: u32,
    pub of: u32,
}

/// What one program adds to the games it plays from their source.
#[derive(Default)]
pub struct Tools {
    pub servers: Option<ServerTool>,
    pub window: Option<Box<dyn WindowTool>>,
    /// The join code of a process of the same game that has its servers, for one more player.
    pub join: Option<String>,
    /// Which of the game's players on this computer this one is, from 1. Each keeps what is
    /// theirs in a folder of their own, beside what the game saves.
    pub player: Option<u32>,
    /// What the window is called, if not as usual.
    pub title: Option<String>,
    pub tile: Option<Tile>,
    /// How much longer a message takes to the server and back, where the server is here.
    pub lag: Duration,
}

impl Tools {
    /// Those a game gets: none where it does not come `from_source`, as one that is built has
    /// no tool beside it whatever program plays it.
    pub(crate) fn for_source(self, from_source: bool) -> Tools {
        match from_source {
            true => self,
            false => Tools::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_built_game_is_given_no_tool() {
        struct Never;
        impl OfServers for Never {
            fn started(&self, _: Started<'_>) -> Box<dyn Beside> {
                unreachable!()
            }
        }
        let tools = || Tools {
            servers: Some(Arc::new(Never)),
            join: Some("code".to_owned()),
            lag: Duration::from_secs(1),
            ..Tools::default()
        };
        assert!(tools().for_source(true).servers.is_some());
        let none = tools().for_source(false);
        assert!(none.servers.is_none() && none.window.is_none() && none.join.is_none());
        assert!(none.lag.is_zero());
    }
}
