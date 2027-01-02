//! What the game server does with what its clients send: accepting a connection, letting a
//! player in, and taking each message.

use placewright_replication::{close, ClientView, ToClient, ToServer, Verdict};
use placewright_roles::{build, Platform, ServerNotice, UserRecord};
use placewright_script::{ExitReason, Request, SoundPlayed, TrackMirror, User};
use placewright_starter::starter;
use placewright_ticket::Refusal;
use placewright_transport::close::PROTOCOL;
use placewright_transport::{decode, Carried, Channel, ConnectionState, FrameError, Side};

use super::lines::Caused;
use super::server::{warn, GameServer, Remote, JOINED_ELSEWHERE_REASON};
use crate::game::remotes::Calls;
use crate::quiet;
use crate::simulation::tracks;

/// The code a connection is closed with for each refusal of a ticket.
fn close_code(refusal: Refusal) -> u32 {
    match refusal {
        Refusal::Missing => close::TICKET_MISSING,
        Refusal::Malformed => close::TICKET_MALFORMED,
        Refusal::Altered => close::TICKET_ALTERED,
        Refusal::Expired => close::TICKET_EXPIRED,
        Refusal::Elsewhere => close::TICKET_ELSEWHERE,
        Refusal::Used => close::TICKET_USED,
    }
}

/// What a client is told when the server has as many players as it takes.
const FULL_REASON: &str = "the server is full";

/// What a client is told whose seat was given once the server had begun to drain.
const DRAINING_REASON: &str = "the server takes no more players: join again";

/// The most that is taken of one client's channel in a turn, in messages and in bytes; the
/// rest is the next turn's, in the same order. The queues fill again while they are
/// emptied, so without it a client that sends as fast as the server takes would hold the
/// turn up for everyone. An honest client sends a few messages a turn.
const MESSAGES_A_TURN: usize = 2048;
const BYTES_A_TURN: usize = 1024 * 1024;

/// How many messages that cannot be read a client may send in a minute before its connection
/// is closed. A client of this build sends none, and only one of this build is let in; the
/// few are for a fault of ours that shows in one message and not in the next. **Proposed.**
const MOST_UNREADABLE: u32 = 32;

/// What such a client is told.
const UNREADABLE_REASON: &str = "the server could not read what this copy of the game sent";

/// How long, in seconds, a connection may take to be let in: as long as a client waits for
/// it. Until then it costs memory and holds a place, and nobody has said whose it is.
const TO_JOIN_WITHIN: f64 = 20.0;

/// What a connection is told that did not join in time.
const NO_JOIN_REASON: &str = "nobody joined over this connection";

impl GameServer {
    /// Accepts new connections and takes what has arrived, of each client up to what one
    /// may have taken in a turn.
    pub fn receive(&mut self) {
        while let Some(mut connection) = self.listener.accept() {
            if self.closing {
                connection.close(close::SHUT_DOWN, &self.shut_down_reason);
                continue;
            }
            self.clients.push(Remote {
                connection,
                view: ClientView::new(),
                user: None,
                record: None,
                departing: None,
                left: false,
                calls: Calls::default(),
                measured: None,
                connected: (self.clock)(),
                came: 0.0,
                carried: Carried::default(),
                unreadable: (0, 0.0),
            });
        }
        let mut index = 0;
        while index < self.clients.len() {
            let mut more = false;
            'heard: for channel in [Channel::Reliable, Channel::Unreliable] {
                let (mut messages, mut bytes) = (0, 0);
                loop {
                    // What a client calls beyond its rate waits with it, in order, as on
                    // Roblox: nothing more is read of it until there is room.
                    let client = &self.clients[index];
                    let held = channel == Channel::Reliable && client.is_held();
                    if held || messages >= MESSAGES_A_TURN || bytes >= BYTES_A_TURN {
                        more = true;
                        break;
                    }
                    let Some(frame) = self.clients[index].connection.recv(channel) else {
                        break;
                    };
                    messages += 1;
                    bytes += frame.len();
                    match decode(&frame) {
                        Ok(message) => self.handle(index, message),
                        // Before it has joined, a client's first word is its join, which
                        // a client of this build always sends readably: one that cannot
                        // be read is from another build.
                        Err(_)
                            if channel == Channel::Reliable
                                && self.clients[index].user.is_none() =>
                        {
                            let reason = build::unreadable_build(build::id());
                            let connection = &mut self.clients[index].connection;
                            connection.close(close::BUILD_MISMATCH, &reason);
                        }
                        Err(error) => {
                            if self.unreadable(index, &error) {
                                break 'heard;
                            }
                        }
                    }
                }
            }
            self.run_remotes(index);
            let client = &mut self.clients[index];
            if client.user.is_none() && (self.clock)() - client.connected > TO_JOIN_WITHIN {
                // Nothing if it is closed already, as one is whose user joined again.
                client.connection.close(close::JOIN_FAILED, NO_JOIN_REASON);
            }
            // What a client said before it closed is heard first, over as many turns as that
            // takes; one this end closed has nothing more to say.
            let state = self.clients[index].connection.state();
            let gone = match state {
                ConnectionState::Closed(why) => why.by == Side::Local || !more,
                _ => false,
            };
            if gone {
                self.leave(index, ExitReason::Unknown);
                let gone = self.clients.remove(index);
                if let Some(user) = gone.user {
                    self.give_back(self.door.gate.server(), user);
                }
            } else {
                index += 1;
            }
        }
    }

    /// A client that has joined sent what cannot be read. The message is dropped, and a
    /// client that goes on is let go: then true.
    fn unreadable(&mut self, index: usize, error: &FrameError) -> bool {
        let now = (self.clock)();
        let client = &mut self.clients[index];
        if let Some(user) = client.user {
            let what = format!("a message of user {user} was dropped: {error}");
            self.lines.warn(Caused::Unreadable, user, now, &what);
        }
        if now - client.unreadable.1 >= quiet::WINDOW {
            client.unreadable = (0, now);
        }
        client.unreadable.0 += 1;
        let is_over = client.unreadable.0 > MOST_UNREADABLE;
        if is_over {
            client.connection.close(PROTOCOL, UNREADABLE_REASON);
        }
        is_over
    }

    fn handle(&mut self, index: usize, message: ToServer) {
        match message {
            ToServer::Join {
                build_id,
                ticket,
                data,
                locale,
                platform,
            } => {
                if self.clients[index].view.player().is_some() {
                    return;
                }
                if build_id != build::id() {
                    let reason = build::wrong_build(&build_id, build::id());
                    let connection = &mut self.clients[index].connection;
                    connection.close(close::BUILD_MISMATCH, &reason);
                    return;
                }
                // Who is joining is what the ticket says, and nothing the client says.
                let seat = match self.door.gate.admit(&ticket) {
                    Ok(seat) => seat,
                    Err(refusal) => {
                        let reason = refusal.to_string();
                        let connection = &mut self.clients[index].connection;
                        connection.close(close_code(refusal), &reason);
                        return;
                    }
                };
                // A user is in a server once. One who joins again, as from a second
                // window, takes the place of the connection that was here: that one is
                // told why and its player goes, and since the user still has the seat,
                // the coordinator is not told of a leave, unless the user was teleported
                // from here to here and has a seat for each.
                for other in 0..self.clients.len() {
                    if other == index || self.clients[other].user != Some(seat.user) {
                        continue;
                    }
                    let replaced = &mut self.clients[other];
                    replaced.user = None;
                    let here = self.door.gate.server();
                    let twice = replaced.departing.is_some_and(|to| to.server == here);
                    replaced
                        .connection
                        .close(close::JOINED_ELSEWHERE, JOINED_ELSEWHERE_REASON);
                    self.leave(other, ExitReason::Unknown);
                    if twice {
                        self.give_back(here, seat.user);
                    }
                }
                let seated = self.clients.iter().filter(|c| c.here().is_some()).count();
                if self.door.max_players.is_some_and(|most| seated >= most) {
                    let connection = &mut self.clients[index].connection;
                    connection.close(close::FULL, FULL_REASON);
                    self.give_back(self.door.gate.server(), seat.user);
                    return;
                }
                if !self.expects(seat.user) {
                    let connection = &mut self.clients[index].connection;
                    connection.close(close::FULL, DRAINING_REASON);
                    self.give_back(self.door.gate.server(), seat.user);
                    return;
                }
                let arrival = self.arrival(&seat, &data);
                let arrived = arrival.is_some();
                self.clients[index].record = Some(UserRecord {
                    user: seat.user,
                    name: seat.name.clone(),
                    display_name: seat.display_name.clone(),
                });
                let user = User {
                    name: seat.name,
                    display_name: seat.display_name,
                    user_id: seat.user.0,
                };
                let joined = self
                    .runtime
                    .add_arriving_player(&user, arrival, &locale, Platform::of_code(platform))
                    .map_err(|error| error.to_string())
                    .and_then(|player| {
                        // The player's settings, and the starter scripts into its
                        // `PlayerScripts` and its characters.
                        starter::attach(self.runtime.model(), player)
                            .map_err(|error| error.to_string())?;
                        Ok(player)
                    });
                match joined {
                    Ok(player) => {
                        self.clients[index].connection.settle();
                        let now = (self.clock)();
                        if self.lines.may(Caused::Joined, seat.user, now) {
                            eprintln!("game server: user {} joined", seat.user);
                        }
                        (self.door.notices)(&ServerNotice::Joined {
                            game: self.door.gate.game(),
                            server: self.door.gate.server(),
                            user: seat.user,
                        });
                        self.clients[index].view.set_player(player);
                        self.clients[index].user = Some(seat.user);
                        self.clients[index].came = (self.clock)();
                        // One that `PlayerAdded` turned away is told nothing of the
                        // place.
                        self.kick();
                        if self.clients[index].here().is_none() {
                            return;
                        }
                        // Everything the client is told of the tree, the new player
                        // and its character included, and then which player is the
                        // client's. The others hear of the new player now too.
                        self.send();
                        let player = self.replicator.name(player);
                        let server = self.facts(arrived);
                        self.send_to(index, &ToClient::LocalPlayer { player, server });
                        // What was measured before that the client could give to nobody.
                        self.clients[index].measured = None;
                    }
                    Err(error) => {
                        warn(&format!("a player could not join: {error}"));
                        let connection = &mut self.clients[index].connection;
                        connection.close(close::JOIN_FAILED, "the join failed");
                    }
                }
            }
            ToServer::Parts { sequence, parts } => self.parts_arrived(index, sequence, &parts),
            ToServer::Sound {
                sound,
                playing,
                from_start,
            } => {
                let sound = self.replicator.instance(sound);
                if let Some(sound) = sound.filter(|id| self.clients[index].view.knows(*id)) {
                    let played = SoundPlayed {
                        sound,
                        playing,
                        from_start,
                    };
                    if let Some(player) = self.clients[index].here() {
                        self.runtime.play_for_client(player, played);
                    }
                }
            }
            ToServer::Remote(call) => self.remote_arrived(index, call),
            ToServer::StreamAround { number, position } => {
                if self.clients[index].here().is_some() {
                    let view = &mut self.clients[index].view;
                    view.stream_around_for_client(position, number);
                }
            }
            ToServer::Paused(paused) => {
                if self.clients[index].here().is_some() {
                    let mut model = self.runtime.model().borrow_mut();
                    self.clients[index].view.accept_paused(&mut model, paused);
                }
            }
            ToServer::LowMemory(low) => {
                let model = self.runtime.model().borrow();
                self.clients[index].view.set_low_memory(&model, low);
            }
            ToServer::Teleport(wish) => self.teleport_wished(index, wish),
            ToServer::Moved(movement) => {
                let Some(part) = self.replicator.instance(movement.root) else {
                    return;
                };
                let now = self.runtime.time();
                let mut model = self.runtime.model().borrow_mut();
                let verdict = self.clients[index].view.accept_movement(
                    &mut model,
                    part,
                    &movement,
                    &self.limits,
                    now,
                );
                // A refused movement is answered with a correction when the client
                // is next told.
                if let Verdict::Taken(Some(humanoid)) = verdict {
                    self.followers
                        .moved(&mut model, humanoid, movement.velocity);
                }
            }
            ToServer::Humanoid {
                humanoid,
                states,
                floor_material,
                jump,
            } => {
                let Some(humanoid) = self.replicator.instance(humanoid) else {
                    return;
                };
                let mut model = self.runtime.model().borrow_mut();
                let view = &mut self.clients[index].view;
                if view.accept_humanoid(&mut model, humanoid, floor_material, jump) {
                    let entered = view.accept_states(&mut model, humanoid, &states);
                    for (old, new) in &entered {
                        self.followers.entered(&mut model, humanoid, *old, *new);
                    }
                    let entered: Vec<_> = entered.into_iter().map(|(_, new)| new).collect();
                    self.replicator.states_entered(humanoid, &entered);
                }
            }
            ToServer::Ask {
                what,
                about,
                numbers,
            } => {
                // About an instance that is gone, it asks for nothing.
                let about = about.map(|about| self.replicator.instance(about));
                let player = self.clients[index].here();
                if about != Some(None) {
                    let request = Request::from_parts(what, about.flatten(), numbers);
                    if let Some((player, request)) = player.zip(request) {
                        self.runtime.answer(player, request);
                    }
                }
            }
            ToServer::Animation { animator, tracks } => {
                let Some(animator) = self.replicator.instance(animator) else {
                    return;
                };
                let owned = {
                    let model = self.runtime.model().borrow();
                    self.clients[index].view.owns_animator(&model, animator)
                };
                if owned {
                    let tracks: Vec<TrackMirror> = tracks.iter().map(tracks::mirror).collect();
                    self.runtime.mirror_tracks(animator, &tracks);
                }
            }
        }
    }
}
