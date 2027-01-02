//! The relay over a path that is slow, stops or is cut, and what each end hears.

mod world;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use placewright_transport::close::{TIMED_OUT, UNREACHABLE};
use placewright_transport::conformance::{closed_wait, recv_wait, wait_until, Pair};
use placewright_transport::{Channel, Connection, Connector, Listener, Side};

/// Sends the client 100 kB/s of datagrams, each saying when it was sent, for `seconds`,
/// and gives how old each was when the client took it.
fn play(
    server: &mut dyn Connection,
    client: &mut dyn Connection,
    began: Instant,
    seconds: f64,
) -> Vec<f64> {
    let mut ages = Vec::new();
    let until = Instant::now() + Duration::from_secs_f64(seconds);
    while Instant::now() < until {
        let mut bytes = vec![0; 1000];
        bytes[..8].copy_from_slice(&began.elapsed().as_secs_f64().to_le_bytes());
        server.send(Channel::Unreliable, &bytes).unwrap();
        std::thread::sleep(Duration::from_millis(10));
        while let Some(bytes) = client.recv(Channel::Unreliable) {
            let sent = f64::from_le_bytes(bytes[..8].try_into().unwrap());
            ages.push(began.elapsed().as_secs_f64() - sent);
        }
        assert!(!client.is_closed() && !server.is_closed());
    }
    ages
}

/// How long a path may take to be quick again.
const PATIENCE: Duration = Duration::from_secs(20);

/// Both ends of a connection whose client has sent its join.
fn joined() -> (Pair, world::World) {
    let (mut pair, world) = world::pair();
    pair.client.send(Channel::Reliable, b"join").unwrap();
    assert_eq!(recv_wait(&mut *pair.server, Channel::Reliable), b"join");
    (pair, world)
}

/// How old half of them were at most. The oldest tells of a machine too busy to run the
/// test for a while; how old any may be is tested in `mux` with a clock of the test's own.
fn usual(ages: &[f64]) -> f64 {
    let mut ages = ages.to_vec();
    ages.sort_by(f64::total_cmp);
    ages.get(ages.len() / 2).copied().unwrap_or(f64::MAX)
}

#[test]
fn a_slow_path_drops_old_datagrams_and_its_delay_does_not_grow() {
    let (mut pair, world) = joined();
    let began = Instant::now();
    // A quarter of what the game sends.
    world.link.rate.store(25_000, Ordering::SeqCst);
    play(&mut *pair.server, &mut *pair.client, began, 3.0);
    let before = world.link.crossed.load(Ordering::SeqCst);
    let ages = play(&mut *pair.server, &mut *pair.client, began, 4.0);
    // They would be seconds old if none were dropped.
    assert!(usual(&ages) < 0.8, "{}", usual(&ages));
    // Most of what the path carried was the game's. How much it carries depends on how busy
    // this machine is: that all it can is used is tested with a clock of the test's own.
    let crossed = world.link.crossed.load(Ordering::SeqCst) - before;
    let arrived = ages.len() as u64 * 1000;
    assert!(arrived * 4 > crossed * 3, "{arrived} bytes of {crossed}");
    assert!(ages.len() > 20, "{} arrived", ages.len());
    // A reliable message still arrives, though datagrams never stop.
    pair.server.send(Channel::Reliable, &[9; 5000]).unwrap();
    play(&mut *pair.server, &mut *pair.client, began, 1.5);
    let arrived = pair.client.recv(Channel::Reliable);
    assert!(
        arrived == Some(vec![9; 5000]),
        "the reliable message arrived"
    );
    // Once the path is quick again nothing is late.
    world.link.rate.store(0, Ordering::SeqCst);
    let quick = Instant::now();
    loop {
        let ages = play(&mut *pair.server, &mut *pair.client, began, 0.5);
        if usual(&ages) < 0.15 && ages.len() > 10 {
            break;
        }
        // At once by a clock of the test's own, as `mux` tests: a busy machine takes longer.
        let (usual, count) = (usual(&ages), ages.len());
        assert!(quick.elapsed() < PATIENCE, "{usual} old, {count} arrived");
    }
}

#[test]
fn a_path_that_stalls_for_a_while_brings_nothing_old_after() {
    let (mut pair, world) = joined();
    let began = Instant::now();
    play(&mut *pair.server, &mut *pair.client, began, 1.0);
    world.link.stalled.store(true, Ordering::SeqCst);
    let crossed = world.link.crossed.load(Ordering::SeqCst);
    let ages = play(&mut *pair.server, &mut *pair.client, began, 4.0);
    assert!(ages.len() < 10);
    world.link.stalled.store(false, Ordering::SeqCst);
    // What was under way when it stalled comes at once, and then only what is new.
    play(&mut *pair.server, &mut *pair.client, began, 0.5);
    let waited = world.link.crossed.load(Ordering::SeqCst) - crossed;
    assert!(waited < 200_000, "{waited} bytes of 400000 waited");
    let ages = play(&mut *pair.server, &mut *pair.client, began, 1.5);
    assert!(usual(&ages) < 0.15, "{}", usual(&ages));
    assert!(ages.len() > 30, "{} arrived", ages.len());
}

#[test]
fn a_client_the_server_does_not_read_is_held_back_and_still_hears_it() {
    let (mut pair, world) = joined();
    let sent: Vec<Vec<u8>> = (0..3000u32)
        .map(|number| number.to_le_bytes().repeat(2500))
        .collect();
    for message in &sent {
        pair.client.send(Channel::Reliable, message).unwrap();
    }
    // 30 MB. What leaves the client is what each on the way holds, and no more.
    let began = Instant::now();
    let ages = play(&mut *pair.server, &mut *pair.client, began, 3.0);
    let came = world.link.came.load(Ordering::SeqCst);
    assert!((2_000_000..6_000_000).contains(&came), "{came} bytes came");
    assert!(usual(&ages) < 0.15, "{}", usual(&ages));
    assert!(ages.len() > 100, "{} arrived", ages.len());
    pair.server.send(Channel::Reliable, b"news").unwrap();
    assert_eq!(recv_wait(&mut *pair.client, Channel::Reliable), b"news");

    for (number, message) in sent.iter().enumerate() {
        let came = recv_wait(&mut *pair.server, Channel::Reliable);
        assert!(came == *message, "message {number}");
    }
}

#[test]
fn a_place_larger_than_a_relay_may_hold_waits_at_the_server_and_comes_whole() {
    let (mut pair, _world) = joined();
    let part = vec![5; 15_000_000];
    for _ in 0..5 {
        pair.server.send(Channel::Reliable, &part).unwrap();
    }
    for _ in 0..5 {
        assert!(recv_wait(&mut *pair.client, Channel::Reliable) == part);
    }
    pair.server.close(3, "that was all");
    assert_eq!(closed_wait(&*pair.client).code, 3);
}

#[test]
fn a_path_that_goes_dead_closes_both_ends() {
    let (pair, world) = joined();
    world.link.stalled.store(true, Ordering::SeqCst);
    let began = Instant::now();
    let at_client = closed_wait(&*pair.client);
    assert_eq!((at_client.by, at_client.code), (Side::Local, TIMED_OUT));
    let at_server = closed_wait(&*pair.server);
    assert_eq!(at_server.code, TIMED_OUT);
    let took = began.elapsed().as_secs_f64();
    assert!((8.0..14.0).contains(&took), "{took}");
}

#[test]
fn an_idle_connection_lives() {
    let (mut pair, _world) = joined();
    std::thread::sleep(Duration::from_secs(13));
    assert!(!pair.client.is_closed() && !pair.server.is_closed());
    pair.client.send(Channel::Reliable, b"still here").unwrap();
    let heard = recv_wait(&mut *pair.server, Channel::Reliable);
    assert_eq!(heard, b"still here");
}

#[test]
fn the_round_trip_is_of_the_whole_way() {
    let (pair, _world) = joined();
    wait_until("both to measure it", || {
        pair.client.round_trip().is_some() && pair.server.round_trip().is_some()
    });
    assert!(pair.client.round_trip().unwrap() < 1.0);
}

#[test]
fn a_client_that_asks_for_nothing_is_let_go() {
    let mut world = world::world_with(Duration::from_millis(300));
    let client = world.connector.connect(&world.address).unwrap();
    let why = closed_wait(&*client);
    assert_eq!((why.by, why.code), (Side::Remote, UNREACHABLE));
    assert_eq!(world.joined.load(Ordering::SeqCst), 0);

    // One that sends its join is carried on.
    let mut client = world.connector.connect(&world.address).unwrap();
    client.send(Channel::Reliable, b"join").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert!(!client.is_closed());
    assert_eq!(world.joined.load(Ordering::SeqCst), 1);
}

#[test]
fn a_coordinator_that_is_not_there_or_is_no_relay_is_an_error_in_words() {
    let mut world = world::world();
    let without = world.listener.address().to_owned();
    assert!(world.connector.connect(&without).is_err());

    let port = {
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        gone.local_addr().unwrap().port()
    };
    let mut nowhere = placewright_websocket::WebSocketConnector::new("127.0.0.1", port, None);
    let client = nowhere.connect(&world.address).unwrap();
    let why = closed_wait(&*client);
    assert_eq!((why.by, why.code), (Side::Local, UNREACHABLE));
    assert!(why.reason.contains("cannot connect"), "{}", why.reason);
}
