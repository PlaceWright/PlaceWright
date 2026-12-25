//! What a client asks of its game server for its own character: the few things a player
//! does that are the server's to decide.

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID};
use placewright_core::word::{self, Details, Word};
use placewright_core::{DataModel, InstanceId, Value};

use crate::server::Server;

/// One thing asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// The character takes a tool in its hand.
    Equip(InstanceId),
    /// It puts its tools away.
    Unequip,
    /// It drops the tool it holds.
    Drop,
    /// The tool it holds is used.
    Activate(InstanceId),
    /// The tool it holds is no longer used.
    Deactivate(InstanceId),
    /// The vehicle seat it sits in is driven: the throttle and the steering, from -1
    /// to 1.
    Drive([f32; 2]),
    /// It died by its own side's doing.
    Die,
    /// The player says what it chose to look like, as
    /// [`Choice::write`](crate::appearance::choice::Choice::write) has it; nothing if it
    /// has not chosen yet.
    Look(String),
    /// What another part of the engine says to its server side.
    Word(Word),
}

impl Request {
    /// The request as a message carries it: which it is, what it is about, and numbers.
    pub fn parts(&self) -> (u8, Option<InstanceId>, Details) {
        let none = [0.0; 2];
        let (kind, about, numbers) = match *self {
            Request::Equip(tool) => (1, Some(tool), none),
            Request::Unequip => (2, None, none),
            Request::Drop => (3, None, none),
            Request::Activate(tool) => (4, Some(tool), none),
            Request::Deactivate(tool) => (5, Some(tool), none),
            Request::Drive(pedals) => (6, None, pedals),
            Request::Die => (7, None, none),
            Request::Look(ref text) => {
                let details = Details {
                    numbers: Vec::new(),
                    texts: vec![text.clone()],
                };
                return (8, None, details);
            }
            Request::Word(ref word) => return (word.what, word.about, word.details.clone()),
        };
        (kind, about, numbers.into())
    }

    /// The request those parts make, if they make one.
    pub fn from_parts(kind: u8, about: Option<InstanceId>, details: Details) -> Option<Request> {
        if kind >= word::INTERACT {
            return Some(Request::Word(Word {
                what: kind,
                about,
                details,
            }));
        }
        let numbers = [details.number(0), details.number(1)];
        Some(match kind {
            1 => Request::Equip(about?),
            2 => Request::Unequip,
            3 => Request::Drop,
            4 => Request::Activate(about?),
            5 => Request::Deactivate(about?),
            6 => Request::Drive(numbers.map(|n| n.clamp(-1.0, 1.0))),
            7 => Request::Die,
            8 => Request::Look(details.text(0).to_owned()),
            _ => return None,
        })
    }
}

impl Server {
    /// Does what a player's client asks, if the player may: a tool must be the
    /// player's own, in its backpack or its hand, and the character alive.
    pub fn answer(&mut self, model: &mut DataModel, player: InstanceId, request: Request) {
        if let Request::Word(said) = request {
            return word::hear(model, Some(player), said);
        }
        if let Request::Look(text) = request {
            return self.hear_choice(player, text);
        }
        let Some(character) = model.read(player).instance("Character") else {
            return;
        };
        let Ok(Some(humanoid)) = model.find_first_child_of_class(character, HUMANOID) else {
            return;
        };
        if humanoid::state(model, humanoid) == HumanoidState::Dead {
            return;
        }
        match request {
            Request::Equip(tool) => {
                let pack = model.find_first_child_of_class(player, "Backpack");
                let own = matches!((model.parent(tool), pack), (Ok(Some(at)), Ok(Some(pack))) if at == pack);
                if own && model.is_a(tool, crate::tools::CLASS) == Ok(true) {
                    let _ = self.equip(model, character, tool);
                }
            }
            Request::Unequip => self.unequip(model, character),
            Request::Drop => self.drop_tool(model, character),
            Request::Activate(tool) | Request::Deactivate(tool) => {
                if self.held_tool(character) == Some(tool) {
                    self.activate(model, tool, matches!(request, Request::Activate(_)));
                }
            }
            Request::Drive([throttle, steer]) => {
                let seat = humanoid::seat_of(model, humanoid);
                if let Some(seat) = seat.filter(|s| model.is_a(*s, "VehicleSeat") == Ok(true)) {
                    for (name, value) in [("ThrottleFloat", throttle), ("SteerFloat", steer)] {
                        let _ = model.set(seat, name, Value::Number(f64::from(value)));
                    }
                }
            }
            Request::Die => {
                let _ = model.set(humanoid, "Health", Value::Number(0.0));
            }
            Request::Look(_) | Request::Word(_) => {}
        }
    }
}
