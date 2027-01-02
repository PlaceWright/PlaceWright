//! What the game's server and the editor say to each other.

use placewright_replication::{snapshot, Change, NetId, ToClient};
use serde::{Deserialize, Serialize};

/// Where something in the running game came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    /// The place: the instance that had this number where the place was copied.
    Place(u64),
    /// A script, by the name its errors have, and the line that made it or what it is in.
    Script(String, usize),
    /// A person, in the editor, as the game ran.
    Hand,
}

/// A name that the editor gives what was made in it, until the server has one for it.
pub(crate) const MADE_HERE: u64 = 1 << 63;

#[derive(Debug, PartialEq)]
pub(crate) enum ToEditor {
    /// Changes, as the frames that carry them. They take in what the editor had sent by then:
    /// all up to its list of this number. The last of the first list is `ready`.
    Changes {
        taken: u64,
        ready: bool,
        frame: Vec<u8>,
    },
    /// Where new instances came from. Of those that are not said, the engine made them.
    Origins(Vec<(u64, Origin)>),
    /// The server's name for what the editor made.
    Named { here: u64, name: u64 },
    /// The end of what is told at one time: no more comes before the editor says it was heard.
    Over,
    /// Something the editor asked for could not be done.
    Refused(String),
}

#[derive(Debug, PartialEq)]
pub(crate) enum ToGame {
    /// What a person did, as frames.
    Changes { number: u64, frames: Vec<u8> },
    /// What came last was taken in.
    Heard,
}

fn with(kind: u8, numbers: &[u64], rest: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind];
    for number in numbers {
        bytes.extend(number.to_le_bytes());
    }
    bytes.extend(rest);
    bytes
}

/// The first number of some bytes, and what is after it.
fn number(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (number, rest) = bytes.split_first_chunk::<8>()?;
    Some((u64::from_le_bytes(*number), rest))
}

impl ToEditor {
    pub fn write(&self) -> Vec<u8> {
        match self {
            ToEditor::Changes {
                taken,
                ready,
                frame,
            } => with(0, &[*taken, u64::from(*ready)], frame),
            ToEditor::Origins(all) => {
                with(1, &[], &serde_json::json!(all).to_string().into_bytes())
            }
            ToEditor::Named { here, name } => with(2, &[*here, *name], &[]),
            ToEditor::Over => with(3, &[], &[]),
            ToEditor::Refused(why) => with(4, &[], why.as_bytes()),
        }
    }

    pub fn read(bytes: &[u8]) -> Option<ToEditor> {
        let (kind, rest) = bytes.split_first()?;
        Some(match kind {
            0 => {
                let (taken, rest) = number(rest)?;
                let (ready, frame) = number(rest)?;
                ToEditor::Changes {
                    taken,
                    ready: ready != 0,
                    frame: frame.to_vec(),
                }
            }
            1 => ToEditor::Origins(serde_json::from_slice(rest).ok()?),
            2 => {
                let (here, rest) = number(rest)?;
                let (name, _) = number(rest)?;
                ToEditor::Named { here, name }
            }
            3 => ToEditor::Over,
            4 => ToEditor::Refused(String::from_utf8_lossy(rest).into_owned()),
            _ => return None,
        })
    }
}

impl ToGame {
    pub fn write(&self) -> Vec<u8> {
        match self {
            ToGame::Changes { number, frames } => with(0, &[*number], frames),
            ToGame::Heard => with(1, &[], &[]),
        }
    }

    pub fn read(bytes: &[u8]) -> Option<ToGame> {
        let (kind, rest) = bytes.split_first()?;
        Some(match kind {
            0 => {
                let (number, frames) = number(rest)?;
                ToGame::Changes {
                    number,
                    frames: frames.to_vec(),
                }
            }
            1 => ToGame::Heard,
            _ => return None,
        })
    }
}

/// Changes as the frames that carry them.
pub(crate) fn frames(changes: Vec<Change>) -> Result<Vec<Vec<u8>>, String> {
    let messages = ToClient::batches(changes).into_iter();
    let frames = messages.map(|message| placewright_transport::encode(&message));
    let frames: Result<_, _> = frames.collect();
    frames.map_err(|why| why.to_string())
}

/// The changes that frames carry.
pub(crate) fn changes(frames: &[u8]) -> Result<Vec<Change>, String> {
    snapshot::read(frames).map_err(|why| why.to_string())
}

/// What a change is to, and the property it is of: where something is counts as one.
pub(crate) fn about(change: &Change) -> Option<(NetId, &str)> {
    match change {
        Change::Set { id, property, .. } => Some((*id, property)),
        Change::Parent { id, .. } | Change::Remove { id } => Some((*id, "Parent")),
        _ => None,
    }
}
