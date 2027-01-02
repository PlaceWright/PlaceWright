//! Which id each place of a game has, worked out from the scripts of its place files
//! alone: nothing is run and nobody is asked.
//!
//! - [`scan`] finds in one place what its scripts say of the ids of places: the ids its
//!   teleports name, the ids `game.PlaceId` is compared with, and the names beside ids;
//! - [`solve()`] weighs that for all the places together and gives each an id, with how
//!   sure it is and why;
//! - [`of_project`] does so for a project, and [`report`] says it in the words `check`
//!   prints, beside the ids the project gives.

mod names;
mod report;
mod scan;
mod solve;

use std::collections::BTreeSet;
use std::fmt;

pub use report::{differs, likely_start, of_project, report, stated_otherwise, untold};
pub(crate) use scan::scan;
pub use solve::{solve, Facts};

use crate::project::LARGEST_ID;

/// What the scripts of one place say of the ids of places.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    /// Each time an id is named.
    pub uses: Vec<IdUse>,
    /// The teleports whose place, or some of whose places, cannot be told.
    pub untold: Vec<Untold>,
    /// Every script of the place, by a hash of its name and source: one that is in several
    /// places says nothing of any one of them.
    pub scripts: BTreeSet<u64>,
}

/// How a script uses an id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum How {
    /// A teleport goes to it, by the method of that name.
    Teleport(&'static str),
    /// `game.PlaceId` is compared with it.
    Compared,
    /// It is in a table `game.PlaceId` is looked up in.
    Listed,
    /// It is only kept under a name that says it is a place's.
    Named,
}

/// An id a script names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct IdUse {
    pub id: u64,
    pub how: How,
    /// The line that uses it, as `Full.Name:line`, or the object that keeps it.
    pub at: String,
    /// The script that uses it, as in [`Evidence::scripts`]; none for an object.
    pub script: Option<u64>,
    /// The names it is kept under, the nearest first.
    pub names: Vec<String>,
    /// Whether it is this id that is meant there, and not one of several.
    pub exact: bool,
    /// The table it is written in, the same for the same script in another place.
    pub table: Option<u64>,
}

/// A teleport whose place cannot be told from the scripts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Untold {
    /// The line, as `Full.Name:line`.
    pub at: String,
    /// The method called.
    pub call: &'static str,
    pub why: String,
    /// Whether some of the ids it may name were found.
    pub some: bool,
}

impl fmt::Display for Untold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let some = if self.some {
            "some of its ids are found; "
        } else {
            ""
        };
        write!(f, "{}: {}: {some}{}", self.at, self.call, self.why)
    }
}

/// How sure a guess is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// No script names the place, so any number of its own does.
    Any,
    /// It fits what is left, or a weak likeness of names.
    Guess,
    /// The places' teleports or their names point to it, and to nothing else.
    Likely,
    /// A script only this place has compares `game.PlaceId` with it.
    Sure,
}

impl fmt::Display for Confidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Confidence::Any => "any number does",
            Confidence::Guess => "a guess",
            Confidence::Likely => "likely",
            Confidence::Sure => "sure",
        })
    }
}

/// The id worked out for one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceGuess {
    /// The id and how sure it is; none when the scripts do not tell it.
    pub id: Option<(u64, Confidence)>,
    /// Why, in one line of plain words.
    pub why: String,
}

/// An id the scripts name that no place was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOver {
    pub id: u64,
    /// The name it is kept under, if one says anything.
    pub name: Option<String>,
    /// Where it is named, each once.
    pub at: Vec<String>,
}

impl fmt::Display for LeftOver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.id)?;
        if let Some(name) = &self.name {
            write!(f, " `{name}`")?;
        }
        const SAID: usize = 3;
        let said = &self.at[..self.at.len().min(SAID)];
        write!(f, " ({}", said.join(", "))?;
        match self.at.len() - said.len() {
            0 => f.write_str(")"),
            more => write!(f, " and {more} more)"),
        }
    }
}

/// What was worked out for all the places of a game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Solution {
    /// One for each place, in their order. No two have the same id.
    pub places: Vec<PlaceGuess>,
    pub left_over: Vec<LeftOver>,
    /// Where the scripts speak against each other.
    pub conflicts: Vec<String>,
}

/// The id of a place a text gives, or why it gives none.
pub fn check_id(text: &str) -> Result<u64, String> {
    let text = text.trim();
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    match text.parse::<u64>() {
        Ok(id) if digits && (1..=LARGEST_ID).contains(&id) => Ok(id),
        _ => Err(format!(
            "a place's id is a whole number from 1 to {LARGEST_ID}"
        )),
    }
}
