//! The messages of a game connection: what a game server tells a client, and what a
//! client tells its game server.

use placewright_core::effects::EffectCommand;
use placewright_core::part::PartShape;
use placewright_core::streaming::DistantPart;
use placewright_core::value::CFrame;
use placewright_core::word::{Details, MOST_BYTES, MOST_NUMBERS, MOST_TEXTS};
use placewright_core::InstanceId;
use placewright_transport::{Channel, FrameError, Message, Reader, Writer};

use crate::messages::remote::WireRemote;
use crate::messages::teleport::{read_joining, ServerFacts, TeleportWish, TeleportWord};
use crate::messages::wire::{
    count, floats, read_cframe, read_floats, read_value, write_cframe, write_value, NetId,
    WireValue,
};

/// The most changes one message carries. A longer list crosses as several messages.
pub const MAX_CHANGES: usize = 1024;

/// The most states one [`ToServer::Humanoid`] carries.
pub const MAX_STATES: usize = 64;

/// The most tracks one [`ToServer::Animation`] carries.
pub const MAX_TRACKS: usize = 64;

/// The most parameters one track of an animation graph is told of.
pub const MAX_PARAMETERS: usize = 64;
/// The most parts one [`ToServer::Parts`] tells of: about what a datagram holds.
pub const MAX_REPORTS: usize = 12;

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
    /// An instance is too far off for the client to have it, or what is under it. The
    /// client takes it out of its tree and keeps it aside for as long as a script may know
    /// it; made again under the same name, it is the same instance.
    StreamOut { id: NetId },
    /// What the client itself put under an instance, from its own build, is what the server
    /// calls by this name: the child of that class and name. The client puts it there if it
    /// has yet to.
    Own {
        id: NetId,
        parent: NetId,
        class: String,
        name: String,
    },
}

/// A ball round a point within which the client has everything that is streamed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub centre: [f32; 3],
    pub radius: f32,
}

/// The most areas a client is told of.
const MAX_AREAS: usize = 256;

/// The most parts that stand for a model a client does not have. **Proposed.**
pub(crate) const MAX_DISTANT: usize = 64;

const SHAPES: [PartShape; 5] = [
    PartShape::Block,
    PartShape::Ball,
    PartShape::Cylinder,
    PartShape::Wedge,
    PartShape::CornerWedge,
];

/// From a game server to a client.
#[derive(Clone, Debug, PartialEq)]
pub enum ToClient {
    /// Changes to apply in order. A list is whole once a message with `last` set has
    /// arrived; a client applies nothing of it before then.
    Changes { changes: Vec<Change>, last: bool },
    /// Which `Player` is the client's own, and which server this is.
    LocalPlayer { player: NetId, server: ServerFacts },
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
    /// takes it out. Or, where the first byte is
    /// [`FAR_BYTE`](placewright_terrain::far::FAR_BYTE), the gists of chunks too far
    /// off to be sent, which the client only draws.
    Terrain { terrain: NetId, chunks: Vec<u8> },
    /// A server script used a remote, or answered this client's call.
    Remote(WireRemote),
    /// How long a message takes to this client and back, in seconds, as the server
    /// measured it, and the time on the server, in seconds since the start of 1970.
    Ping { seconds: f32, time: f64 },
    /// When the server had things as the list of changes that comes next says, by its
    /// clock: sent before a list that says where parts are, which the client shows a
    /// moment later and between one list and the next.
    Clock { time: f64 },
    /// The client simulates these loose parts from now on, and says where they are under
    /// this group and epoch. The same group again, under a higher epoch, is given anew:
    /// its parts are where the changes before this put them.
    Own {
        group: u32,
        epoch: u32,
        parts: Vec<NetId>,
    },
    /// The server or another client simulates that group from now on.
    Disown { group: u32 },
    /// A mesh or an image the running game made, as a file of its kind, which what comes
    /// after this names. One of no bytes the server has let go of.
    Made { name: String, bytes: Vec<u8> },
    /// What becomes of the teleport of the client's player.
    Teleport(TeleportWord),
    /// A script of the server asked something of an effect by a method: see
    /// [`EffectWord`].
    Effect { effect: NetId, word: EffectWord },
    /// How far round each of its foci the client has everything now, its own first, in a
    /// place that streams.
    Areas(Vec<Area>),
    /// The client has what is round the point it asked for under this number.
    StreamedAround(u32),
    /// The client has every model it is to have wherever it is.
    PersistentLoaded,
    /// What stands for a model where the client does not have it: some of its parts, each
    /// under its own name, in place of what was said before. With none, nothing does.
    Distant {
        model: NetId,
        parts: Vec<(NetId, DistantPart)>,
    },
}

/// What is asked of an effect by a method, which leaves nothing in the tree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectWord {
    /// Give off this many particles at once.
    Emit(u32),
    /// Let go of all there is of it.
    Clear,
    /// Put a beam's texture this share of a cycle along.
    TextureOffset(f32),
}

impl EffectWord {
    /// The word that carries what a script asked, and of which effect.
    pub fn of(command: &EffectCommand) -> (InstanceId, EffectWord) {
        match *command {
            EffectCommand::Emit { emitter, count } => (emitter, EffectWord::Emit(count)),
            EffectCommand::Clear { effect } => (effect, EffectWord::Clear),
            EffectCommand::TextureOffset { beam, offset } => {
                (beam, EffectWord::TextureOffset(offset))
            }
        }
    }

    /// What is asked of that effect here.
    pub fn about(self, effect: InstanceId) -> EffectCommand {
        match self {
            EffectWord::Emit(count) => EffectCommand::Emit {
                emitter: effect,
                count,
            },
            EffectWord::Clear => EffectCommand::Clear { effect },
            EffectWord::TextureOffset(offset) => EffectCommand::TextureOffset {
                beam: effect,
                offset,
            },
        }
    }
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

/// Where a client has one body it simulates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartReport {
    /// The epoch of the group the client was given the part in.
    pub epoch: u32,
    /// The part whose body it is.
    pub part: NetId,
    pub cframe: CFrame,
    /// The body's velocities, in studs and in radians per second.
    pub linear: [f32; 3],
    pub angular: [f32; 3],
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
    /// `data` is what the player was teleported with, empty for none, and `locale` is
    /// the language and country the player's machine is set to, as `de-at`. `platform` is what
    /// the client runs on, as the number of a `placewright_roles::Platform`, which says how
    /// its player may pay.
    Join {
        build_id: String,
        ticket: Vec<u8>,
        data: Vec<u8>,
        locale: String,
        platform: u8,
    },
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
    /// A script of the client used a remote, or answered the server's call.
    Remote(WireRemote),
    /// Where the bodies the client simulates are, of those that moved since it last said.
    /// Sent as a datagram while they move, and of each once more on the reliable channel
    /// when it comes to rest. `sequence` counts up by one for each of these.
    Parts {
        sequence: u32,
        parts: Vec<PartReport>,
    },
    /// A script of the client played or stopped a `Sound`, in a place that has everyone
    /// hear it.
    Sound {
        sound: NetId,
        playing: bool,
        from_start: bool,
    },
    /// Something the player's character is to do that is the server's to decide, such
    /// as taking a tool in its hand: `placewright_players::Request` as its parts.
    Ask {
        what: u8,
        /// The instance it is about, if it is about one.
        about: Option<NetId>,
        numbers: Details,
    },
    /// A script of the client has its player go to another place.
    Teleport(TeleportWish),
    /// A script of the client asked for what is round a point to be streamed, under a
    /// number that the answer names.
    StreamAround { number: u32, position: [f32; 3] },
    /// The client's game stands still, or goes on, because of what is not streamed yet.
    Paused(bool),
    /// The client runs short of memory, said again while it does, or no longer does.
    LowMemory(bool),
}

const CHANGES: u8 = 1;
const LOCAL_PLAYER: u8 = 2;
const CORRECT: u8 = 3;
const REMOTE_MOVED: u8 = 4;
const STATES: u8 = 5;
const REMOTE_ANIMATION: u8 = 6;
const TERRAIN: u8 = 7;
const SERVER_REMOTE: u8 = 8;
const PING: u8 = 9;
const OWN: u8 = 10;
const DISOWN: u8 = 11;
const CLOCK: u8 = 12;
const MADE: u8 = 13;
const TELEPORT: u8 = 14;
const EFFECT: u8 = 15;
const AREAS: u8 = 17;
const STREAMED_AROUND: u8 = 18;
const PERSISTENT: u8 = 19;
const DISTANT: u8 = 20;

const EMIT: u8 = 1;
const CLEAR: u8 = 2;
const OFFSET: u8 = 3;

const JOIN: u8 = 1;
const MOVED: u8 = 2;
const HUMANOID: u8 = 3;
const ANIMATION: u8 = 4;
const CLIENT_REMOTE: u8 = 5;
const PARTS: u8 = 6;
const SOUND: u8 = 7;
const ASK: u8 = 8;
const WISH: u8 = 9;
const STREAM_AROUND: u8 = 11;
const PAUSED: u8 = 12;
const LOW_MEMORY: u8 = 13;

const SERVICE: u8 = 1;
const CREATE: u8 = 2;
const SET: u8 = 3;
const PARENT: u8 = 4;
const REMOVE: u8 = 5;
const STREAM_OUT: u8 = 6;
const ITS_OWN: u8 = 7;

/// The numbers of a word from the one `from` on, and its texts.
pub(crate) fn write_details(out: &mut Writer, details: &Details, from: usize) {
    let numbers = details.numbers.get(from..).unwrap_or_default();
    let numbers = &numbers[..numbers.len().min(MOST_NUMBERS)];
    let texts = &details.texts[..details.texts.len().min(MOST_TEXTS)];
    out.u8(numbers.len() as u8);
    for number in numbers {
        out.f32(*number);
    }
    out.u8(texts.len() as u8);
    for text in texts {
        let mut end = text.len().min(MOST_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        out.str(&text[..end]);
    }
}

pub(crate) fn read_details(
    payload: &mut Reader<'_>,
    details: &mut Details,
) -> Result<(), FrameError> {
    let too_many = || FrameError::Payload("a word that is too long".to_owned());
    let count = usize::from(payload.u8()?);
    if count > MOST_NUMBERS {
        return Err(too_many());
    }
    for _ in 0..count {
        details.numbers.push(payload.f32()?);
    }
    let count = usize::from(payload.u8()?);
    if count > MOST_TEXTS {
        return Err(too_many());
    }
    for _ in 0..count {
        let text = payload.str()?;
        if text.len() > MOST_BYTES {
            return Err(too_many());
        }
        details.texts.push(text.to_owned());
    }
    Ok(())
}

/// The properties told most often, each of which crosses as one byte: its place here,
/// counted from one. Any other is a zero and its name. The order is part of the format.
const OFTEN: [&str; 24] = [
    "CFrame",
    "AssemblyLinearVelocity",
    "AssemblyAngularVelocity",
    "Position",
    "Orientation",
    "Size",
    "Color",
    "Transparency",
    "Name",
    "Value",
    "Text",
    "Visible",
    "Enabled",
    "Anchored",
    "CanCollide",
    "C0",
    "C1",
    "Force",
    "Torque",
    "ThrottleFloat",
    "SteerFloat",
    "MoveDirection",
    "FloorMaterial",
    "Health",
];

fn write_property(out: &mut Writer, property: &str) {
    match OFTEN.iter().position(|often| *often == property) {
        Some(at) => out.u8(at as u8 + 1),
        None => {
            out.u8(0);
            out.str(property);
        }
    }
}

fn read_property(payload: &mut Reader<'_>) -> Result<String, FrameError> {
    let name = match usize::from(payload.u8()?) {
        0 => payload.str()?,
        at => OFTEN
            .get(at - 1)
            .ok_or_else(|| FrameError::Payload(format!("a property of number {at}")))?,
    };
    Ok(name.to_owned())
}

fn write_change(out: &mut Writer, change: &Change) {
    match change {
        Change::Service { id, class } => {
            out.u8(SERVICE);
            out.varint(id.0);
            out.str(class);
        }
        Change::Create { id, class } => {
            out.u8(CREATE);
            out.varint(id.0);
            out.str(class);
        }
        Change::Set {
            id,
            property,
            value,
        } => {
            out.u8(SET);
            out.varint(id.0);
            write_property(out, property);
            write_value(out, value);
        }
        Change::Parent { id, parent } => {
            out.u8(PARENT);
            out.varint(id.0);
            out.varint(parent.0);
        }
        Change::Remove { id } => {
            out.u8(REMOVE);
            out.varint(id.0);
        }
        Change::StreamOut { id } => {
            out.u8(STREAM_OUT);
            out.varint(id.0);
        }
        Change::Own {
            id,
            parent,
            class,
            name,
        } => {
            out.u8(ITS_OWN);
            out.varint(id.0);
            out.varint(parent.0);
            out.str(class);
            out.str(name);
        }
    }
}

fn read_change(payload: &mut Reader<'_>) -> Result<Change, FrameError> {
    let kind = payload.u8()?;
    let id = NetId(payload.varint()?);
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
            property: read_property(payload)?,
            value: read_value(payload)?,
        },
        PARENT => Change::Parent {
            id,
            parent: NetId(payload.varint()?),
        },
        REMOVE => Change::Remove { id },
        STREAM_OUT => Change::StreamOut { id },
        ITS_OWN => Change::Own {
            id,
            parent: NetId(payload.varint()?),
            class: payload.str()?.to_owned(),
            name: payload.str()?.to_owned(),
        },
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
            ToClient::Remote(_) => SERVER_REMOTE,
            ToClient::Ping { .. } => PING,
            ToClient::Clock { .. } => CLOCK,
            ToClient::Own { .. } => OWN,
            ToClient::Disown { .. } => DISOWN,
            ToClient::Made { .. } => MADE,
            ToClient::Teleport(_) => TELEPORT,
            ToClient::Effect { .. } => EFFECT,
            ToClient::Areas(_) => AREAS,
            ToClient::StreamedAround(_) => STREAMED_AROUND,
            ToClient::PersistentLoaded => PERSISTENT,
            ToClient::Distant { .. } => DISTANT,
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
            ToClient::LocalPlayer { player, server } => {
                out.varint(player.0);
                server.write(out);
            }
            ToClient::Correct {
                correction,
                root,
                cframe,
            } => {
                out.u32(*correction);
                out.varint(root.0);
                write_cframe(out, cframe);
            }
            ToClient::Moved(movement) => {
                out.u32(movement.sequence);
                out.f64(movement.time);
                out.varint(movement.root.0);
                write_cframe(out, &movement.cframe);
                floats(out, &movement.velocity);
                out.u8(u8::from(movement.rest));
            }
            ToClient::States { humanoid, states } => {
                out.varint(humanoid.0);
                write_states(out, states);
            }
            ToClient::Animation { animator, tracks } => {
                out.varint(animator.0);
                write_tracks(out, tracks);
            }
            ToClient::Terrain { terrain, chunks } => {
                out.varint(terrain.0);
                out.bytes(chunks);
            }
            ToClient::Remote(remote) => remote.write(out),
            ToClient::Ping { seconds, time } => {
                out.f32(*seconds);
                out.f64(*time);
            }
            ToClient::Clock { time } => out.f64(*time),
            ToClient::Own {
                group,
                epoch,
                parts,
            } => {
                out.u32(*group);
                out.u32(*epoch);
                out.u32(parts.len() as u32);
                for part in parts {
                    out.varint(part.0);
                }
            }
            ToClient::Disown { group } => out.u32(*group),
            ToClient::Made { name, bytes } => {
                out.str(name);
                out.bytes(bytes);
            }
            ToClient::Teleport(word) => word.write(out),
            ToClient::Areas(areas) => {
                let areas = &areas[..areas.len().min(MAX_AREAS)];
                out.u32(areas.len() as u32);
                for area in areas {
                    floats(out, &area.centre);
                    out.f32(area.radius);
                }
            }
            ToClient::StreamedAround(number) => out.u32(*number),
            ToClient::PersistentLoaded => {}
            ToClient::Distant { model, parts } => {
                out.varint(model.0);
                let parts = &parts[..parts.len().min(MAX_DISTANT)];
                out.u32(parts.len() as u32);
                for (name, part) in parts {
                    out.varint(name.0);
                    write_cframe(out, &part.cframe);
                    floats(out, &part.size);
                    floats(out, &part.color);
                    let shape = SHAPES.iter().position(|shape| *shape == part.shape);
                    out.u8(shape.unwrap_or_default() as u8);
                }
            }
            ToClient::Effect { effect, word } => {
                out.varint(effect.0);
                match word {
                    EffectWord::Emit(count) => {
                        out.u8(EMIT);
                        out.u32(*count);
                    }
                    EffectWord::Clear => out.u8(CLEAR),
                    EffectWord::TextureOffset(offset) => {
                        out.u8(OFFSET);
                        out.f32(*offset);
                    }
                }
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
                player: NetId(payload.varint()?),
                server: ServerFacts::read(payload)?,
            },
            CORRECT => ToClient::Correct {
                correction: payload.u32()?,
                root: NetId(payload.varint()?),
                cframe: read_cframe(payload)?,
            },
            REMOTE_MOVED => ToClient::Moved(RemoteMovement {
                sequence: payload.u32()?,
                time: payload.f64()?,
                root: NetId(payload.varint()?),
                cframe: read_cframe(payload)?,
                velocity: read_floats(payload)?,
                rest: payload.u8()? != 0,
            }),
            STATES => ToClient::States {
                humanoid: NetId(payload.varint()?),
                states: read_states(payload)?,
            },
            REMOTE_ANIMATION => ToClient::Animation {
                animator: NetId(payload.varint()?),
                tracks: read_tracks(payload)?,
            },
            TERRAIN => ToClient::Terrain {
                terrain: NetId(payload.varint()?),
                chunks: payload.bytes()?.to_vec(),
            },
            SERVER_REMOTE => ToClient::Remote(WireRemote::read(payload)?),
            PING => ToClient::Ping {
                seconds: payload.f32()?,
                time: payload.f64()?,
            },
            CLOCK => ToClient::Clock {
                time: payload.f64()?,
            },
            OWN => ToClient::Own {
                group: payload.u32()?,
                epoch: payload.u32()?,
                parts: (0..payload.u32()?)
                    .map(|_| payload.varint().map(NetId))
                    .collect::<Result<_, _>>()?,
            },
            DISOWN => ToClient::Disown {
                group: payload.u32()?,
            },
            MADE => ToClient::Made {
                name: payload.str()?.to_owned(),
                bytes: payload.bytes()?.to_vec(),
            },
            TELEPORT => ToClient::Teleport(TeleportWord::read(payload)?),
            AREAS => ToClient::Areas(
                (0..count(payload, MAX_AREAS, "areas")?)
                    .map(|_| {
                        Ok(Area {
                            centre: read_floats(payload)?,
                            radius: payload.f32()?,
                        })
                    })
                    .collect::<Result<_, FrameError>>()?,
            ),
            STREAMED_AROUND => ToClient::StreamedAround(payload.u32()?),
            PERSISTENT => ToClient::PersistentLoaded,
            DISTANT => ToClient::Distant {
                model: NetId(payload.varint()?),
                parts: (0..count(payload, MAX_DISTANT, "parts")?)
                    .map(|_| {
                        let name = NetId(payload.varint()?);
                        let part = DistantPart {
                            cframe: read_cframe(payload)?,
                            size: read_floats(payload)?,
                            color: read_floats(payload)?,
                            shape: SHAPES
                                .get(usize::from(payload.u8()?))
                                .copied()
                                .unwrap_or_default(),
                        };
                        Ok((name, part))
                    })
                    .collect::<Result<_, FrameError>>()?,
            },
            EFFECT => ToClient::Effect {
                effect: NetId(payload.varint()?),
                word: match payload.u8()? {
                    EMIT => EffectWord::Emit(payload.u32()?),
                    CLEAR => EffectWord::Clear,
                    OFFSET => EffectWord::TextureOffset(payload.f32()?),
                    other => {
                        return Err(FrameError::Payload(format!("an effect asked for {other}")))
                    }
                },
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

    /// The channel the message goes on: a movement that is not at rest, an unreliable
    /// event as a datagram, everything else reliably. A ping is among the rest: it
    /// says the time on the server too, which a client's scripts ask from the start.
    pub fn channel(&self) -> Channel {
        match self {
            ToClient::Moved(movement) if !movement.rest => Channel::Unreliable,
            ToClient::Remote(WireRemote::Event {
                reliable: false, ..
            }) => Channel::Unreliable,
            _ => Channel::Reliable,
        }
    }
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
            ToServer::Remote(_) => CLIENT_REMOTE,
            ToServer::Parts { .. } => PARTS,
            ToServer::Sound { .. } => SOUND,
            ToServer::Ask { .. } => ASK,
            ToServer::Teleport(_) => WISH,
            ToServer::StreamAround { .. } => STREAM_AROUND,
            ToServer::Paused(_) => PAUSED,
            ToServer::LowMemory(_) => LOW_MEMORY,
        }
    }

    fn encode_payload(&self, out: &mut Writer) {
        match self {
            ToServer::Join {
                build_id,
                ticket,
                data,
                locale,
                platform,
            } => {
                out.str(build_id);
                out.bytes(ticket);
                out.bytes(data);
                out.str(locale);
                out.u8(*platform);
            }
            ToServer::Moved(movement) => {
                out.u32(movement.sequence);
                out.u32(movement.correction);
                out.varint(movement.root.0);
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
                out.varint(humanoid.0);
                write_states(out, states);
                out.u32(*floor_material);
                out.u8(u8::from(*jump));
            }
            ToServer::Animation { animator, tracks } => {
                out.varint(animator.0);
                write_tracks(out, tracks);
            }
            ToServer::Remote(remote) => remote.write(out),
            ToServer::Teleport(wish) => wish.write(out),
            ToServer::StreamAround { number, position } => {
                out.u32(*number);
                floats(out, position);
            }
            ToServer::Paused(yes) | ToServer::LowMemory(yes) => out.u8(u8::from(*yes)),
            ToServer::Sound {
                sound,
                playing,
                from_start,
            } => {
                out.varint(sound.0);
                out.u8(u8::from(*playing));
                out.u8(u8::from(*from_start));
            }
            ToServer::Parts { sequence, parts } => {
                out.u32(*sequence);
                out.u32(parts.len() as u32);
                for part in parts {
                    out.u32(part.epoch);
                    out.varint(part.part.0);
                    write_cframe(out, &part.cframe);
                    floats(out, &part.linear);
                    floats(out, &part.angular);
                }
            }
            ToServer::Ask {
                what,
                about,
                numbers,
            } => {
                out.u8(*what);
                // Most have two numbers and no text, and say no more than that.
                let more = numbers.numbers.len() > 2 || !numbers.texts.is_empty();
                out.u8(u8::from(about.is_some()) | u8::from(more) << 1);
                if let Some(about) = about {
                    out.varint(about.0);
                }
                floats(out, &[numbers.number(0), numbers.number(1)]);
                if more {
                    write_details(out, numbers, 2);
                }
            }
        }
    }

    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError> {
        Ok(match kind {
            JOIN => ToServer::Join {
                build_id: payload.str()?.to_owned(),
                ticket: payload.bytes()?.to_vec(),
                data: read_joining(payload)?,
                locale: payload.str()?.to_owned(),
                platform: payload.u8()?,
            },
            MOVED => ToServer::Moved(Movement {
                sequence: payload.u32()?,
                correction: payload.u32()?,
                root: NetId(payload.varint()?),
                cframe: read_cframe(payload)?,
                velocity: read_floats(payload)?,
                move_direction: read_floats(payload)?,
            }),
            HUMANOID => ToServer::Humanoid {
                humanoid: NetId(payload.varint()?),
                states: read_states(payload)?,
                floor_material: payload.u32()?,
                jump: payload.u8()? != 0,
            },
            ANIMATION => ToServer::Animation {
                animator: NetId(payload.varint()?),
                tracks: read_tracks(payload)?,
            },
            CLIENT_REMOTE => ToServer::Remote(WireRemote::read(payload)?),
            WISH => ToServer::Teleport(TeleportWish::read(payload)?),
            STREAM_AROUND => ToServer::StreamAround {
                number: payload.u32()?,
                position: read_floats(payload)?,
            },
            PAUSED => ToServer::Paused(payload.u8()? != 0),
            LOW_MEMORY => ToServer::LowMemory(payload.u8()? != 0),
            SOUND => ToServer::Sound {
                sound: NetId(payload.varint()?),
                playing: payload.u8()? != 0,
                from_start: payload.u8()? != 0,
            },
            PARTS => ToServer::Parts {
                sequence: payload.u32()?,
                parts: (0..count(payload, MAX_REPORTS, "parts")?)
                    .map(|_| {
                        Ok(PartReport {
                            epoch: payload.u32()?,
                            part: NetId(payload.varint()?),
                            cframe: read_cframe(payload)?,
                            linear: read_floats(payload)?,
                            angular: read_floats(payload)?,
                        })
                    })
                    .collect::<Result<_, FrameError>>()?,
            },
            ASK => {
                let what = payload.u8()?;
                let flags = payload.u8()?;
                let about = match flags & 1 {
                    0 => None,
                    _ => Some(NetId(payload.varint()?)),
                };
                let mut numbers = Details::from(read_floats::<2>(payload)?);
                if flags & 2 != 0 {
                    read_details(payload, &mut numbers)?;
                }
                ToServer::Ask {
                    what,
                    about,
                    numbers,
                }
            }
            other => return Err(FrameError::UnknownKind(other)),
        })
    }
}
