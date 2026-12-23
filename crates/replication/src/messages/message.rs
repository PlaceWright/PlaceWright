//! The messages of a game connection: what a game server tells a client, and what a
//! client tells its game server.

use placewright_core::value::CFrame;
use placewright_transport::{Channel, FrameError, Message, Reader, Writer};

use crate::messages::wire::{
    floats, read_cframe, read_floats, read_value, write_cframe, write_value, NetId, WireValue,
};

/// The most changes one message carries. A longer list crosses as several messages.
pub const MAX_CHANGES: usize = 1024;

/// The most states one [`ToServer::Humanoid`] carries.
pub const MAX_STATES: usize = 64;

/// The most tracks one [`ToServer::Animation`] carries.
pub const MAX_TRACKS: usize = 64;

/// The most parameters one track of an animation graph is told of.
pub const MAX_PARAMETERS: usize = 64;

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
    /// Which `Player` is the client's own, and the running server's name, which
    /// `game.JobId` tells.
    LocalPlayer { player: NetId, job: String },
    /// The server put the root part of the client's own character somewhere the
    /// client did not say: a server script moved it, or the server refused where the
    /// client said it was. The client puts it there, and from then on says
    /// `correction` in every [`Movement`], so that what it said before is known as
    /// stale.
    Correct {
        correction: u32,
        root: NetId,
        cframe: CFrame,
    },
    /// Where another player's character is, as the server had it at one turn: a
    /// datagram each turn it moved, and once more on the reliable channel, marked at
    /// rest, when it stops.
    Moved(RemoteMovement),
    /// The states the `Humanoid` of another player's character entered since the
    /// last, in order, as numbers of `HumanoidStateType` items.
    States { humanoid: NetId, states: Vec<u32> },
    /// The tracks that play or still fade out on the `Animator` of another player's
    /// character: sent when one starts, stops or changes, and when the client is first
    /// told of the `Animator`.
    Animation {
        animator: NetId,
        tracks: Vec<TrackReport>,
    },
    /// Chunks of a terrain's voxels that changed, laid out as `SmoothGrid` lays out a
    /// grid: each replaces the client's chunk at its place, and one that holds nothing
    /// takes it out.
    Terrain { terrain: NetId, chunks: Vec<u8> },
}

/// Where the server has another player's character at one of its turns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteMovement {
    /// Counts up by one for each movement of this character told to this client. The
    /// copy sent at rest repeats the number of the movement it repeats.
    pub sequence: u32,
    /// The server's clock at the turn, in seconds.
    pub time: f64,
    /// The root part.
    pub root: NetId,
    pub cframe: CFrame,
    /// The root part's velocity, studs per second.
    pub velocity: [f32; 3],
    /// Whether the character has stopped here: this is the last movement until it
    /// moves again.
    pub rest: bool,
}

/// Where the client's simulation has put its own character: sent every frame it
/// changes, as a datagram.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Movement {
    /// Counts up by one for each movement the client says. One that arrives after a
    /// later one is dropped.
    pub sequence: u32,
    /// The last [`ToClient::Correct`] the client had taken when it said this.
    pub correction: u32,
    /// The root part.
    pub root: NetId,
    pub cframe: CFrame,
    /// The root part's velocity, studs per second.
    pub velocity: [f32; 3],
    /// The `Humanoid`'s `MoveDirection`.
    pub move_direction: [f32; 3],
}

/// What one track of an `Animator` is doing, as its owner plays it.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackReport {
    /// Names the track among those of its `Animator`.
    pub key: u32,
    /// The `AnimationId` of its `Animation`.
    pub animation: String,
    pub playing: bool,
    pub looped: bool,
    /// The `AnimationPriority` item, lowest 0.
    pub priority: u8,
    /// Seconds into the clip.
    pub time: f32,
    pub speed: f32,
    pub weight: f32,
    /// The weight it fades towards, and how fast, in weight per second.
    pub target: f32,
    pub fade_rate: f32,
    /// For a track of an animation graph: the parameters set, and their values.
    pub parameters: Vec<(String, WireValue)>,
}

/// From a client to its game server.
#[derive(Clone, Debug, PartialEq)]
pub enum ToServer {
    /// The first message: the client's build id, then the ticket the coordinator
    /// gave, as bytes the client does not read (empty if it has none). The server
    /// refuses another build, and takes who is joining from the ticket alone. The
    /// build id comes first and stays first, so a server of any build can read it.
    Join { build_id: String, ticket: Vec<u8> },
    /// Where the client's simulation has put its own character. Sent as a datagram
    /// while it moves, and once more on the reliable channel when it comes to rest.
    Moved(Movement),
    /// What the client's simulation did to the `Humanoid` of its own character since
    /// it last said: the states it entered, in order, as numbers of
    /// `HumanoidStateType` items; its `FloorMaterial` as the number of a `Material`
    /// item; and whether it jumped.
    Humanoid {
        humanoid: NetId,
        states: Vec<u32>,
        floor_material: u32,
        jump: bool,
    },
    /// The tracks that play or still fade out on the `Animator` of the client's own
    /// character. Sent when one starts, stops or changes, not as time passes.
    Animation {
        animator: NetId,
        tracks: Vec<TrackReport>,
    },
    /// Something the player's character is to do that is the server's to decide, such
    /// as taking a tool in its hand: `placewright_players::Request` as its parts.
    Ask {
        what: u8,
        /// The instance it is about, if it is about one.
        about: Option<NetId>,
        numbers: [f32; 2],
    },
}

const CHANGES: u8 = 1;
const LOCAL_PLAYER: u8 = 2;
const CORRECT: u8 = 3;
const REMOTE_MOVED: u8 = 4;
const STATES: u8 = 5;
const REMOTE_ANIMATION: u8 = 6;
const TERRAIN: u8 = 7;

const JOIN: u8 = 1;
const MOVED: u8 = 2;
const HUMANOID: u8 = 3;
const ANIMATION: u8 = 4;
const ASK: u8 = 5;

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
            ToClient::Correct { .. } => CORRECT,
            ToClient::Moved(_) => REMOTE_MOVED,
            ToClient::States { .. } => STATES,
            ToClient::Animation { .. } => REMOTE_ANIMATION,
            ToClient::Terrain { .. } => TERRAIN,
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
            ToClient::LocalPlayer { player, job } => {
                out.u64(player.0);
                out.str(job);
            }
            ToClient::Correct {
                correction,
                root,
                cframe,
            } => {
                out.u32(*correction);
                out.u64(root.0);
                write_cframe(out, cframe);
            }
            ToClient::Moved(movement) => {
                out.u32(movement.sequence);
                out.f64(movement.time);
                out.u64(movement.root.0);
                write_cframe(out, &movement.cframe);
                floats(out, &movement.velocity);
                out.u8(u8::from(movement.rest));
            }
            ToClient::States { humanoid, states } => {
                out.u64(humanoid.0);
                write_states(out, states);
            }
            ToClient::Animation { animator, tracks } => {
                out.u64(animator.0);
                write_tracks(out, tracks);
            }
            ToClient::Terrain { terrain, chunks } => {
                out.u64(terrain.0);
                out.bytes(chunks);
            }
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
                job: payload.str()?.to_owned(),
            },
            CORRECT => ToClient::Correct {
                correction: payload.u32()?,
                root: NetId(payload.u64()?),
                cframe: read_cframe(payload)?,
            },
            REMOTE_MOVED => ToClient::Moved(RemoteMovement {
                sequence: payload.u32()?,
                time: payload.f64()?,
                root: NetId(payload.u64()?),
                cframe: read_cframe(payload)?,
                velocity: read_floats(payload)?,
                rest: payload.u8()? != 0,
            }),
            STATES => ToClient::States {
                humanoid: NetId(payload.u64()?),
                states: read_states(payload)?,
            },
            REMOTE_ANIMATION => ToClient::Animation {
                animator: NetId(payload.u64()?),
                tracks: read_tracks(payload)?,
            },
            TERRAIN => ToClient::Terrain {
                terrain: NetId(payload.u64()?),
                chunks: payload.bytes()?.to_vec(),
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

    /// The channel the message goes on: a movement that is not at rest as a datagram,
    /// everything else reliably.
    pub fn channel(&self) -> Channel {
        match self {
            ToClient::Moved(movement) if !movement.rest => Channel::Unreliable,
            _ => Channel::Reliable,
        }
    }
}

/// How many items a list in a message holds, refused above `most`.
fn count(payload: &mut Reader<'_>, most: usize, what: &str) -> Result<usize, FrameError> {
    let count = payload.u32()? as usize;
    if count > most {
        return Err(FrameError::Payload(format!("{count} {what} in a message")));
    }
    Ok(count)
}

fn write_states(out: &mut Writer, states: &[u32]) {
    out.u32(states.len() as u32);
    for state in states {
        out.u32(*state);
    }
}

fn read_states(payload: &mut Reader<'_>) -> Result<Vec<u32>, FrameError> {
    (0..count(payload, MAX_STATES, "states")?)
        .map(|_| payload.u32())
        .collect()
}

/// The first [`MAX_TRACKS`] of them, with the first [`MAX_PARAMETERS`] of each: a
/// message with more could not be read.
fn write_tracks(out: &mut Writer, tracks: &[TrackReport]) {
    let tracks = &tracks[..tracks.len().min(MAX_TRACKS)];
    out.u32(tracks.len() as u32);
    for track in tracks {
        out.u32(track.key);
        out.str(&track.animation);
        out.u8(u8::from(track.playing) | u8::from(track.looped) << 1);
        out.u8(track.priority);
        floats(
            out,
            &[
                track.time,
                track.speed,
                track.weight,
                track.target,
                track.fade_rate,
            ],
        );
        let parameters = &track.parameters[..track.parameters.len().min(MAX_PARAMETERS)];
        out.u32(parameters.len() as u32);
        for (name, value) in parameters {
            out.str(name);
            write_value(out, value);
        }
    }
}

fn read_tracks(payload: &mut Reader<'_>) -> Result<Vec<TrackReport>, FrameError> {
    let mut tracks = Vec::new();
    for _ in 0..count(payload, MAX_TRACKS, "tracks")? {
        let key = payload.u32()?;
        let animation = payload.str()?.to_owned();
        let flags = payload.u8()?;
        let priority = payload.u8()?;
        let [time, speed, weight, target, fade_rate] = read_floats(payload)?;
        let parameters = (0..count(payload, MAX_PARAMETERS, "parameters")?)
            .map(|_| Ok((payload.str()?.to_owned(), read_value(payload)?)))
            .collect::<Result<_, FrameError>>()?;
        tracks.push(TrackReport {
            key,
            animation,
            playing: flags & 1 != 0,
            looped: flags & 2 != 0,
            priority,
            time,
            speed,
            weight,
            target,
            fade_rate,
            parameters,
        });
    }
    Ok(tracks)
}

impl Message for ToServer {
    fn kind(&self) -> u8 {
        match self {
            ToServer::Join { .. } => JOIN,
            ToServer::Moved(_) => MOVED,
            ToServer::Humanoid { .. } => HUMANOID,
            ToServer::Animation { .. } => ANIMATION,
            ToServer::Ask { .. } => ASK,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            ToServer::Join { build_id, ticket } => {
                out.str(build_id);
                out.bytes(ticket);
            }
            ToServer::Moved(movement) => {
                out.u32(movement.sequence);
                out.u32(movement.correction);
                out.u64(movement.root.0);
                write_cframe(out, &movement.cframe);
                floats(out, &movement.velocity);
                floats(out, &movement.move_direction);
            }
            ToServer::Humanoid {
                humanoid,
                states,
                floor_material,
                jump,
            } => {
                out.u64(humanoid.0);
                write_states(out, states);
                out.u32(*floor_material);
                out.u8(u8::from(*jump));
            }
            ToServer::Animation { animator, tracks } => {
                out.u64(animator.0);
                write_tracks(out, tracks);
            }
            ToServer::Ask {
                what,
                about,
                numbers,
            } => {
                out.u8(*what);
                out.u8(u8::from(about.is_some()));
                if let Some(about) = about {
                    out.u64(about.0);
                }
                floats(out, numbers);
            }
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match kind {
            JOIN => ToServer::Join {
                build_id: payload.str()?.to_owned(),
                ticket: payload.bytes()?.to_vec(),
            },
            MOVED => ToServer::Moved(Movement {
                sequence: payload.u32()?,
                correction: payload.u32()?,
                root: NetId(payload.u64()?),
                cframe: read_cframe(payload)?,
                velocity: read_floats(payload)?,
                move_direction: read_floats(payload)?,
            }),
            HUMANOID => ToServer::Humanoid {
                humanoid: NetId(payload.u64()?),
                states: read_states(payload)?,
                floor_material: payload.u32()?,
                jump: payload.u8()? != 0,
            },
            ANIMATION => ToServer::Animation {
                animator: NetId(payload.u64()?),
                tracks: read_tracks(payload)?,
            },
            ASK => ToServer::Ask {
                what: payload.u8()?,
                about: match payload.u8()? {
                    0 => None,
                    _ => Some(NetId(payload.u64()?)),
                },
                numbers: read_floats(payload)?,
            },
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}
