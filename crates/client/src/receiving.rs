//! What the client does with what the server sent: applies it to the tree, puts the other
//! players' characters where they are, and says why a connection closed.

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID};
use placewright_core::made::Made;
use placewright_core::mechanism;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_players::remote;
use placewright_replication::{close, Applied, Change, ToClient};
use placewright_roles::{GameId, PlaceId};
use placewright_script::{Here, TrackMirror};
use placewright_simulation::tracks;
use placewright_transport::close as transport_close;
use placewright_transport::{Channel, ConnectionState, MessageConnection};

use crate::smooth::Hearing;
use crate::{limits, Client};

impl Client {
    /// Takes what the server has sent and applies it to the tree, then lets the scripts
    /// hear of it. In play it takes no more once that has taken
    /// [`RECEIVING_A_FRAME`](limits::RECEIVING_A_FRAME): the rest is the next frame's, in
    /// the same order. Each frame in a row that leaves some gives the next as long again,
    /// so a client is never left further and further behind. Fails once the connection has
    /// closed.
    pub fn receive(&mut self) -> Result<(), String> {
        let mut applied = self.advance_turns();
        // What others move is where it is at this frame, not at its last step.
        let now = self.runtime.time() + self.past_steps;
        let began = (self.clock)();
        let time = limits::RECEIVING_A_FRAME * f64::from(self.behind + 1);
        // Before the player is let in nobody plays, and what a server says as it closes is
        // all heard now.
        let in_play = self.player.is_some() && !self.holds_steps() && self.connected();
        // No script runs yet that could see a place half made.
        let joining = self.player.is_none() && self.connected();
        let until = joining.then_some(began + limits::JOINING_A_FRAME);
        let (mut calls, mut left) = (0, false);
        loop {
            let message = if self.applying {
                // The rest of what came whole comes before anything said since.
                Some(Ok(ToClient::Changes {
                    changes: Vec::new(),
                    last: true,
                }))
            } else {
                let reliable = self.connection.recv_message(Channel::Reliable);
                reliable.or_else(|| self.connection.recv_message(Channel::Unreliable))
            };
            let Some(message) = message else {
                break;
            };
            match message {
                Ok(ToClient::Changes { changes, last }) => {
                    self.waiting.extend(changes);
                    if last {
                        self.runtime.model().borrow_mut().record_places();
                        let later = self.apply(now, until);
                        self.applying = !self.waiting.is_empty();
                        self.take_told();
                        if !later.is_empty() {
                            // The scripts hear of the new players before their
                            // characters, as on Roblox, where a character is added
                            // after its player: a `CharacterAdded` connected in
                            // `PlayerAdded` hears the first.
                            self.runtime.deliver();
                            let mut model = self.runtime.model().borrow_mut();
                            for (player, old) in later {
                                remote::property_set(&mut model, player, "Character", &old);
                            }
                        }
                        self.streamed.changed = true;
                        applied = true;
                    }
                }
                Ok(ToClient::Teleport(word)) => {
                    self.teleport_told(word);
                    applied = true;
                }
                Ok(ToClient::LocalPlayer { player, server }) => {
                    self.runtime.set_here(&Here {
                        job: server.job,
                        game: GameId(server.game),
                        place: PlaceId(server.place),
                        private_server: server.private_server,
                    });
                    if !server.arrived {
                        self.luggage = None;
                    }
                    let Some(player) = self.mirror.instance(player) else {
                        return Err("the game server named a player it never sent".to_owned());
                    };
                    remote::set_local_player(&mut self.runtime.model().borrow_mut(), player)
                        .map_err(|error| error.to_string())?;
                    self.player = Some(player);
                    self.known_to_streaming(player);
                    // None of the client's scripts has run yet.
                    self.ground_sent |= self.has_terrain();
                    applied = true;
                }
                Ok(ToClient::Correct {
                    correction,
                    root,
                    cframe,
                }) => {
                    // The server moved the character, or would not have it where this
                    // side said: it goes where the server has it, as if a script had
                    // moved it, and what was said before is stale.
                    self.correction = correction;
                    self.told_movement = None;
                    if let Some(root) = self.mirror.instance(root) {
                        {
                            let mut model = self.runtime.model().borrow_mut();
                            model.record_places();
                            let _ = model.set(root, "CFrame", Value::CFrame(cframe));
                        }
                        self.carry_joined();
                    }
                    applied = true;
                }
                Ok(ToClient::Moved(movement)) => {
                    let remote = self.remotes.entry(movement.root).or_default();
                    remote.push(&movement, now);
                }
                Ok(ToClient::States { humanoid, states }) => {
                    if let Some(humanoid) = self.mirror.instance(humanoid) {
                        self.follow_states(humanoid, &states);
                    }
                    applied = true;
                }
                Ok(ToClient::Animation { animator, tracks }) => {
                    if let Some(animator) = self.mirror.instance(animator) {
                        let tracks: Vec<TrackMirror> = tracks.iter().map(tracks::mirror).collect();
                        self.runtime.mirror_tracks(animator, &tracks);
                    }
                    applied = true;
                }
                Ok(ToClient::Terrain { terrain, chunks }) => {
                    self.ground_sent |= !chunks.is_empty();
                    let model = self.runtime.model().borrow();
                    if !self.mirror.apply_terrain(&model, terrain, &chunks) {
                        drop(model);
                        self.warn("terrain from the server was dropped");
                    }
                }
                Ok(ToClient::Remote(call)) => {
                    self.remote_arrived(call);
                    applied = true;
                    calls += 1;
                    if in_play && calls % limits::CALLS_AT_ONCE == 0 {
                        self.runtime.deliver();
                    }
                }
                Ok(ToClient::Effect { effect, word }) => {
                    // One the client was not told of, or no longer has, shows nothing.
                    if let Some(effect) = self.mirror.instance(effect) {
                        self.runtime.hear_effect_command(word.about(effect));
                    }
                }
                Ok(ToClient::Own {
                    group,
                    epoch,
                    parts,
                }) => self.own(group, epoch, parts),
                Ok(ToClient::Disown { group }) => self.disown(group),
                Ok(ToClient::Made { name, bytes }) => {
                    let model = self.runtime.model().borrow();
                    Made::of(&model).told(&model, &name, bytes);
                }
                Ok(ToClient::Areas(areas)) => {
                    let mut world = self.world.borrow_mut();
                    world.keep_within(crate::streaming::reaches(&areas));
                    self.streamed.told(areas);
                }
                Ok(ToClient::Distant { model, parts }) => self.streamed.stand_in(model, parts),
                Ok(ToClient::StreamedAround(number)) => self.streamed.answered(number),
                Ok(ToClient::PersistentLoaded) => {
                    self.persistent_came();
                    applied = true;
                }
                Ok(ToClient::Clock { time }) => self.smooth.set_time(time),
                Ok(ToClient::Ping { seconds, time }) => {
                    // It was half the way there and back on its way here.
                    let on_its_way = f64::from(seconds) / 2.0;
                    self.runtime.hear_server_time(time + on_its_way);
                    if let Some(player) = self.player {
                        self.runtime.set_ping(player, f64::from(seconds));
                    }
                }
                Err(error) => self.warn(&format!("a message was dropped: {error}")),
            }
            if in_play && (self.clock)() - began > time {
                left = true;
                break;
            }
            if until.is_some_and(|until| (self.clock)() > until) {
                break;
            }
        }
        self.behind = if left { self.behind + 1 } else { 0 };
        self.runtime.model().borrow_mut().record_places();
        applied |= self.pose_remotes(now);
        {
            let mut model = self.runtime.model().borrow_mut();
            let world = self.world.borrow();
            let taken = |part| world.is_taken(part);
            applied |= (self.smooth).pose(&mut model, &self.mirror, now, &taken);
        }
        self.carry_joined();
        applied |= self.look_at_streaming();
        self.let_go();
        self.show_distant();
        if applied {
            self.runtime.deliver();
        }
        self.load_meshes();
        if self.player.is_some() {
            self.join_sent = None;
        }
        match self.connection.state() {
            // Its reason says it all, in the same words the coordinator uses.
            ConnectionState::Closed(info)
                if matches!(
                    info.code,
                    close::BUILD_MISMATCH
                        | close::SHUT_DOWN
                        | close::JOINED_ELSEWHERE
                        | close::KICKED
                        | close::FULL
                ) =>
            {
                Err(info.reason.clone())
            }
            ConnectionState::Closed(info)
                if self.player.is_none()
                    && matches!(
                        info.code,
                        transport_close::UNREACHABLE
                            | transport_close::HANDSHAKE_FAILED
                            | transport_close::TIMED_OUT
                    ) =>
            {
                Err(limits::cannot_connect(&info.reason))
            }
            ConnectionState::Closed(info) if self.player.is_none() && info.code == 0 => Err(
                "The game server closed the connection before letting you in. Try joining again."
                    .to_owned(),
            ),
            ConnectionState::Closed(info) if self.player.is_none() => Err(format!(
                "the game server refused the join: {} (code {}). Try joining again.",
                info.reason, info.code
            )),
            ConnectionState::Closed(info) if info.code == 0 => {
                Err(limits::lost("the game server closed the connection"))
            }
            ConnectionState::Closed(info) => Err(limits::lost(&format!(
                "{} (code {})",
                info.reason, info.code
            ))),
            _ => match self.join_sent {
                Some(sent) if (self.clock)() - sent > limits::LET_IN_LIMIT.as_secs_f64() => {
                    Err(limits::NOT_LET_IN.to_owned())
                }
                _ => Ok(()),
            },
        }
    }

    /// Puts the `Humanoid` of another player's character through the states the
    /// server said it entered, in order, firing what its controller would. Death is
    /// this side's to see from the health it is told.
    fn follow_states(&mut self, humanoid: InstanceId, states: &[u32]) {
        let mut model = self.runtime.model().borrow_mut();
        for state in states.iter().filter_map(|n| HumanoidState::from_number(*n)) {
            let old = humanoid::state(&model, humanoid);
            if old == HumanoidState::Dead {
                break;
            }
            if state == HumanoidState::Dead || state == old {
                continue;
            }
            humanoid::set_state(&mut model, humanoid, state);
            self.followers.entered(&mut model, humanoid, old, state);
        }
    }

    /// Puts the root part of each other player's living character where its
    /// movements say it was a moment ago, by the server's clock, at the client's
    /// clock `now`; [`carry_joined`](Self::carry_joined) takes the rest of it along.
    /// Forgets the characters that are gone or dead. Returns whether any was put.
    fn pose_remotes(&mut self, now: f64) -> bool {
        if self.remotes.is_empty() {
            return false;
        }
        let mut model = self.runtime.model().borrow_mut();
        let (mirror, followers) = (&self.mirror, &mut self.followers);
        self.remotes.retain(|root, remote| {
            let Some(root) = mirror.instance(*root) else {
                return false;
            };
            let Ok(Some(character)) = model.parent(root) else {
                return false;
            };
            let humanoid = model
                .find_first_child_of_class(character, HUMANOID)
                .ok()
                .flatten();
            if humanoid.is_some_and(|h| humanoid::state(&model, h) == HumanoidState::Dead) {
                return false;
            }
            // One in a seat is where this side has the seat, and the server says no more.
            if humanoid.is_some_and(|h| humanoid::seated_frame(&model, h, root).is_some()) {
                remote.forget_places();
            }
            if let Some((cframe, velocity)) = remote.at(now) {
                // As the simulation moves a part: no event.
                let _ = model.set_quietly(root, "CFrame", Value::CFrame(cframe));
                let velocity_value = Value::Vector3(velocity);
                let _ = model.set_quietly(root, humanoid::ROOT_VELOCITY, velocity_value);
                if let Some(humanoid) = humanoid {
                    followers.moved(&mut model, humanoid, velocity);
                }
            }
            true
        });
        followers.forget_gone(&model);
        !self.remotes.is_empty()
    }

    /// Applies a whole list of changes, and fires the signals of players and
    /// characters that the tree itself does not. The character of a player made in
    /// this list is not announced: it is returned, with what `Character` read before,
    /// for the caller to announce once `PlayerAdded` has been heard. Where the place has
    /// events heard at once, scripts hear each change as it is made, with those after it
    /// still to come.
    fn apply(&mut self, now: f64, until: Option<f64>) -> Vec<(InstanceId, Value)> {
        let tree = std::rc::Rc::clone(self.runtime.model());
        let mut made = std::collections::HashSet::new();
        let step = self.runtime.step_count();
        let mut later = Vec::new();
        while let Some(change) = self.waiting.pop_front() {
            let mut model = tree.borrow_mut();
            if let Change::Remove { id } = &change {
                if let Some(instance) = self.mirror.instance(*id) {
                    remote::removing(&mut model, instance);
                }
            }
            drop(model);
            // A player that leaves is still whole when scripts hear it at once.
            self.runtime.deliver_if_immediate();
            let mut model = tree.borrow_mut();
            let hearing = Hearing {
                made: &made,
                owned: &|part| self.parts.owns(part),
                held: &|model, part| self.world.borrow_mut().is_joined_to_anchored(model, part),
                step,
            };
            let kept = (self.smooth).keep(&mut model, &self.mirror, &hearing, change);
            let Some(change) = kept else {
                continue;
            };
            drop(model);
            let leaves = matches!(
                change,
                Change::Parent { .. } | Change::Remove { .. } | Change::StreamOut { .. }
            );
            let ahead = leaves.then(|| change.clone());
            let mirror = std::cell::RefCell::new(&mut self.mirror);
            let applied = match ahead {
                Some(ahead) => self.runtime.change_foretold(
                    |model| mirror.borrow().foretell(model, &ahead),
                    || mirror.borrow_mut().apply(&mut tree.borrow_mut(), change),
                ),
                None => mirror.borrow_mut().apply(&mut tree.borrow_mut(), change),
            };
            let mut model = tree.borrow_mut();
            match applied {
                Ok(Applied::Parented { id, parent }) => remote::parented(&mut model, id, parent),
                Ok(Applied::Set { id, property, old }) => {
                    if property == "Character" && made.contains(&id) {
                        later.push((id, old));
                    } else {
                        remote::property_set(&mut model, id, &property, &old);
                    }
                }
                Ok(Applied::Created(id)) => {
                    made.insert(id);
                }
                Ok(Applied::StreamedOut(id)) => self.went_out(&mut model, id),
                Ok(Applied::Removed(_) | Applied::Heard) => {}
                Err(error) => self.warn(&error.to_string()),
            }
            drop(model);
            self.runtime.deliver_if_immediate();
            if until.is_some_and(|until| (self.clock)() > until) {
                break;
            }
        }
        let body = |model: &DataModel, part: InstanceId| {
            let kept = mechanism::kept(model)?;
            let parts = kept.borrow().welded(model, part)?.to_vec();
            let root = self.world.borrow_mut().root_of(model, part)?;
            Some((root, parts))
        };
        let taken = |part| self.world.borrow().is_taken(part);
        self.smooth
            .finish(&mut tree.borrow_mut(), &self.mirror, now, &body, &taken);
        later
    }
}
