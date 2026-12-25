//! What an expression can be, and why it may be more than what is told.

use std::collections::BTreeSet;
use std::fmt;
use std::rc::Rc;

use placewright_core::{InstanceId, Value};

use crate::asset_refs::ids;
use crate::scripts::follow::At;

/// Where a number is written.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Origin {
    Script(At),
    /// An object's `Value`, or its attribute of that name.
    Object(InstanceId, Option<Rc<str>>),
}

/// What an expression can be.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Val {
    /// A number, or a text that is one, as written.
    Number {
        origin: Origin,
        text: Rc<str>,
        /// It was taken from among other things, with nothing to say it was the one meant.
        guess: bool,
    },
    Text(Rc<str>, Option<At>),
    Table(At),
    Function(At),
    Object(InstanceId),
    /// An object's children, or all under it.
    Children(InstanceId, bool),
}

/// Why something cannot be told without running the game.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    Store,
    Remote,
    Web,
    Typed,
    Arithmetic,
    Parts,
    Argument(Option<String>),
    Event,
    NotSet(String),
    Result(String),
    Property(String),
    NoField(String),
    NoObject(String),
    NoModule,
    Place,
    /// It is `game.PlaceId`: the id of the place the script is in.
    ThisPlace,
    TooLong,
}

impl Why {
    /// Whether it comes from outside the place, whatever is then read from it.
    pub(super) fn is_outside(&self) -> bool {
        matches!(self, Why::Store | Why::Remote | Why::Web | Why::TooLong)
    }

    /// Whether it says more of a field read from it than the field's name does.
    pub(super) fn tells_of_fields(&self) -> bool {
        let of_itself = matches!(self, Why::NoModule | Why::Argument(_) | Why::Event);
        of_itself || self.is_outside()
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Store => f.write_str("the id comes from a data store"),
            Why::Remote => f.write_str("the id comes from a remote event or function"),
            Why::Web => f.write_str("the id comes from the web"),
            Why::Typed => f.write_str("the id is text a player may type"),
            Why::Arithmetic => f.write_str("the id is worked out by arithmetic"),
            Why::Parts => f.write_str("the id is put together from several parts"),
            Why::Argument(Some(name)) => write!(
                f,
                "the id is an argument of the function `{name}`, and no call of it was found"
            ),
            Why::Argument(None) => {
                f.write_str("the id is an argument of a function, and no call of it was found")
            }
            Why::Event => f.write_str("the id is given by an event as the game runs"),
            Why::NotSet(name) => write!(f, "`{name}` is not set in this script"),
            Why::Result(name) => write!(
                f,
                "the id is a result of `{name}`, which is only known as the game runs"
            ),
            Why::Property(name) => write!(
                f,
                "the id is `{name}` of something only known as the game runs"
            ),
            Why::NoField(name) => write!(f, "the table it is read from has no `{name}`"),
            Why::NoObject(name) => write!(f, "the place has no `{name}` where it is looked for"),
            Why::NoModule => f.write_str("the module the id comes from was not found"),
            Why::Place => f.write_str("the id is a place in a list or a count"),
            Why::ThisPlace => f.write_str("the id is the place's own"),
            Why::TooLong => f.write_str("the id goes through more steps than are followed"),
        }
    }
}

/// Everything an expression can be, and why it may be more than that.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub vals: BTreeSet<Val>,
    pub why: BTreeSet<Why>,
}

impl Seen {
    pub(super) fn val(val: Val) -> Seen {
        let mut seen = Seen::default();
        seen.vals.insert(val);
        seen
    }

    pub(super) fn why(why: Why) -> Seen {
        let mut seen = Seen::default();
        seen.why.insert(why);
        seen
    }

    pub(super) fn add(&mut self, other: &Seen) {
        self.vals.extend(other.vals.iter().cloned());
        self.why.extend(other.why.iter().cloned());
    }

    pub fn tables(&self) -> impl Iterator<Item = At> + '_ {
        self.vals.iter().filter_map(|val| match val {
            Val::Table(at) => Some(*at),
            _ => None,
        })
    }

    pub(super) fn functions(&self) -> impl Iterator<Item = At> + '_ {
        self.vals.iter().filter_map(|val| match val {
            Val::Function(at) => Some(*at),
            _ => None,
        })
    }

    pub fn objects(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.vals.iter().filter_map(|val| match val {
            Val::Object(id) => Some(*id),
            _ => None,
        })
    }

    /// Whether it may be `game.PlaceId`.
    pub fn is_this_place(&self) -> bool {
        self.why.contains(&Why::ThisPlace)
    }

    /// The texts it can be, numbers as written, when it can be nothing else.
    pub(super) fn texts(&self) -> Option<Vec<Rc<str>>> {
        let texts: Option<Vec<_>> = self
            .vals
            .iter()
            .map(|val| match val {
                Val::Number { text, .. } | Val::Text(text, _) => Some(text.clone()),
                _ => None,
            })
            .collect();
        texts.filter(|texts| !texts.is_empty() && self.why.is_empty())
    }

    /// Marks every number as a guess.
    pub(super) fn guessed(&self) -> Seen {
        let vals = self.vals.iter().cloned().map(|val| match val {
            Val::Number { origin, text, .. } => Val::Number {
                origin,
                text,
                guess: true,
            },
            other => other,
        });
        Seen {
            vals: vals.collect(),
            why: self.why.clone(),
        }
    }
}

/// Whether a text is a number, and not a word that reads as one, as `Infinity`.
pub(super) fn is_number(text: &str) -> bool {
    text.contains(|c: char| c.is_ascii_digit()) && ids::looks_like_number(text)
}

/// What an object keeps, as a script reads it.
pub(super) fn kept(value: &Value, origin: Origin) -> Seen {
    let text = match value {
        Value::Int(n) => n.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(text) if !is_number(text) => {
            return Seen::val(Val::Text(text.clone(), None));
        }
        Value::String(text) => text.trim().to_owned(),
        _ => return Seen::default(),
    };
    Seen::val(Val::Number {
        origin,
        text: text.into(),
        guess: false,
    })
}
