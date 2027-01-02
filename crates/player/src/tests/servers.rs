//! Game servers on threads of their own, and two in one process.

use super::*;

/// The server is made and run in a thread of its own, and only the loopback network
/// crosses into it. Neither side's tree or runtime can cross a thread, so this
/// compiles only while the two share none of them.
#[test]
fn a_server_in_another_thread_follows_the_client_through_the_transport() {
    let network = LoopbackNetwork::new();
    let stop = Arc::new(AtomicBool::new(false));
    let (ready, is_ready) = mpsc::channel();
    let thread = {
        let (network, stop) = (network.clone(), Arc::clone(&stop));
        std::thread::spawn(move || {
            let listener = network.listen("game").unwrap();
            let mut server =
                GameServer::start(place(), Box::new(listener), door(), stores(), quiet, || 0.0)
                    .unwrap();
            ready.send(()).unwrap();
            while !stop.load(Ordering::Relaxed) {
                server.pump_steps(1);
                std::thread::sleep(Duration::from_millis(1));
            }
            // The client's last word.
            server.pump_steps(1);
            let model = server.runtime().model().borrow();
            let players = model.children(model.service("Players").unwrap()).unwrap();
            (players.len(), root_position(&model, players[0]))
        })
    };
    is_ready.recv().unwrap();

    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    for _ in 0..5000 {
        client.receive().unwrap();
        if client.local_player().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let player = client.local_player().expect("the server named a player");
    client.start_scripts(Wanted::ALL).unwrap();

    // Walk forward for a second and a half, then stand.
    let frame = |client: &mut Client| {
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
        client.runtime.render_step(Pace::step_length());
        std::thread::sleep(Duration::from_millis(1));
    };
    client.runtime.push_input(InputEvent::KeyDown(Key::W));
    for _ in 0..90 {
        frame(&mut client);
    }
    client.runtime.push_input(InputEvent::KeyUp(Key::W));
    for _ in 0..30 {
        frame(&mut client);
    }
    let here = root_position(&client.runtime.model().borrow(), player).unwrap();
    assert!(here[2] < -15.0, "the character walked: {here:?}");

    stop.store(true, Ordering::Relaxed);
    let (players, there) = thread.join().unwrap();
    assert_eq!(players, 1);
    assert_eq!(there, Some(here));
}

/// Two game servers of one process, as the player runs them, share its memory store
/// and messaging hubs: a script on one publishes, and a script on the other hears it
/// and reads what the first put in the memory store.
#[test]
fn game_servers_of_one_process_reach_each_other_through_its_hubs() {
    let messaging = InProcessMessageHub::new();
    let memory = InProcessMemoryHub::new(Box::new(|| 0));
    let network = LoopbackNetwork::new();
    let mut servers = Vec::new();
    for name in ["one", "two"] {
        let listener = network.listen(name).unwrap();
        let (output, sink) = recording();
        let stores = Stores {
            messaging: Box::new(messaging.connect()),
            memory: Box::new(memory.connect()),
            ..stores()
        };
        let server =
            GameServer::start(place(), Box::new(listener), door(), stores, sink, || 0.0).unwrap();
        servers.push((server, output));
    }
    servers[1].0.run_source(
        "listen",
        r#"
        game:GetService("MessagingService"):SubscribeAsync("news", function(message)
            local map = game:GetService("MemoryStoreService"):GetHashMap("shared")
            print(message.Data, map:GetAsync("note"))
        end)
        "#,
    );
    for _ in 0..3 {
        servers[1].0.pump_steps(1);
    }
    servers[0].0.run_source(
        "publish",
        r#"
        game:GetService("MemoryStoreService"):GetHashMap("shared"):SetAsync("note", "noted", 60)
        game:GetService("MessagingService"):PublishAsync("news", "hello")
        "#,
    );
    for _ in 0..10 {
        for (server, _) in &mut servers {
            server.pump_steps(1);
        }
    }
    let heard: Vec<String> = servers[1]
        .1
        .borrow()
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert_eq!(heard, ["hello noted"]);
    assert!(servers[0].1.borrow().is_empty());
}

/// A server that is asked to stop gives what the game bound to its close the time it
/// takes, and stops only then.
#[test]
fn a_server_stops_once_what_is_bound_to_its_close_has_run() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let (output, sink) = recording();
    let script = r#"
        game:BindToClose(function(reason)
            task.wait(0.1)
            print("closed", reason, #game.JobId)
        end)
    "#;
    let mut served = crate::host::Served::start(
        place(),
        Box::new(listener),
        Door {
            job: crate::host::new_job_id(),
            ..door()
        },
        stores(),
        sink,
        &[("closing".to_owned(), script.to_owned())],
        &Default::default(),
        |_| {},
        || panic!("the script failed"),
    )
    .unwrap();
    crate::host::serve(&mut served, |_| true);
    let printed: Vec<String> = output
        .borrow()
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert_eq!(printed, ["closed Enum.CloseReason.ServerEmpty 36"]);
}

#[test]
fn a_client_knows_its_servers_job_id() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let door = Door {
        job: "this one".to_owned(),
        ..door()
    };
    let mut server =
        GameServer::start(place(), Box::new(listener), door, stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    let model = client.runtime.model().borrow();
    let job = model.read(model.root()).text("JobId");
    assert_eq!(job.as_deref(), Some("this one"));
}

/// What a server printed.
fn told(output: &Output) -> Vec<String> {
    let said = output.borrow();
    said.iter().map(|(_, text)| text.clone()).collect()
}

/// The clock stands still, as while a phone's player is away: the server runs no step, but
/// what its scripts asked of the data store by then is in the file, even what waited for its
/// turn and an update that has yet to read. Then it goes on as if no time had passed.
#[test]
fn a_server_that_stands_still_has_saved_what_was_asked_of_it() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp")
        .join(format!("stands-still-{}", std::process::id()));
    let start = |network: &LoopbackNetwork, script: &str, clock| {
        let (output, sink) = recording();
        let data = placewright_store::SqliteDataStore::open_in(&folder).unwrap();
        let served = crate::host::Served::start(
            place(),
            Box::new(network.listen("game").unwrap()),
            door(),
            Stores {
                data: Box::new(data),
                ..stores()
            },
            sink,
            &[("script".to_owned(), script.to_owned())],
            clock,
            |_| {},
            || panic!("the script failed"),
        );
        (served.unwrap(), output)
    };
    // One key takes only so much in a minute, so the second of its writes waits.
    let saves = r#"
        local store = game:GetService("DataStoreService"):GetDataStore("saves")
        task.wait(0.1)
        local much = string.rep("x", 3000000)
        for _, last in {"first", "second"} do
            task.spawn(store.SetAsync, store, "much", much .. last)
        end
        local was, clock, now = time(), os.clock(), os.time()
        task.spawn(function()
            local new = store:UpdateAsync("updated", function(old) return (old or 0) + 1 end)
            store:SetAsync("after", new)
            print("updated")
        end)
        task.wait(0.5)
        print(time() - was < 1, os.clock() - clock < 1, os.time() - now >= 1)
    "#;
    let clock = placewright_native::clock::GameClock::default();
    let network = LoopbackNetwork::new();
    let (mut served, output) = start(&network, saves, &clock);
    let turn = |served: &mut crate::host::Served| {
        let wait = crate::host::Turns::turn(served);
        std::thread::sleep(Duration::from_secs_f64(wait.clamp(0.001, 0.05)));
    };
    // The script asks in the step after its wait, and the clock is stopped at once.
    let waits = "was added to queue";
    let began = std::time::Instant::now();
    while !told(&output).iter().any(|line| line.contains(waits)) {
        turn(&mut served);
        assert!(began.elapsed() < Duration::from_secs(60), "nothing waited");
    }
    clock.stop();
    let steps = served.server.runtime().step_count();
    while !clock.until_at_rest(Duration::ZERO) {
        turn(&mut served);
        assert!(began.elapsed() < Duration::from_secs(60), "it never rested");
    }
    assert_eq!(served.server.runtime().step_count(), steps);
    assert!(told(&output).contains(&"updated".to_owned()));

    // Another that opens the file, as after the app was ended, finds it all.
    let reads = r#"
        local store = game:GetService("DataStoreService"):GetDataStore("saves")
        print((store:GetAsync("much"):sub(3000001)), (store:GetAsync("after")))
    "#;
    let (mut reader, found) = start(&LoopbackNetwork::new(), reads, &Default::default());
    while told(&found).is_empty() {
        turn(&mut reader);
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "nothing was read"
        );
    }
    let saved = told(&found)[0].clone();
    drop(reader);

    std::thread::sleep(Duration::from_secs(1));
    clock.go();
    let says = "true true true".to_owned();
    while !told(&output).contains(&says) {
        turn(&mut served);
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "{:?}",
            told(&output)
        );
    }
    drop(served);
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(saved, "second 1");
}
