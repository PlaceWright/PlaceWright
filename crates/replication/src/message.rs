//! The messages of a game connection: what a game server tells a client, and what a
//! client tells its game server.

use placewright_core::value::CFrame;
use placewright_transport::{FrameError, Message, Reader, Writer};

use crate::wire::{read_cframe, read_value, write_cframe, write_value, NetId, WireValue};

/// The most changes one message carries. A longer list crosses as several messages.
pub const MAX_CHANGES: usize = 1024;

/// One change to the client's copy of the tree. A client applies them in the order
/// they arrive.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// A service: the child of the root with that class, made if it is not there.
    Service { id: NetId, class: String },
    /// A new instance of a class, with no parent yet.
    Create { id: NetId, class: String },
    /// A property takes a value. `Name` is a property here.
    Set {
        id: NetId,
        property: String,
        value: WireValue,
    },
    /// An instance moves under another.
    Parent { id: NetId, parent: NetId },
    /// An instance is gone, and everything under it.
    Remove { id: NetId },
}

/// From a game server to a client.
#[derive(Clone, Debug, PartialEq)]
pub enum ToClient {
    /// Changes to apply in order. A list is whole once a message with `last` set has
    /// arrived; a client applies nothing of it before then.
    Changes { changes: Vec<Change>, last: bool },
    /// Which `Player` is the client's own.
    LocalPlayer { player: NetId },
}

/// From a client to its game server.
#[derive(Clone, Debug, PartialEq)]
pub enum ToServer {
    /// The first message: who is joining.
    Join {
        name: String,
        display_name: String,
        user_id: i64,
    },
    /// Where the client's simulation has put a part it owns.
    Moved { part: NetId, cframe: CFrame },
    /// The state the client's simulation has put a `Humanoid` it owns in, as the
    /// number of the `HumanoidStateType` item.
    HumanoidState { humanoid: NetId, state: u32 },
}

const CHANGES: u8 = 1;
const LOCAL_PLAYER: u8 = 2;

const JOIN: u8 = 1;
const MOVED: u8 = 2;
const HUMANOID_STATE: u8 = 3;

const SERVICE: u8 = 1;
const CREATE: u8 = 2;
const SET: u8 = 3;
const PARENT: u8 = 4;
const REMOVE: u8 = 5;

fn write_change(out: &mut Writer, change: &Change) {
    match change {
        Change::Service { id, class } => {
            out.u8(SERVICE);
            out.u64(id.0);
            out.str(class);
        }
        Change::Create { id, class } => {
            out.u8(CREATE);
            out.u64(id.0);
            out.str(class);
        }
        Change::Set {
            id,
            property,
            value,
        } => {
            out.u8(SET);
            out.u64(id.0);
            out.str(property);
            write_value(out, value);
        }
        Change::Parent { id, parent } => {
            out.u8(PARENT);
            out.u64(id.0);
            out.u64(parent.0);
        }
        Change::Remove { id } => {
            out.u8(REMOVE);
            out.u64(id.0);
        }
    }
}

fn read_change(payload: &mut Reader<'_>) -> Result<Change, FrameError> {
    let kind = payload.u8()?;
    let id = NetId(payload.u64()?);
    Ok(match kind {
        SERVICE => Change::Service {
            id,
            class: payload.str()?.to_owned(),
        },
        CREATE => Change::Create {
            id,
            class: payload.str()?.to_owned(),
        },
        SET => Change::Set {
            id,
            property: payload.str()?.to_owned(),
            value: read_value(payload)?,
        },
        PARENT => Change::Parent {
            id,
            parent: NetId(payload.u64()?),
        },
        REMOVE => Change::Remove { id },
        other => return Err(FrameError::Payload(format!("a change of kind {other}"))),
    })
}

impl Message for ToClient {
    fn kind(&self) -> u8 {
        match self {
            ToClient::Changes { .. } => CHANGES,
            ToClient::LocalPlayer { .. } => LOCAL_PLAYER,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            ToClient::Changes { changes, last } => {
                out.u8(u8::from(*last));
                out.u32(changes.len() as u32);
                for change in changes {
                    write_change(out, change);
                }
            }
            ToClient::LocalPlayer { player } => out.u64(player.0),
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match kind {
            CHANGES => {
                let last = payload.u8()? != 0;
                let count = payload.u32()? as usize;
                if count > MAX_CHANGES {
                    return Err(FrameError::Payload(format!("{count} changes in a message")));
                }
                let mut changes = Vec::with_capacity(count);
                for _ in 0..count {
                    changes.push(read_change(payload)?);
                }
                ToClient::Changes { changes, last }
            }
            LOCAL_PLAYER => ToClient::LocalPlayer {
                player: NetId(payload.u64()?),
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}

impl ToClient {
    /// A list of changes as the messages that carry it: at most [`MAX_CHANGES`] in
    /// each, the last one marked. An empty list is no message.
    pub fn batches(changes: Vec<Change>) -> Vec<ToClient> {
        let total = changes.len().div_ceil(MAX_CHANGES);
        let mut rest = changes.into_iter();
        (1..=total)
            .map(|index| ToClient::Changes {
                changes: rest.by_ref().take(MAX_CHANGES).collect(),
                last: index == total,
            })
            .collect()
    }
}

impl Message for ToServer {
    fn kind(&self) -> u8 {
        match self {
            ToServer::Join { .. } => JOIN,
            ToServer::Moved { .. } => MOVED,
            ToServer::HumanoidState { .. } => HUMANOID_STATE,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            ToServer::Join {
                name,
                display_name,
                user_id,
            } => {
                out.str(name);
                out.str(display_name);
                out.u64(*user_id as u64);
            }
            ToServer::Moved { part, cframe } => {
                out.u64(part.0);
                write_cframe(out, cframe);
            }
            ToServer::HumanoidState { humanoid, state } => {
                out.u64(humanoid.0);
                out.u32(*state);
            }
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match kind {
            JOIN => ToServer::Join {
                name: payload.str()?.to_owned(),
                display_name: payload.str()?.to_owned(),
                user_id: payload.u64()? as i64,
            },
            MOVED => ToServer::Moved {
                part: NetId(payload.u64()?),
                cframe: read_cframe(payload)?,
            },
            HUMANOID_STATE => ToServer::HumanoidState {
                humanoid: NetId(payload.u64()?),
                state: payload.u32()?,
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}
