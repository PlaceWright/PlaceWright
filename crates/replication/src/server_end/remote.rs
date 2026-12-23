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

use std::collections::{HashMap, HashSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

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
    /// Every instance under one of them: their parts' places and velocities are not
    /// told as changes.
    pub(crate) parts: HashSet<InstanceId>,
    /// Each of their `Humanoid`s, with its player: its state is not told as a change
    /// to the other clients.
    pub(crate) humanoids: HashMap<InstanceId, InstanceId>,
    /// The states each `Humanoid` entered by its owner's word since the last turn.
    pending: HashMap<InstanceId, Vec<u32>>,
    /// The states to tell this turn.
    entered: HashMap<InstanceId, Vec<u32>>,
    /// What plays on each `Animator`, with a number that goes up when it changes in
    /// more than time passing.
    tracks: HashMap<InstanceId, (u64, Vec<TrackReport>)>,
    changes: u64,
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

/// Whether two lists of tracks differ in more than time passing: a track started,
/// stopped, changed speed or began a fade.
pub fn tracks_differ(told: &[TrackReport], now: &[TrackReport]) -> bool {
    told.len() != now.len()
        || told.iter().zip(now).any(|(a, b)| {
            (a.key, &a.animation, a.playing, a.looped, a.priority)
                != (b.key, &b.animation, b.playing, b.looped, b.priority)
                || a.speed != b.speed
                || a.target != b.target
                || a.fade_rate != b.fade_rate
        })
}

fn read_cframe(model: &DataModel, part: InstanceId) -> Option<CFrame> {
    match model.get(part, "CFrame") {
        Ok(Value::CFrame(cframe)) => Some(cframe),
        _ => None,
    }
}

fn read_vector(model: &DataModel, id: InstanceId, property: &str) -> [f32; 3] {
    match model.get(id, property) {
        Ok(Value::Vector3(vector)) => vector,
        _ => [0.0; 3],
    }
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
            let Ok(Value::Instance(Some(character))) = model.get(player, "Character") else {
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
        let animators: HashSet<InstanceId> =
            self.characters.iter().filter_map(|c| c.animator).collect();
        self.tracks
            .retain(|animator, _| animators.contains(animator));
    }
}

impl Replicator {
    /// The `Animator`s of the players' living characters, found at the last
    /// [`gather`](Self::gather). The host tells what plays on each with
    /// [`set_tracks`](Self::set_tracks) before it asks for each client's messages.
    pub fn streamed_animators(&self) -> Vec<InstanceId> {
        let streams = &self.streams;
        streams
            .characters
            .iter()
            .filter_map(|c| c.animator)
            .collect()
    }

    /// What plays on the `Animator` of a player's character now, as the server's copy
    /// plays it. A client that has not been told the same is told it.
    pub fn set_tracks(&mut self, animator: InstanceId, tracks: Vec<TrackReport>) {
        let streams = &mut self.streams;
        match streams.tracks.get_mut(&animator) {
            Some((number, told)) => {
                if tracks_differ(told, &tracks) {
                    streams.changes += 1;
                    *number = streams.changes;
                }
                *told = tracks;
            }
            None => {
                streams.changes += 1;
                streams.tracks.insert(animator, (streams.changes, tracks));
            }
        }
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
            let Some(root) = view.net(character.root) else {
                continue;
            };
            if let Some(cframe) = read_cframe(model, character.root) {
                let velocity = read_vector(model, character.root, humanoid::ROOT_VELOCITY);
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
                if let (false, Some(humanoid)) = (states.is_empty(), view.net(humanoid)) {
                    out.push(ToClient::States { humanoid, states });
                }
            }
            if let Some(animator) = character.animator {
                let Some((number, tracks)) = streams.tracks.get(&animator) else {
                    continue;
                };
                let Some(name) = view.net(animator) else {
                    continue;
                };
                if view.streams.tracks.get(&animator) != Some(number) {
                    view.streams.tracks.insert(animator, *number);
                    out.push(ToClient::Animation {
                        animator: name,
                        tracks: tracks.clone(),
                    });
                }
            }
        }
        out
    }
}
