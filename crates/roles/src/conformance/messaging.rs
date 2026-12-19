//! The checks every [`Messaging`] must pass. Each takes a fresh backing, something
//! endpoints are made from, and a way to make an endpoint on it; every endpoint of
//! one backing is a game server of the same messaging.
//!
//! A check that a message did not arrive publishes a later message, a marker, and
//! waits for it: a message that was going to arrive would have come first.

use crate::{
    GameId, Message, Messaging, MessagingError, MessagingEvent, MessagingRequest, RequestId, Topic,
    MAX_MESSAGE_LEN, MAX_TOPIC_LEN,
};

use super::{nap, PATIENCE};

/// An endpoint whose requests are waited for, for tests only. Messages that arrive
/// are kept in [`received`](Self::received).
pub struct Endpoint<M> {
    pub messaging: M,
    pub received: Vec<Message>,
    done: Vec<(RequestId, Result<(), MessagingError>)>,
}

impl<M: Messaging> Endpoint<M> {
    pub fn new(messaging: M) -> Self {
        Endpoint {
            messaging,
            received: Vec::new(),
            done: Vec::new(),
        }
    }

    fn take(&mut self) {
        for event in self.messaging.poll() {
            match event {
                MessagingEvent::Done(id, outcome) => self.done.push((id, outcome)),
                MessagingEvent::Message(message) => self.received.push(message),
            }
        }
    }

    /// Polls until a request is done. Panics if it never is.
    pub fn wait(&mut self, id: RequestId) -> Result<(), MessagingError> {
        for _ in 0..PATIENCE {
            self.take();
            if let Some(at) = self.done.iter().position(|(done, _)| *done == id) {
                return self.done.remove(at).1;
            }
            nap();
        }
        panic!("{id:?} was never done");
    }

    pub fn ask(&mut self, request: MessagingRequest) -> Result<(), MessagingError> {
        let id = self.messaging.request(request);
        self.wait(id)
    }

    pub fn subscribe(&mut self, topic: &Topic) {
        self.ask(MessagingRequest::Subscribe(topic.clone()))
            .unwrap();
    }

    pub fn unsubscribe(&mut self, topic: &Topic) {
        self.ask(MessagingRequest::Unsubscribe(topic.clone()))
            .unwrap();
    }

    pub fn publish(&mut self, topic: &Topic, data: &[u8]) -> Result<(), MessagingError> {
        self.ask(MessagingRequest::Publish {
            topic: topic.clone(),
            data: data.to_vec(),
            sent_ms: 1_700_000_000_000,
        })
    }

    /// Polls until a message with these bytes has arrived, and hands out, and
    /// forgets, every message received up to and including it.
    pub fn until(&mut self, data: &[u8]) -> Vec<Message> {
        for _ in 0..PATIENCE {
            self.take();
            if let Some(at) = self.received.iter().position(|m| m.data == data) {
                return self.received.drain(..=at).collect();
            }
            nap();
        }
        panic!("the message {:?} never came", String::from_utf8_lossy(data));
    }
}

fn topic(game: u64, name: &str) -> Topic {
    Topic::new(GameId(game), name)
}

fn data(messages: &[Message]) -> Vec<&[u8]> {
    messages.iter().map(|m| m.data.as_slice()).collect()
}

pub fn a_message_reaches_every_subscriber_and_its_publisher<B, M: Messaging>(
    backing: &B,
    connect: impl Fn(&B) -> M,
) {
    let mut a = Endpoint::new(connect(backing));
    let mut b = Endpoint::new(connect(backing));
    let mut c = Endpoint::new(connect(backing));
    let news = topic(1, "news");
    a.subscribe(&news);
    b.subscribe(&news);
    c.publish(&news, b"hello").unwrap();
    let expected = Message {
        topic: news.clone(),
        data: b"hello".to_vec(),
        sent_ms: 1_700_000_000_000,
    };
    assert_eq!(a.until(b"hello"), std::slice::from_ref(&expected));
    assert_eq!(b.until(b"hello"), [expected]);
    a.publish(&news, b"mine").unwrap();
    assert_eq!(data(&a.until(b"mine")), [b"mine"]);
    assert_eq!(data(&b.until(b"mine")), [b"mine"]);
    // The publisher hears nothing on a topic it has not subscribed to.
    let marker = topic(1, "marker");
    c.subscribe(&marker);
    a.publish(&marker, b"end").unwrap();
    assert_eq!(data(&c.until(b"end")), [b"end"]);
}

pub fn one_game_does_not_hear_another<B, M: Messaging>(backing: &B, connect: impl Fn(&B) -> M) {
    let mut ours = Endpoint::new(connect(backing));
    let mut theirs = Endpoint::new(connect(backing));
    ours.subscribe(&topic(1, "news"));
    theirs.subscribe(&topic(2, "news"));
    theirs.publish(&topic(2, "news"), b"theirs").unwrap();
    theirs.publish(&topic(u64::MAX, "news"), b"far").unwrap();
    theirs.publish(&topic(1, "news"), b"ours").unwrap();
    assert_eq!(data(&ours.until(b"ours")), [b"ours"]);
    assert_eq!(data(&theirs.until(b"theirs")), [b"theirs"]);
}

pub fn topics_are_apart<B, M: Messaging>(backing: &B, connect: impl Fn(&B) -> M) {
    let mut a = Endpoint::new(connect(backing));
    let mut b = Endpoint::new(connect(backing));
    a.subscribe(&topic(1, "one"));
    // Names that only a careless key would run together.
    b.publish(&topic(1, "on"), b"x").unwrap();
    b.publish(&topic(1, "one:"), b"y").unwrap();
    b.publish(&topic(1, "ONE"), b"z").unwrap();
    b.publish(&topic(1, "one"), b"end").unwrap();
    assert_eq!(data(&a.until(b"end")), [b"end"]);
}

pub fn a_message_sent_while_not_subscribed_is_lost<B, M: Messaging>(
    backing: &B,
    connect: impl Fn(&B) -> M,
) {
    let mut listener = Endpoint::new(connect(backing));
    let mut sender = Endpoint::new(connect(backing));
    let news = topic(1, "news");
    sender.publish(&news, b"before").unwrap();
    listener.subscribe(&news);
    sender.publish(&news, b"during").unwrap();
    assert_eq!(data(&listener.until(b"during")), [b"during"]);
    listener.unsubscribe(&news);
    sender.publish(&news, b"after").unwrap();
    let marker = topic(1, "marker");
    listener.subscribe(&marker);
    sender.publish(&marker, b"end").unwrap();
    assert_eq!(data(&listener.until(b"end")), [b"end"]);
}

pub fn subscribing_twice_is_one_subscription<B, M: Messaging>(
    backing: &B,
    connect: impl Fn(&B) -> M,
) {
    let mut a = Endpoint::new(connect(backing));
    let news = topic(1, "news");
    a.subscribe(&news);
    a.subscribe(&news);
    a.publish(&news, b"once").unwrap();
    a.publish(&news, b"end").unwrap();
    assert_eq!(data(&a.until(b"end")), [&b"once"[..], b"end"]);
}

pub fn the_limits_are_roblox_s<B, M: Messaging>(backing: &B, connect: impl Fn(&B) -> M) {
    let mut a = Endpoint::new(connect(backing));
    let refused = |outcome| matches!(outcome, Err(MessagingError::Refused(_)));
    assert!(refused(a.publish(&topic(1, ""), b"x")));
    let long = "t".repeat(MAX_TOPIC_LEN + 1);
    assert!(refused(a.publish(&topic(1, &long), b"x")));
    assert!(refused(a.ask(MessagingRequest::Subscribe(topic(1, &long)))));
    assert!(refused(
        a.publish(&topic(1, "news"), &[0; MAX_MESSAGE_LEN + 1])
    ));
    // At the limits, and with characters of more than one byte, it is sent.
    let widest = "é".repeat(MAX_TOPIC_LEN);
    a.subscribe(&topic(1, &widest));
    let biggest = vec![7; MAX_MESSAGE_LEN];
    a.publish(&topic(1, &widest), &biggest).unwrap();
    assert_eq!(data(&a.until(&biggest)), [biggest.as_slice()]);
}

pub fn every_request_is_done_once_and_in_order<B, M: Messaging>(
    backing: &B,
    connect: impl Fn(&B) -> M,
) {
    let mut messaging = connect(backing);
    let news = topic(1, "news");
    let mut asked = vec![messaging.request(MessagingRequest::Subscribe(news.clone()))];
    for round in 0..20u8 {
        asked.push(messaging.request(MessagingRequest::Publish {
            topic: news.clone(),
            data: vec![round],
            sent_ms: 0,
        }));
    }
    asked.push(messaging.request(MessagingRequest::Subscribe(topic(1, ""))));
    let mut done = Vec::new();
    let mut received = Vec::new();
    for _ in 0..PATIENCE {
        for event in messaging.poll() {
            match event {
                MessagingEvent::Done(id, outcome) => done.push((id, outcome)),
                MessagingEvent::Message(message) => received.push(message.data[0]),
            }
        }
        if done.len() >= asked.len() && received.len() >= 20 {
            break;
        }
        nap();
    }
    let ids: Vec<RequestId> = done.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, asked);
    assert!(done[..asked.len() - 1]
        .iter()
        .all(|(_, outcome)| outcome.is_ok()));
    assert!(matches!(
        done.last(),
        Some((_, Err(MessagingError::Refused(_))))
    ));
    // One publisher's messages on one topic arrive in the order sent.
    assert_eq!(received, (0..20).collect::<Vec<u8>>());
    assert!(messaging.poll().is_empty());
}

/// Makes one test of each messaging check. `$backing` makes a fresh backing and
/// `$connect` an endpoint on it. With `maybe`, `$backing` gives an `Option`, and a
/// test given `None` passes at once, saying so.
#[macro_export]
macro_rules! messaging_conformance {
    (maybe $backing:expr, $connect:expr) => {
        $crate::messaging_conformance!(@tests $backing, $connect;
            a_message_reaches_every_subscriber_and_its_publisher,
            one_game_does_not_hear_another,
            topics_are_apart,
            a_message_sent_while_not_subscribed_is_lost,
            subscribing_twice_is_one_subscription,
            the_limits_are_roblox_s,
            every_request_is_done_once_and_in_order,
        );
    };
    ($backing:expr, $connect:expr) => {
        $crate::messaging_conformance!(@tests Some($backing), $connect;
            a_message_reaches_every_subscriber_and_its_publisher,
            one_game_does_not_hear_another,
            topics_are_apart,
            a_message_sent_while_not_subscribed_is_lost,
            subscribing_twice_is_one_subscription,
            the_limits_are_roblox_s,
            every_request_is_done_once_and_in_order,
        );
    };
    (@tests $backing:expr, $connect:expr; $($check:ident,)*) => {
        $(
            #[test]
            fn $check() {
                match $backing {
                    Some(backing) => $crate::conformance::messaging::$check(&backing, $connect),
                    None => eprintln!("skipped: no server to test against"),
                }
            }
        )*
    };
}
