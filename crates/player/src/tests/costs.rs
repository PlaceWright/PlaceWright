//! Not checks: what a turn and a walk cost, printed.

use super::connections::*;
use super::*;

/// Not a check: prints what a server's turn costs on the Baseplate with one client
/// joined. Run it with `cargo test -p placewright-player --release -- --ignored
/// --nocapture cost`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_a_turn_on_the_baseplate() {
    let Some(place) = baseplate() else {
        return;
    };
    let (mut server, mut client) = joined(place);
    client.start_scripts(Wanted::ALL).unwrap();
    let frame = |server: &mut GameServer, client: &mut Client| {
        server.pump_steps(1);
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
    };
    for _ in 0..120 {
        frame(&mut server, &mut client);
    }
    // Nothing changes: only the telling is timed.
    let turns = 2000;
    let started = std::time::Instant::now();
    for _ in 0..turns {
        server.send();
    }
    let telling = started.elapsed().as_secs_f64() / f64::from(turns) * 1e6;
    // A whole turn of the server, with the character standing.
    let mut whole = 0.0;
    for _ in 0..600 {
        let started = std::time::Instant::now();
        server.pump_steps(1);
        whole += started.elapsed().as_secs_f64();
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
    }
    println!(
        "telling one client with nothing changed: {telling:.3} microseconds a turn; a whole server turn: {:.1}",
        whole / 600.0 * 1e6
    );
}

/// Not a check: prints what crosses from the client to the server while the
/// character walks, and what a server turn costs then. Run it with `cargo test -p
/// placewright-player --release -- --ignored --nocapture walking`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_walking() {
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let mut pair = {
        let counts = Rc::clone(&counts);
        let place = baseplate().unwrap_or_else(place);
        Pair::over(place, move |connection| {
            Box::new(Counting {
                inner: connection,
                counts,
            })
        })
    };
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(60);
    *counts.borrow_mut() = (0, 0, 0);
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    let mut server_time = 0.0;
    let frames = 600;
    for index in 0..frames {
        // Turn now and then, so that the walk and its animation change.
        if index % 120 == 60 {
            pair.client.runtime.push_input(InputEvent::KeyDown(Key::D));
        }
        if index % 120 == 90 {
            pair.client.runtime.push_input(InputEvent::KeyUp(Key::D));
        }
        let started = std::time::Instant::now();
        pair.server.pump_steps(1);
        server_time += started.elapsed().as_secs_f64();
        pair.client.receive().unwrap();
        pair.client.runtime.step(Pace::step_length());
        pair.client.send().unwrap();
        pair.client.runtime.render_step(Pace::step_length());
    }
    let (datagrams, datagram_bytes, reliable_bytes) = *counts.borrow();
    let seconds = f64::from(frames) / 60.0;
    println!(
        "walking: {:.0} datagrams a second, {:.0} bytes a second of datagrams and {:.0} of reliable messages; a server turn {:.1} microseconds",
        datagrams as f64 / seconds,
        datagram_bytes as f64 / seconds,
        reliable_bytes as f64 / seconds,
        server_time / f64::from(frames) * 1e6
    );
}
