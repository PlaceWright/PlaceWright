//! Not checks: what a turn and a walk cost, printed.

use placewright_testkit::links::CountSent;

use super::*;

/// Not a check: prints what a server's turn costs on the Baseplate with one client
/// joined. Run it with `cargo test -p placewright-player --release -- --ignored
/// --nocapture cost`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_a_turn_on_the_baseplate() {
    let (mut server, mut client) = joined(places::load(BASEPLATE));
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
        Pair::over(places::load(BASEPLATE), move |connection| {
            Box::new(CountSent {
                inner: connection,
                counts,
            })
        })
    };
    pair.enter();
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

/// The mean milliseconds of a client's frame that runs a step, and of one drawn between
/// two steps, over `rounds` of both.
fn frame_costs(server: &mut GameServer, client: &mut Client, rounds: u32) -> [f64; 2] {
    let mut spent = [0.0; 2];
    for _ in 0..rounds {
        server.pump_steps(1);
        for (at, (steps, into_next)) in [(1, 0.25), (0, 0.75)].into_iter().enumerate() {
            client.set_into_next(into_next);
            let started = std::time::Instant::now();
            client.frame(steps, Pace::step_length() / 2.0).unwrap();
            spent[at] += started.elapsed().as_secs_f64();
        }
    }
    spent.map(|spent| spent / f64::from(rounds) * 1e3)
}

/// Not a check: prints what a client's frame costs with 2,000 loose parts it simulates
/// on their way, and with 10,000 parts that stand still. Run it with `cargo test -p
/// placewright-player --release -- --ignored --nocapture showing`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_showing_what_moves() {
    let moving = r#"
        workspace.Gravity = 0
        for index = 0, 1999 do
            local part = Instance.new("Part")
            part.Size = Vector3.one
            part.CanCollide = false
            part.Position = Vector3.new(index % 50 * 3 - 75, 20 + index // 50 * 3, 0)
            part.Parent = workspace
            part:SetNetworkOwner(game.Players.Ada)
            part.AssemblyLinearVelocity = Vector3.new(0, 1, 2)
            part.AssemblyAngularVelocity = Vector3.new(0, 1, 0)
        end
    "#;
    let still = r#"
        for index = 0, 9999 do
            local part = Instance.new("Part")
            part.Size = Vector3.one
            part.Anchored = true
            part.Position = Vector3.new(index % 100 * 3 - 150, 0.5, index // 100 * 3 + 20)
            part.Parent = workspace
        end
    "#;
    for (what, source) in [("2,000 parts moving", moving), ("10,000 still", still)] {
        let (mut server, mut client) = joined(place());
        client.start_scripts(Wanted::ALL).unwrap();
        frame_costs(&mut server, &mut client, 30);
        server.run_source("parts", source);
        frame_costs(&mut server, &mut client, 60);
        let [step, between] = frame_costs(&mut server, &mut client, 300);
        println!("{what}: a frame with a step {step:.3} ms, one between steps {between:.3} ms");
    }
}

/// Not a check: prints what a client's frame costs in a place of 2,000 parts that stand
/// still and 200 the server moves, with no part of the client's own, and with as many bits
/// of rubble as it says, falling, lying and lying asleep. Run it with `cargo test -p
/// placewright-player --release -- --ignored --nocapture rubble`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_rubble() {
    let world = r#"
        for index = 0, 1999 do
            local part = Instance.new("Part")
            part.Size = Vector3.one
            part.Anchored = true
            part.Position = Vector3.new(index % 50 * 3 - 75, 0.5, index // 50 * 3 + 120)
            part.Parent = workspace
        end
        for index = 0, 199 do
            local part = Instance.new("Part")
            part.Size = Vector3.one
            part.CanCollide = false
            part.Position = Vector3.new(index % 50 * 3 - 75, 30 + index // 50 * 3, 60)
            part.Parent = workspace
            part:SetNetworkOwner(nil)
            local hold = Instance.new("BodyVelocity")
            hold.MaxForce = Vector3.one * 1e6
            hold.Velocity = Vector3.new(0, 1, 2)
            hold.Parent = part
        end
    "#;
    for count in [0, 100, 300, 600] {
        let (mut server, mut client) = joined(place());
        client.start_scripts(Wanted::ALL).unwrap();
        server.run_source("world", world);
        frame_costs(&mut server, &mut client, 120);
        let rubble = format!(
            r#"
            for index = 0, {count} - 1 do
                local part = Instance.new("Part")
                part.Size = Vector3.new(1, 1, 1)
                part.Position = Vector3.new(index % 10 * 1.5 - 7, 5 + index // 100 * 1.5, index // 10 % 10 * 1.5 - 30)
                part.Parent = workspace
            end
        "#
        );
        client.runtime.run_source("rubble", &rubble);
        for (when, rounds) in [("at first", 60), ("then", 240), ("at last", 300)] {
            // The middle one of them all: others work on the machine too.
            let costs = (0..rounds).map(|_| frame_costs(&mut server, &mut client, 1)[0]);
            let mut costs: Vec<f64> = costs.collect();
            costs.sort_by(f64::total_cmp);
            let [quick, middle] = [costs.len() / 10, costs.len() / 2].map(|at| costs[at]);
            println!("{count} bits, {when}: a frame with a step {middle:.3} ms, a quick one {quick:.3} ms");
        }
    }
}
