//! Messaging: what `MessagingService` stands on. A game server publishes a message
//! on a topic, and every game server of the same game subscribed to that topic
//! receives it, its own included.
//!
//! Delivery is best effort, as Roblox documents it: a message reaches the
//! subscriptions that are in place when it is published and are still in place when
//! it arrives. Nothing is kept for a subscriber that was not listening.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use crate::{GameId, RequestId};

/// The most bytes a message may hold, Roblox's 1 kB.
pub const MAX_MESSAGE_LEN: usize = 1024;

/// The most characters a topic's name may have; it needs at least one.
pub const MAX_TOPIC_LEN: usize = 80;

/// A channel messages are published on. The game id is part of it, so one game
/// never hears another's messages.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Topic {
    pub game: GameId,
    /// The name a script gives `PublishAsync` and `SubscribeAsync`.
    pub name: String,
}

impl Topic {
    pub fn new(game: GameId, name: impl Into<String>) -> Self {
        Topic {
            game,
            name: name.into(),
        }
    }
}

/// One message as it is received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub topic: Topic,
    /// Bytes the messaging does not read: whoever publishes chooses the encoding.
    pub data: Vec<u8>,
    /// When it was sent, in milliseconds since the Unix epoch, as the publisher said.
    pub sent_ms: u64,
}

/// One thing asked of the messaging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessagingRequest {
    /// Sends a message to every subscription to the topic. Done once the message
    /// has been handed on, as `PublishAsync` returns once the backend has it.
    Publish {
        topic: Topic,
        data: Vec<u8>,
        sent_ms: u64,
    },
    /// Starts receiving the topic's messages. Done once the subscription is in
    /// place: a message published after that is received. Subscribing to a topic
    /// already subscribed to changes nothing.
    Subscribe(Topic),
    /// Stops receiving the topic's messages. No message of it is handed out after
    /// this is done.
    Unsubscribe(Topic),
}

/// A request that did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MessagingError {
    /// The request breaks a limit: a topic of no characters or more than
    /// [`MAX_TOPIC_LEN`], or a message of more than [`MAX_MESSAGE_LEN`] bytes.
    Refused(String),
    /// The messaging could not carry it out.
    Failed(String),
}

impl fmt::Display for MessagingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MessagingError::Refused(why) => write!(f, "the message was refused: {why}"),
            MessagingError::Failed(why) => write!(f, "the messaging failed: {why}"),
        }
    }
}

impl std::error::Error for MessagingError {}

/// What a poll hands out, in the order it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessagingEvent {
    /// A request is done, or failed.
    Done(RequestId, Result<(), MessagingError>),
    /// A message on a topic subscribed to.
    Message(Message),
}

/// One game server's way to publish and subscribe. Nothing here waits: a request is
/// handed over and its outcome collected by a later poll, with the messages that
/// have arrived. Every request gets exactly one [`MessagingEvent::Done`].
pub trait Messaging {
    /// Asks for something. Returns at once, before it is carried out.
    fn request(&mut self, request: MessagingRequest) -> RequestId;

    /// What has happened since the last call, oldest first. Returns at once.
    fn poll(&mut self) -> Vec<MessagingEvent>;
}

/// Checks a request against Roblox's limits, which every implementation applies.
pub fn check_request(request: &MessagingRequest) -> Result<(), MessagingError> {
    let topic = match request {
        MessagingRequest::Publish { topic, data, .. } => {
            if data.len() > MAX_MESSAGE_LEN {
                return Err(MessagingError::Refused(format!(
                    "a message holds at most {MAX_MESSAGE_LEN} bytes, not {}",
                    data.len()
                )));
            }
            topic
        }
        MessagingRequest::Subscribe(topic) | MessagingRequest::Unsubscribe(topic) => topic,
    };
    let len = topic.name.chars().count();
    if len == 0 || len > MAX_TOPIC_LEN {
        return Err(MessagingError::Refused(format!(
            "a topic has 1 to {MAX_TOPIC_LEN} characters, not {len}"
        )));
    }
    Ok(())
}

/// What the endpoints of one [`InProcessMessageHub`] share.
#[derive(Debug, Default)]
struct Hub {
    /// Each endpoint's subscriptions and the messages waiting for it, by its number.
    endpoints: HashMap<u64, Inbox>,
    last_endpoint: u64,
}

#[derive(Debug, Default)]
struct Inbox {
    topics: BTreeSet<Topic>,
    waiting: Vec<Message>,
}

/// Messaging between game servers in one process. Each game server gets an
/// endpoint from [`connect`](InProcessMessageHub::connect); a message published on
/// one reaches every endpoint of the hub subscribed to its topic. The hub may be
/// shared between threads.
#[derive(Clone, Debug, Default)]
pub struct InProcessMessageHub {
    hub: Arc<Mutex<Hub>>,
}

impl InProcessMessageHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// A new endpoint, subscribed to nothing.
    pub fn connect(&self) -> InProcessMessaging {
        let mut hub = self.hub.lock().unwrap_or_else(PoisonError::into_inner);
        hub.last_endpoint += 1;
        let endpoint = hub.last_endpoint;
        hub.endpoints.insert(endpoint, Inbox::default());
        InProcessMessaging {
            hub: self.hub.clone(),
            endpoint,
            last_request: 0,
            queued: Vec::new(),
        }
    }
}

/// One endpoint of an [`InProcessMessageHub`]. A request is carried out by the next
/// poll, never as it is made, as a store's is.
#[derive(Debug)]
pub struct InProcessMessaging {
    hub: Arc<Mutex<Hub>>,
    endpoint: u64,
    last_request: u64,
    queued: Vec<(RequestId, MessagingRequest)>,
}

impl Messaging for InProcessMessaging {
    fn request(&mut self, request: MessagingRequest) -> RequestId {
        self.last_request += 1;
        let id = RequestId(self.last_request);
        self.queued.push((id, request));
        id
    }

    fn poll(&mut self) -> Vec<MessagingEvent> {
        let mut hub = self.hub.lock().unwrap_or_else(PoisonError::into_inner);
        let mut events = Vec::new();
        for (id, request) in std::mem::take(&mut self.queued) {
            let outcome = check_request(&request).map(|()| match request {
                MessagingRequest::Publish {
                    topic,
                    data,
                    sent_ms,
                } => {
                    for inbox in hub.endpoints.values_mut() {
                        if inbox.topics.contains(&topic) {
                            inbox.waiting.push(Message {
                                topic: topic.clone(),
                                data: data.clone(),
                                sent_ms,
                            });
                        }
                    }
                }
                MessagingRequest::Subscribe(topic) => {
                    hub.endpoints
                        .entry(self.endpoint)
                        .or_default()
                        .topics
                        .insert(topic);
                }
                MessagingRequest::Unsubscribe(topic) => {
                    if let Some(inbox) = hub.endpoints.get_mut(&self.endpoint) {
                        inbox.topics.remove(&topic);
                        inbox.waiting.retain(|message| message.topic != topic);
                    }
                }
            });
            // A message of ours to ourselves comes before the word that it was sent.
            if let Some(inbox) = hub.endpoints.get_mut(&self.endpoint) {
                events.extend(inbox.waiting.drain(..).map(MessagingEvent::Message));
            }
            events.push(MessagingEvent::Done(id, outcome));
        }
        if let Some(inbox) = hub.endpoints.get_mut(&self.endpoint) {
            events.extend(inbox.waiting.drain(..).map(MessagingEvent::Message));
        }
        events
    }
}

impl Drop for InProcessMessaging {
    fn drop(&mut self) {
        let mut hub = self.hub.lock().unwrap_or_else(PoisonError::into_inner);
        hub.endpoints.remove(&self.endpoint);
    }
}

#[cfg(test)]
mod tests {
    use super::InProcessMessageHub;

    crate::messaging_conformance!(InProcessMessageHub::new(), |hub: &InProcessMessageHub| hub
        .connect());
}
