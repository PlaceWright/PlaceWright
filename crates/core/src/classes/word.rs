//! What the engine's own parts on one side say to their other side, beside the tree and
//! the remotes of scripts: a player's click on a detector, a line of chat.
//!
//! Each side keeps two lists with its tree. What is to be said to a player's other side
//! waits with that `Player`; what was heard waits with `Players` until whoever the word is
//! for takes it. The host carries the one to the other.

use std::cell::RefCell;
use std::rc::Rc;

use crate::tree::datamodel::DataModel;
use crate::InstanceId;

/// The most numbers and texts a word holds, and the most bytes in one text.
pub const MOST_NUMBERS: usize = 64;
pub const MOST_TEXTS: usize = 8;
pub const MOST_BYTES: usize = 8192;

/// How many words of one player wait to be heard; more are dropped.
const MOST_WAITING: usize = 256;

/// The kinds of word: the first of each part of the engine that has some. Those before
/// are what a player asks for its own character.
pub const INTERACT: u8 = 32;
pub const CHAT: u8 = 64;

/// The numbers and the texts of a word.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub numbers: Vec<f32>,
    pub texts: Vec<String>,
}

impl<const N: usize> From<[f32; N]> for Details {
    fn from(numbers: [f32; N]) -> Details {
        Details {
            numbers: numbers.to_vec(),
            texts: Vec::new(),
        }
    }
}

impl Details {
    /// A number, or 0 for one that is not there or is none.
    pub fn number(&self, at: usize) -> f32 {
        self.numbers
            .get(at)
            .copied()
            .filter(|n| n.is_finite())
            .unwrap_or(0.0)
    }

    pub fn text(&self, at: usize) -> &str {
        self.texts.get(at).map_or("", String::as_str)
    }
}

/// One thing said.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub what: u8,
    /// The instance it is about, if it is about one.
    pub about: Option<InstanceId>,
    pub details: Details,
}

/// What waits to be said to the other side of one player: on a server to the player's
/// client, on a client to the server.
#[derive(Debug, Default)]
struct Outbox(RefCell<Vec<Word>>);

/// What was heard: on a server with the player who said it, on a client with none.
#[derive(Debug, Default)]
struct Inbox(RefCell<Vec<(Option<InstanceId>, Word)>>);

/// Says something to a player's other side.
pub fn say(model: &DataModel, player: InstanceId, word: Word) {
    if let Ok(outbox) = model.attached::<Outbox>(player) {
        outbox.0.borrow_mut().push(word);
    }
}

/// Takes what is to be said to a player's other side.
pub fn take_said(model: &DataModel, player: InstanceId) -> Vec<Word> {
    let outbox = model.attached::<Outbox>(player);
    outbox.map_or(Vec::new(), |outbox| outbox.0.take())
}

fn inbox(model: &DataModel) -> Option<Rc<Inbox>> {
    model.attached(model.service("Players")?).ok()
}

/// Keeps what was heard for whoever it is for.
pub fn hear(model: &DataModel, from: Option<InstanceId>, word: Word) {
    let Some(inbox) = inbox(model) else {
        return;
    };
    let mut heard = inbox.0.borrow_mut();
    let waiting = heard.iter().filter(|(who, _)| *who == from).count();
    if from.is_none() || waiting < MOST_WAITING {
        heard.push((from, word));
    }
}

/// Takes the words heard whose kind `mine` says is the caller's, in order.
pub fn take_heard(model: &DataModel, mine: impl Fn(u8) -> bool) -> Vec<(Option<InstanceId>, Word)> {
    let Some(inbox) = inbox(model) else {
        return Vec::new();
    };
    let all = inbox.0.take();
    let (taken, left) = all.into_iter().partition(|(_, word)| mine(word.what));
    *inbox.0.borrow_mut() = left;
    taken
}
