//! Redis messaging and memory store against the checks every implementation must
//! pass, and what only a server shows: a message published on one game server
//! arrives on another, and a subscription whose connection drops comes back.
//!
//! The tests need a Redis server whose URL is in `PLACEWRIGHT_TEST_REDIS`; without
//! it each passes at once, saying it was skipped. `scripts/db-check.sh` starts a
//! throwaway server and runs them. Each test uses a key prefix of its own.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use placewright_netstore::{RedisMemoryStore, RedisMessaging};
use placewright_roles::conformance::Endpoint;
use placewright_roles::{GameId, Messaging, MessagingEvent, MessagingRequest, Topic};

/// The test server's URL and a prefix no other test uses.
struct Backing {
    url: String,
    prefix: String,
}

fn fresh() -> Option<Backing> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let url = std::env::var("PLACEWRIGHT_TEST_REDIS")
        .ok()
        .filter(|url| !url.is_empty())?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let prefix = format!(
        "test-{}-{}-{nanos}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    Some(Backing { url, prefix })
}

fn messaging(backing: &Backing) -> RedisMessaging {
    RedisMessaging::connect(&backing.url, &backing.prefix).unwrap()
}

fn memory(backing: &Backing) -> RedisMemoryStore {
    RedisMemoryStore::connect(&backing.url, &backing.prefix).unwrap()
}

mod messaging_checks {
    use super::*;
    placewright_roles::messaging_conformance!(maybe fresh(), messaging);
}

mod memory_checks {
    use super::*;
    placewright_roles::memory_store_conformance!(maybe fresh(), memory);
}

#[test]
fn a_message_published_on_one_game_server_arrives_on_another() {
    let Some(backing) = fresh() else {
        return eprintln!("skipped: no Redis to test against");
    };
    let mut first = Endpoint::new(messaging(&backing));
    let mut second = Endpoint::new(messaging(&backing));
    let topic = Topic::new(GameId(7), "Announcements");
    second.subscribe(&topic);
    first
        .ask(MessagingRequest::Publish {
            topic: topic.clone(),
            data: br#"{"text":"hello"}"#.to_vec(),
            sent_ms: 1_234,
        })
        .unwrap();
    let got = second.until(br#"{"text":"hello"}"#);
    assert_eq!((got[0].topic.clone(), got[0].sent_ms), (topic, 1_234));
}

#[test]
fn a_subscription_whose_connection_drops_comes_back() {
    let Some(backing) = fresh() else {
        return eprintln!("skipped: no Redis to test against");
    };
    let mut listener = Endpoint::new(messaging(&backing));
    let mut sender = Endpoint::new(messaging(&backing));
    let topic = Topic::new(GameId(1), "news");
    listener.subscribe(&topic);
    // Ends every subscribing connection on the server, as a restart would.
    let client = redis::Client::open(backing.url.as_str()).unwrap();
    let mut admin = client.get_connection().unwrap();
    redis::cmd("CLIENT")
        .arg("KILL")
        .arg("TYPE")
        .arg("pubsub")
        .query::<i64>(&mut admin)
        .unwrap();
    // What is published while it is down is lost; it hears again within seconds.
    let start = Instant::now();
    loop {
        sender
            .ask(MessagingRequest::Publish {
                topic: topic.clone(),
                data: b"again".to_vec(),
                sent_ms: 0,
            })
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let heard = listener.messaging.poll().into_iter().any(
            |event| matches!(event, MessagingEvent::Message(message) if message.data == b"again"),
        );
        if heard {
            break;
        }
        assert!(
            start.elapsed().as_secs() < 15,
            "the subscription never came back"
        );
    }
}

#[test]
fn a_server_that_cannot_be_reached_is_an_error_of_connect_that_hides_the_password() {
    for result in [
        RedisMessaging::connect("redis://:hunter2@127.0.0.1:1", "x").map(|_| ()),
        RedisMemoryStore::connect("redis://:hunter2@127.0.0.1:1", "x").map(|_| ()),
    ] {
        let Err(why) = result else {
            panic!("connected to nothing");
        };
        assert!(
            why.contains("cannot reach") && why.contains("127.0.0.1:1"),
            "{why}"
        );
        assert!(!why.contains("hunter2"), "{why}");
    }
}
