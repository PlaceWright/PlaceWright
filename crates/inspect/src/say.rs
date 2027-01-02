//! What is asked and answered between a window, the hub and the sides of a game.

use serde::{Deserialize, Serialize};

/// A side of the game, with a tree of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Side {
    /// A game server, by a number that no other has.
    Server(u64),
    /// The client in the window of this player of `dev`, from 1.
    Player(u32),
}

/// A game server as a window lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerSide {
    pub number: u64,
    pub place: u64,
    pub name: String,
}

/// Which instance is asked of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Which {
    /// By the number it has on that side.
    Own(u64),
    /// By the name that both sides know it by.
    Net(u64),
    /// A service, which a side has one of.
    Service(String),
    /// What a client has for itself alone, by where it is there. A server answers with what it
    /// was copied from, if it was.
    Copy(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum What {
    /// The rows of the tree, with the children of the `open` ones. With a `search` it is
    /// those that are called so instead.
    Rows { open: Vec<u64>, search: String },
    /// All that is shown of one instance.
    About(Which),
    /// The remotes that passed after this one.
    Remotes { after: u64 },
}

/// A line of the tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub own: u64,
    pub net: Option<u64>,
    pub depth: u16,
    pub name: String,
    pub class: String,
    pub has_children: bool,
    /// Where it is, in what was searched for.
    pub within: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind {
    Property,
    Attribute,
    Tag,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    pub kind: Kind,
    pub name: String,
    pub words: String,
}

/// An instance as one side has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub own: u64,
    pub net: Option<u64>,
    pub name: String,
    pub class: String,
    pub path: Vec<String>,
    /// What it is under, from the top.
    pub above: Vec<u64>,
    pub properties: Vec<Property>,
    /// The file it came from, which a server alone can say.
    pub file: Option<FromFile>,
}

/// Where an instance came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FromFile {
    /// From the game's folder, where it is in it.
    pub file: String,
    /// What of the file it is, in words, where it is not all of it.
    pub part: String,
}

/// A message of a remote that passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passed {
    pub number: u64,
    /// The server's time, in hundredths of a second.
    pub at: u64,
    pub to_server: bool,
    /// The player at the other end, or none for all of them.
    pub player: Option<String>,
    pub remote: String,
    /// What it is under `remote`: `Own` on the server.
    pub own: Option<u64>,
    pub kind: PassedKind,
    pub args: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PassedKind {
    Fired,
    FiredUnreliably,
    Invoked,
    Returned,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Answer {
    Rows {
        rows: Vec<Row>,
        /// Whether there are more than were given.
        more: bool,
    },
    /// None where that side has no such instance.
    About(Option<Box<About>>),
    Remotes(Vec<Passed>),
    /// There is no such side any more.
    Gone,
}

/// What is done with the whole game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    Pause,
    Resume,
    Step,
}

/// From a window to the hub.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToHub {
    /// The first of all over a connection.
    Player(u32),
    Ask {
        number: u64,
        side: Side,
        what: What,
    },
    Answer {
        number: u64,
        answer: Answer,
    },
    Control(Control),
}

/// How the whole game is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub servers: Vec<ServerSide>,
    pub players: Vec<u32>,
    pub stands: bool,
    /// How many steps it was moved on by while it stood.
    pub steps: u64,
}

/// From the hub to a window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ToWindow {
    State(State),
    /// What another window asks of this one's client.
    Ask {
        number: u64,
        what: What,
    },
    Answer {
        number: u64,
        answer: Answer,
    },
}
