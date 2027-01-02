//! What the game server tells its clients: what changed, once a turn, and how far away
//! each of them is.

use placewright_core::streaming::StreamRequests;
use placewright_core::InstanceId;
use placewright_replication::{Change, EffectWord, ToClient};
use placewright_script::TrackMirror;
use placewright_transport::{Channel, MessageConnection};

use super::server::{warn, GameServer};
use crate::simulation::tracks;

/// How often each client's round trip is measured, in seconds.
const MEASURE_EVERY: f64 = 1.0;

impl GameServer {
    /// Measures how long a message takes to a client and back, and tells its scripts and
    /// ours.
    fn measure(&mut self, index: usize, player: InstanceId, now: f64) {
        let client = &mut self.clients[index];
        if client.measured.is_some_and(|at| now - at < MEASURE_EVERY) {
            return;
        }
        client.measured = Some(now);
        if let Some(seconds) = client.connection.round_trip() {
            self.runtime.set_ping(player, seconds);
            let seconds = seconds as f32;
            let time = self.runtime.server_time();
            self.send_to(index, &ToClient::Ping { seconds, time });
        }
    }

    /// Tells each client what the scripts asked of the effects it has.
    fn send_effects(&mut self) {
        for command in self.runtime.take_effect_commands() {
            let (effect, word) = EffectWord::of(&command);
            for index in 0..self.clients.len() {
                if self.clients[index].here().is_none() {
                    continue;
                }
                if let Some(effect) = self.clients[index].view.name(effect) {
                    self.send_to(index, &ToClient::Effect { effect, word });
                }
            }
        }
    }

    pub(super) fn send_to(&mut self, index: usize, message: &ToClient) {
        let connection = &mut self.clients[index].connection;
        let sent = match message.channel() {
            Channel::Unreliable => connection.send_datagram_message(message).map(drop),
            channel => connection.send_message(channel, message),
        };
        if let Err(error) = sent {
            if !connection.is_closed() {
                warn(&format!("a message could not be sent: {error}"));
            }
        }
    }

    /// Tells each client that has joined what changed since it was last told, and
    /// one that has been told nothing everything.
    pub fn send(&mut self) {
        self.check_owners();
        self.replicator
            .set_controlled(self.runtime.animators_controlled());
        {
            let mut model = self.runtime.model().borrow_mut();
            let views = self.clients.iter_mut().map(|client| &mut client.view);
            self.replicator.gather(&mut model, views);
        }
        // What plays on each character, as this side plays it, for the clients that do
        // not play it themselves.
        for animator in self.runtime.animators() {
            let report = |tracks: Vec<TrackMirror>| tracks.iter().map(tracks::report).collect();
            let all = report(self.runtime.animator_tracks(animator));
            let own = report(self.runtime.own_animator_tracks(animator));
            self.replicator.set_tracks(animator, all, own);
        }
        // The terrain's chunks changed since the last turn, sent to each client
        // after its changes, so after any new grid.
        self.replicator.terrain(&self.runtime.model().borrow());
        let now = self.runtime.time();
        for index in 0..self.clients.len() {
            let Some(player) = self.clients[index].here() else {
                continue;
            };
            // The points a script asked to have streamed round this player.
            let asked = {
                let model = self.runtime.model().borrow();
                model
                    .attached::<StreamRequests>(player)
                    .map(|asked| asked.take())
                    .unwrap_or_default()
            };
            for asked in asked {
                self.clients[index].view.stream_around(asked);
            }
            {
                let model = self.runtime.model().borrow();
                self.replicator
                    .stream(&model, &mut self.clients[index].view, now);
            }
            let changes = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .changes(&model, &mut self.clients[index].view)
            };
            let places = |change: &Change| {
                matches!(change, Change::Set { property, .. }
                    if matches!(&**property, "CFrame" | "AssemblyLinearVelocity"))
            };
            if changes.iter().any(places) {
                self.send_to(index, &ToClient::Clock { time: now });
            }
            let made = {
                let model = self.runtime.model().borrow();
                self.clients[index].view.made_before(&model, &changes)
            };
            for message in &made {
                self.send_to(index, message);
            }
            for message in ToClient::batches(changes) {
                self.send_to(index, &message);
            }
            for message in self.replicator.owned(&mut self.clients[index].view) {
                self.send_to(index, &message);
            }
            let terrain = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .terrain_for(&model, &mut self.clients[index].view, now)
            };
            for message in &terrain {
                self.send_to(index, message);
            }
            let (streamed, persistent) = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .streamed(&model, &mut self.clients[index].view)
            };
            for message in &streamed {
                self.send_to(index, message);
            }
            if persistent {
                self.runtime.persistent_loaded(player);
            }
            let moved = {
                let model = self.runtime.model().borrow();
                self.replicator
                    .remote(&model, &mut self.clients[index].view, now)
            };
            for message in moved {
                self.send_to(index, &message);
            }
            self.correct(index);
            self.measure(index, player, now);
        }
        // What the scripts asked of effects and fired comes after the changes they made
        // before it.
        self.send_effects();
        self.send_remotes();
        self.kick();
        self.followers.forget_gone(&self.runtime.model().borrow());
    }

    /// Puts a client's character back where the server has it, if the server moved
    /// it or refused where the client said it was.
    fn correct(&mut self, index: usize) {
        let correction = {
            let model = self.runtime.model().borrow();
            self.clients[index].view.correction(&model)
        };
        if let Some((root, cframe, correction)) = correction {
            let root = self.replicator.name(root);
            let message = ToClient::Correct {
                correction,
                root,
                cframe,
            };
            self.send_to(index, &message);
        }
    }
}
