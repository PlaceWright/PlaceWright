//! What many players cost.

use super::*;

/// Not a check: prints, on the Baseplate, what the server sends one client for each
/// other character walking, and what a server's turn costs with 2, 8 and 32 clients
/// walking. Run it with `cargo test -p placewright-player --release -- --ignored
/// --nocapture many_players`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_many_players() {
    for count in [2, 8, 32] {
        let mut game = Game::new(places::load(BASEPLATE));
        let counts = Rc::new(RefCell::new((0, 0, 0)));
        for index in 0..count {
            let name = format!("P{index:02}");
            if index == 0 {
                let counts = Rc::clone(&counts);
                game.join_with(&name, move |connection| {
                    Box::new(CountReceived {
                        inner: connection,
                        counts,
                    })
                });
            } else {
                game.join(&name);
            }
            game.frames(2);
        }
        // Side by side, 6 studs apart, so that none walks into another.
        game.server.run_source(
            "line",
            r#"
            for index, player in game.Players:GetPlayers() do
                player.Character.HumanoidRootPart.CFrame = CFrame.new(index * 6 - 100, 4, 0)
            end
            "#,
        );
        game.frames(60);
        for index in 0..count {
            game.push_input(index, InputEvent::KeyDown(Key::W));
        }
        game.frames(30);
        *counts.borrow_mut() = (0, 0, 0);
        let frames = 300;
        let mut turns = 0.0;
        for _ in 0..frames {
            let started = std::time::Instant::now();
            game.server.pump_steps(1);
            turns += started.elapsed().as_secs_f64();
            for joined in &mut game.clients {
                let client = &mut joined.client;
                client.receive().unwrap();
                client.runtime.step(Pace::step_length());
                client.send().unwrap();
            }
        }
        let seconds = frames as f64 * Pace::step_length();
        let (datagrams, unreliable, reliable) = *counts.borrow();
        let others = (count - 1) as f64;
        println!(
            "{count} clients walking: a server turn {:.0} microseconds; one client is sent, \
             for each other character, {:.0} datagrams/s, {:.0} B/s unreliable and {:.0} B/s \
             reliable",
            turns / f64::from(frames) * 1e6,
            datagrams as f64 / seconds / others,
            unreliable as f64 / seconds / others,
            reliable as f64 / seconds / others,
        );
    }
}

/// Not a check: prints what a client's frame costs with 31 other characters walking. Run
/// it with `cargo test -p placewright-player --release -- --ignored --nocapture showing`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_showing_others_walk() {
    let mut game = Game::new(places::load(BASEPLATE));
    for index in 0..32 {
        game.join(&format!("P{index:02}"));
        game.frames(2);
    }
    game.server.run_source(
        "line",
        r#"
        for index, player in game.Players:GetPlayers() do
            player.Character.HumanoidRootPart.CFrame = CFrame.new(index * 6 - 100, 4, 0)
        end
        "#,
    );
    game.frames(60);
    for index in 0..32 {
        game.push_input(index, InputEvent::KeyDown(Key::W));
    }
    game.frames(30);
    let mut spent = [0.0; 2];
    let rounds = 200;
    for _ in 0..rounds {
        game.server.pump_steps(1);
        for joined in &mut game.clients[1..] {
            joined.client.frame(1, Pace::step_length()).unwrap();
        }
        let client = &mut game.clients[0].client;
        for (at, (steps, into_next)) in [(1, 0.25), (0, 0.75)].into_iter().enumerate() {
            client.set_into_next(into_next);
            let started = std::time::Instant::now();
            client.frame(steps, Pace::step_length() / 2.0).unwrap();
            spent[at] += started.elapsed().as_secs_f64();
        }
    }
    let [step, between] = spent.map(|spent| spent / f64::from(rounds) * 1e3);
    println!("31 others: a frame with a step {step:.3} ms, one between steps {between:.3} ms");
}
