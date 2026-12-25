//! The server's end of other players' characters: what each client is told of the
//! characters it does not own.
//!
//! A player's client simulates that player's character and tells the server; the
//! server tells every other client. Those clients do not simulate it and are not told
//! where each of its parts is. Each is told, instead, a stream of where its root part
//! is and how fast it moves, stamped with the server's clock, as datagrams; the states
//! its `Humanoid` enters; and the tracks its `Animator` plays. The client draws the
//! root a little in the past, between two movements, and poses the rest from the
//! tracks, as its owner does.
//!
//! What plays on any other `Animator`, a character's that no player has, is told in the
//! same way, and so are not the places of the parts its joints hold. What the server
//! plays on a player's character is told to that player's client too.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::{DataModel, InstanceId};

use crate::messages::message::{RemoteMovement, ToClient, TrackReport};
use crate::server_end::server::{ClientView, Replicator};

/// How long, in seconds, a character's root part must stay where it is before the
/// server tells the other clients it is at rest. **Proposed.** Longer than the gaps
/// that lost datagrams from its owner leave, so that a lost movement is not taken for
/// a stop.
pub const REST_AFTER: f64 = 0.25;

/// One living character of a player, as the server has it this turn.
#[derive(Clone, Debug)]
pub(crate) struct Streamed {
    player: InstanceId,
    root: InstanceId,
    humanoid: Option<InstanceId>,
    animator: Option<InstanceId>,
}

/// What the server keeps of the characters it streams, for every client at once.
#[derive(Debug, Default)]
pub(crate) struct Streams {
    /// The living characters of players, found once a turn.
    characters: Vec<Streamed>,
    /// Every instance under one of them, and every part an animation that plays may
    /// move: their places and velocities are not told as changes.
    pub(crate) parts: HashSet<InstanceId>,
    /// Each of their `Humanoid`s, with its player: its state is not told as a change
    /// to the other clients.
    pub(crate) humanoids: HashMap<InstanceId, InstanceId>,
    /// The states each `Humanoid` entered by its owner's word since the last turn.
    pending: HashMap<InstanceId, Vec<u32>>,
    /// The states to tell this turn.
    entered: HashMap<InstanceId, Vec<u32>>,
    /// What plays on each `Animator` that has played anything.
    tracks: HashMap<InstanceId, Playing>,
    changes: u64,
}

/// What plays on an `Animator`.
#[derive(Debug, Default)]
struct Playing {
    /// All of it: what every client is told but the one that owns the character.
    all: Numbered,
    /// What the server plays there: what the owner is told, as it plays the rest.
    own: Numbered,
}

/// A list of tracks, with a number that goes up when it changes in more than time
/// passing.
#[derive(Debug, Default)]
struct Numbered {
    number: u64,
    tracks: Vec<TrackReport>,
}

impl Numbered {
    fn set(&mut self, tracks: Vec<TrackReport>, changes: &mut u64) {
        if tracks_differ(&self.tracks, &tracks) {
            *changes += 1;
            self.number = *changes;
        }
        self.tracks = tracks;
    }
}

/// What one client has been told of the characters it does not own.
#[derive(Debug, Default)]
pub(crate) struct ViewStreams {
    /// For each root part: the last movement told.
    moved: HashMap<InstanceId, RemoteMovement>,
    /// For each `Animator`: the number of what it was last told plays.
    tracks: HashMap<InstanceId, u64>,
    /// For each `Humanoid`: the state it was last told.
    states: HashMap<InstanceId, HumanoidState>,
}

impl ViewStreams {
    /// The client has an instance no more: what it is told of it when it is back is told
    /// as anew.
    pub(crate) fn out(&mut self, id: InstanceId) {
        self.tracks.remove(&id);
        self.states.remove(&id);
        if let Some(moved) = self.moved.get_mut(&id) {
            // No place is the same as this one, so where it is then is told, with a later
            // number than any before.
            moved.cframe.position = [f32::NAN; 3];
            moved.rest = false;
        }
    }
}

/// Whether two lists of tracks differ in more than time passing: a track started,
/// stopped, changed speed, began a fade or had a parameter set.
pub fn tracks_differ(told: &[TrackReport], now: &[TrackReport]) -> bool {
    told.len() != now.len()
        || told.iter().zip(now).any(|(a, b)| {
            (a.key, &a.animation, a.playing, a.looped, a.priority)
                != (b.key, &b.animation, b.playing, b.looped, b.priority)
                || a.speed != b.speed
                || a.target != b.target
                || a.fade_rate != b.fade_rate
                || a.parameters != b.parameters
        })
}

/// The parts that the joints of an `Animator`'s rig hold. While something plays there,
/// each side places them from the rig's root and the tracks.
fn posed_parts(model: &DataModel, animator: InstanceId) -> Vec<InstanceId> {
    let above = |id| model.parent(id).ok().flatten();
    let Some(rig) = above(animator).and_then(above) else {
        return Vec::new();
    };
    let joints = model.descendants(rig).unwrap_or_default().into_iter();
    joints
        .map(|id| model.read(id))
        .filter(|joint| joint.is("Motor6D") && joint.flag("Enabled", true))
        .filter(|joint| joint.instance("Part0").is_some())
        .filter_map(|joint| joint.instance("Part1"))
        .collect()
}

impl Streams {
    /// Finds the living characters of players, and what is to be told of their
    /// states this turn.
    pub(crate) fn refresh(&mut self, model: &DataModel) {
        self.characters.clear();
        self.parts.clear();
        self.humanoids.clear();
        let players = model
            .service("Players")
            .and_then(|players| model.children(players).ok())
            .unwrap_or_default();
        for player in players {
            if model.class_name(player).ok().as_deref() != Some("Player") {
                continue;
            }
            let Some(character) = model.read(player).instance("Character") else {
                continue;
            };
            if model.is_destroyed(character) != Ok(false) {
                continue;
            }
            let humanoid = model
                .find_first_child_of_class(character, HUMANOID)
                .ok()
                .flatten();
            if humanoid.is_some_and(|h| humanoid::state(model, h) == HumanoidState::Dead) {
                continue;
            }
            let Ok(Some(root)) = model.find_first_child(character, ROOT_PART_NAME) else {
                continue;
            };
            let animator = humanoid.and_then(|h| {
                model
                    .find_first_child_of_class(h, "Animator")
                    .ok()
                    .flatten()
            });
            self.parts
                .extend(model.descendants(character).unwrap_or_default());
            if let Some(humanoid) = humanoid {
                self.humanoids.insert(humanoid, player);
            }
            self.characters.push(Streamed {
                player,
                root,
                humanoid,
                animator,
            });
        }

        // The states the owners said, for the `Humanoid`s still streamed.
        let mut pending = std::mem::take(&mut self.pending);
        self.entered.clear();
        for humanoid in self.humanoids.keys() {
            if let Some(states) = pending.remove(humanoid) {
                self.entered.insert(*humanoid, states);
            }
        }
        self.tracks
            .retain(|animator, _| model.is_destroyed(*animator) == Ok(false));
        for (animator, playing) in &self.tracks {
            if !playing.all.tracks.is_empty() {
                self.parts.extend(posed_parts(model, *animator));
            }
        }
    }
}

impl Replicator {
    /// What plays on an `Animator` now, a player's character's or any other's: `all` of
    /// it, and of that the server's `own`, which no client told it of. Each client that
    /// has not been told the same is told it: the client whose character it is of the
    /// server's own, and every other of all. The host says it of every `Animator` that
    /// has played anything, before it asks for each client's messages.
    pub fn set_tracks(
        &mut self,
        animator: InstanceId,
        all: Vec<TrackReport>,
        own: Vec<TrackReport>,
    ) {
        let streams = &mut self.streams;
        let playing = match streams.tracks.entry(animator) {
            Entry::Occupied(told) => told.into_mut(),
            // Nothing has played there that a client could have been told of.
            Entry::Vacant(_) if all.is_empty() => return,
            Entry::Vacant(new) => new.insert(Playing::default()),
        };
        playing.all.set(all, &mut streams.changes);
        playing.own.set(own, &mut streams.changes);
    }

    /// The `Humanoid` of a player's character entered these states by its owner's
    /// word: the other clients are told them, in order, at the next
    /// [`gather`](Self::gather).
    pub fn states_entered(&mut self, humanoid: InstanceId, states: &[HumanoidState]) {
        if states.is_empty() {
            return;
        }
        let pending = self.streams.pending.entry(humanoid).or_default();
        pending.extend(states.iter().map(|state| state.number()));
    }

    /// What one client is to be told this turn of the characters it does not own, at
    /// the server's clock `now`: for each, where its root part is, if it moved or the
    /// client has never been told; the states its `Humanoid` entered; and what plays
    /// on its `Animator`, if that changed or the client has never been told. Call it
    /// after the client's [`changes`](Self::changes), so that it has each character.
    pub fn remote(&mut self, model: &DataModel, view: &mut ClientView, now: f64) -> Vec<ToClient> {
        let mut out = Vec::new();
        let streams = &self.streams;
        let mine = view.player();
        let roots: HashSet<InstanceId> = streams.characters.iter().map(|c| c.root).collect();
        view.streams.moved.retain(|root, _| roots.contains(root));
        view.streams
            .tracks
            .retain(|animator, _| streams.tracks.contains_key(animator));
        view.streams
            .states
            .retain(|humanoid, _| streams.humanoids.contains_key(humanoid));
        for character in &streams.characters {
            if Some(character.player) == mine || !view.knows(character.root) {
                continue;
            }
            let Some(root) = view.name(character.root) else {
                continue;
            };
            if let Some(cframe) = model.read(character.root).cframe("CFrame") {
                let velocity = model
                    .read(character.root)
                    .vector(humanoid::ROOT_VELOCITY)
                    .unwrap_or_default();
                let told = view.streams.moved.get(&character.root).copied();
                let movement = match told {
                    // The first: where it is now, where it cannot be lost.
                    None => Some(RemoteMovement {
                        sequence: 1,
                        time: now,
                        root,
                        cframe,
                        velocity,
                        rest: true,
                    }),
                    Some(told) if told.cframe != cframe || told.velocity != velocity => {
                        Some(RemoteMovement {
                            sequence: told.sequence.wrapping_add(1),
                            time: now,
                            root,
                            cframe,
                            velocity,
                            rest: false,
                        })
                    }
                    // It stopped: the last movement again, reliably.
                    Some(told) if !told.rest && now - told.time >= REST_AFTER => {
                        Some(RemoteMovement { rest: true, ..told })
                    }
                    Some(_) => None,
                };
                if let Some(movement) = movement {
                    view.streams.moved.insert(character.root, movement);
                    out.push(ToClient::Moved(movement));
                }
            }
            if let Some(humanoid) = character.humanoid.filter(|h| view.knows(*h)) {
                // What its owner said it entered, and then the state it is in if that
                // is another, as when a server script changed it. A client that has
                // not been told is told nothing more: it was given the state with the
                // `Humanoid`.
                let mut states = streams.entered.get(&humanoid).cloned().unwrap_or_default();
                let now = humanoid::state(model, humanoid);
                let last = states
                    .last()
                    .and_then(|n| HumanoidState::from_number(*n))
                    .or_else(|| view.streams.states.get(&humanoid).copied());
                if last.is_some_and(|last| last != now) && now != HumanoidState::Dead {
                    states.push(now.number());
                }
                view.streams.states.insert(humanoid, now);
                if let (false, Some(humanoid)) = (states.is_empty(), view.name(humanoid)) {
                    out.push(ToClient::States { humanoid, states });
                }
            }
        }
        for (animator, playing) in &streams.tracks {
            // One the client has lost, as when it streamed out, is told again when it
            // comes back.
            let Some(name) = view.name(*animator).filter(|_| view.knows(*animator)) else {
                view.streams.tracks.remove(animator);
                continue;
            };
            let owned = streams.characters.iter().any(|character| {
                character.animator == Some(*animator) && Some(character.player) == mine
            });
            let playing = if owned { &playing.own } else { &playing.all };
            let told = view.streams.tracks.get(animator).copied().unwrap_or(0);
            if told != playing.number {
                view.streams.tracks.insert(*animator, playing.number);
                out.push(ToClient::Animation {
                    animator: name,
                    tracks: playing.tracks.clone(),
                });
            }
        }
        out
    }
}
