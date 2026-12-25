//! What the client tells the server of its own character, once a frame.

use placewright_core::humanoid::{self, HumanoidState, ROOT_PART_NAME};
use placewright_core::word;
use placewright_players::Request;
use placewright_replication::{tracks_differ, Movement, NetId, ToServer, TrackReport};
use placewright_simulation::tracks;
use placewright_transport::{Channel, MessageConnection};

use crate::Client;

/// What the client says of its own character in one frame, and of the `Humanoid`s of
/// the others it simulates.
struct Said {
    movement: Option<Movement>,
    humanoids: Vec<(NetId, u32)>,
    tracks: Option<(NetId, Vec<TrackReport>)>,
}

impl Client {
    /// Tells the server what the client's simulation did to its own character since
    /// it was last told, once a frame after its steps:
    ///
    /// - where the root part is, how fast it moves and the `MoveDirection`, as a
    ///   datagram each frame it changed, and once on the reliable channel when it has
    ///   come to rest, so that the last word cannot be lost;
    /// - the states the `Humanoid` entered, its `FloorMaterial` and whether it
    ///   jumped, reliably, when there is something to say;
    /// - the tracks playing on its `Animator`, reliably, when one starts, stops or
    ///   changes;
    /// - what the player asks for its character, such as a tool in its hand, reliably.
    ///
    /// Where the loose parts it simulates are goes after it, and then what its scripts used
    /// of remotes.
    pub fn send(&mut self) -> Result<(), String> {
        let entered = std::mem::take(&mut *self.entered.borrow_mut());
        let own = self.read_own_character();
        let failed = |error| format!("cannot reach the game server: {error}");

        let said = self.player.map_or(Vec::new(), |player| {
            word::take_said(&self.runtime.model().borrow(), player)
        });
        self.send_streaming()?;
        let requests = self.runtime.take_requests().into_iter();
        for request in requests.chain(said.into_iter().map(Request::Word)) {
            let (what, about, numbers) = request.parts();
            let named = about.map(|about| self.mirror.name(about));
            // What the server has not made it knows nothing of.
            if named == Some(None) {
                continue;
            }
            let message = ToServer::Ask {
                what,
                about: named.flatten(),
                numbers,
            };
            self.connection
                .send_message(Channel::Reliable, &message)
                .map_err(failed)?;
        }

        if let Some(now) = own.movement {
            let unchanged = self.told_movement.is_some_and(|(told, _)| {
                (told.root, told.cframe, told.velocity, told.move_direction)
                    == (now.root, now.cframe, now.velocity, now.move_direction)
            });
            let correction = self.correction;
            let message = |sequence| {
                ToServer::Moved(Movement {
                    sequence,
                    correction,
                    ..now
                })
            };
            if !unchanged {
                self.sequence = self.sequence.wrapping_add(1);
                let channel = self
                    .connection
                    .send_datagram_message(&message(self.sequence))
                    .map_err(failed)?;
                self.told_movement = Some((now, channel == Channel::Reliable));
            } else if let Some((told, false)) = self.told_movement {
                // At rest: the last word again, where it cannot be lost. A copy of a
                // datagram that did arrive is dropped by its sequence number.
                self.connection
                    .send_message(Channel::Reliable, &message(self.sequence))
                    .map_err(failed)?;
                self.told_movement = Some((told, true));
            }
        }

        self.told_floors
            .retain(|told, _| own.humanoids.iter().any(|(humanoid, _)| humanoid == told));
        for (humanoid, floor) in own.humanoids {
            let own = self.mirror.instance(humanoid);
            let states: Vec<u32> = entered
                .iter()
                .filter(|(of, state)| Some(*of) == own && *state != HumanoidState::Dead)
                .map(|(_, state)| state.number())
                .collect();
            if !states.is_empty() || self.told_floors.get(&humanoid) != Some(&floor) {
                let jump = states.contains(&HumanoidState::Jumping.number());
                let message = ToServer::Humanoid {
                    humanoid,
                    states,
                    floor_material: floor,
                    jump,
                };
                self.connection
                    .send_message(Channel::Reliable, &message)
                    .map_err(failed)?;
                self.told_floors.insert(humanoid, floor);
            }
        }

        if let Some((animator, tracks)) = own.tracks {
            let differ = match &self.told_tracks {
                Some((told, before)) => *told != animator || tracks_differ(before, &tracks),
                None => true,
            };
            if differ {
                let message = ToServer::Animation {
                    animator,
                    tracks: tracks.clone(),
                };
                self.connection
                    .send_message(Channel::Reliable, &message)
                    .map_err(failed)?;
                self.told_tracks = Some((animator, tracks));
            }
        }
        self.send_parts()?;
        self.send_remotes()
    }

    /// Reads what there is to say of the client's own living character, and of the
    /// `Humanoid`s of the others it simulates.
    fn read_own_character(&self) -> Said {
        let mut said = Said {
            movement: None,
            humanoids: Vec::new(),
            tracks: None,
        };
        let animator = {
            let model = self.runtime.model().borrow();
            let own = self.own_living(&model);
            let humanoids = own.map(|(_, humanoid)| humanoid).into_iter();
            for humanoid in humanoids.chain(self.led_humanoids(&model)) {
                let floor = model.read(humanoid).item("FloorMaterial", 0);
                said.humanoids
                    .extend(self.mirror.name(humanoid).map(|name| (name, floor)));
            }
            let Some((character, humanoid)) = own else {
                return said;
            };
            let vector = |id, name| model.read(id).vector(name).unwrap_or_default();
            let root = model
                .find_first_child(character, ROOT_PART_NAME)
                .ok()
                .flatten();
            said.movement = root.and_then(|root| {
                let cframe = model.read(root).cframe("CFrame")?;
                Some(Movement {
                    sequence: 0,
                    correction: 0,
                    root: self.mirror.name(root)?,
                    cframe,
                    velocity: vector(root, humanoid::ROOT_VELOCITY),
                    move_direction: vector(humanoid, "MoveDirection"),
                })
            });
            let animator = model.find_first_child_of_class(humanoid, "Animator");
            animator.ok().flatten()
        };
        said.tracks = animator.and_then(|animator| {
            let name = self.mirror.name(animator)?;
            let playing = self.runtime.own_animator_tracks(animator);
            Some((name, playing.iter().map(tracks::report).collect()))
        });
        said
    }
}
