//! The client's end of remotes: what its scripts fired goes to the server, and what the
//! server's fired goes to them.

use placewright_core::remote::RemoteMessage;
use placewright_replication::{
    too_large_for_a_datagram, ToServer, WireRemote, MOST_FROM_CLIENT, MOST_UNRELIABLE,
};
use placewright_script::OutputLevel;
use placewright_transport::{Channel, MessageConnection};

use crate::Client;

impl Client {
    /// Hands the scripts what the server's scripts used of a remote.
    pub(crate) fn remote_arrived(&mut self, call: WireRemote) {
        let asked = match &call {
            WireRemote::Invoke { call, .. } => Some(*call),
            _ => None,
        };
        let decode = Some(placewright_classdata::wire::decode_other as _);
        let message = call.into_message(&|net| self.mirror.instance(net), decode);
        let why = match message {
            Ok(Some(message)) => return self.runtime.receive_remote(message, None),
            Ok(None) => "the client does not have this RemoteFunction",
            Err(error) => {
                self.warn(&format!("a remote call was dropped: {error}"));
                "the arguments could not be read"
            }
        };
        if let Some(call) = asked {
            let result = Err(why.to_owned());
            // A connection that closed says so when it is next read.
            let _ = self.say(WireRemote::Return { call, result });
        }
    }

    fn say(&mut self, call: WireRemote) -> Result<(), String> {
        let unreliable = matches!(
            call,
            WireRemote::Event {
                reliable: false,
                ..
            }
        );
        let message = ToServer::Remote(call);
        let sent = if unreliable {
            self.connection.send_datagram_message(&message).map(drop)
        } else {
            self.connection.send_message(Channel::Reliable, &message)
        };
        sent.map_err(|error| format!("cannot reach the game server: {error}"))
    }

    /// Sends what the scripts used of remotes since the last time, in order, after the
    /// sounds they played that everyone is to hear.
    pub(crate) fn send_remotes(&mut self) -> Result<(), String> {
        for played in self.runtime.take_sounds_played() {
            let Some(sound) = self.mirror.name(played.sound) else {
                continue;
            };
            let message = ToServer::Sound {
                sound,
                playing: played.playing,
                from_start: played.from_start,
            };
            self.connection
                .send_message(Channel::Reliable, &message)
                .map_err(|error| format!("cannot reach the game server: {error}"))?;
        }
        self.send_wishes()?;
        for (_, message) in self.runtime.take_remotes() {
            let encode = Some(placewright_classdata::wire::encode_other as _);
            let wire = WireRemote::from_message(&message, &|id| self.mirror.name(id), encode);
            let why = match wire {
                None => "the server does not have this RemoteFunction".to_owned(),
                Some(WireRemote::Event {
                    reliable: false,
                    args,
                    ..
                }) if args.len() > MOST_UNRELIABLE => {
                    let text = too_large_for_a_datagram(args.len());
                    self.runtime.output(OutputLevel::Warn, &text);
                    continue;
                }
                Some(wire) if wire.size() > MOST_FROM_CLIENT => {
                    let text = format!(
                        "a remote's arguments take more than the {MOST_FROM_CLIENT} bytes a client may send"
                    );
                    self.runtime.output(OutputLevel::Error, &text);
                    text
                }
                Some(wire) => {
                    self.say(wire)?;
                    continue;
                }
            };
            match message {
                // The script that waits hears of it at once.
                RemoteMessage::Invoke { call, .. } => {
                    let result = Err(why);
                    let answer = RemoteMessage::Return { call, result };
                    self.runtime.receive_remote(answer, None);
                }
                RemoteMessage::Return { call, .. } => {
                    let result = Err(why);
                    self.say(WireRemote::Return { call, result })?;
                }
                RemoteMessage::Event { .. } => {}
            }
        }
        Ok(())
    }

    /// Leaves if a script of the client kicked its own player: closes the connection and
    /// fails with the script's words.
    pub(crate) fn leave_if_kicked(&mut self) -> Result<(), String> {
        let Some((_, message)) = self.runtime.take_kicked().into_iter().next() else {
            return Ok(());
        };
        self.connection.close(0, "");
        Err(message.unwrap_or_else(|| "You left the game.".to_owned()))
    }
}
