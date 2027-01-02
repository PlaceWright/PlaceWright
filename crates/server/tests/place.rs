//! Runs the built server executable's `place` command, with no client attached.

mod support;

use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;

use placewright_testkit::places::{self, BASEPLATE};
use support::{folder, server, Process};

fn run(args: &[&str]) -> Output {
    server()
        .args(args)
        .output()
        .expect("the server should start")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

fn write(folder: &Path, name: &str, content: &str) -> String {
    let path = folder.join(name);
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

/// A floor and nothing else.
const SMALL_PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="RBX1">
      <Properties>
        <string name="Name">Floor</string>
        <bool name="Anchored">true</bool>
        <CoordinateFrame name="CFrame">
          <X>0</X><Y>-0.5</Y><Z>0</Z>
          <R00>1</R00><R01>0</R01><R02>0</R02>
          <R10>0</R10><R11>1</R11><R12>0</R12>
          <R20>0</R20><R21>0</R21><R22>1</R22>
        </CoordinateFrame>
        <Vector3 name="size"><X>64</X><Y>1</Y><Z>64</Z></Vector3>
      </Properties>
    </Item>
  </Item>
  <Item class="Players" referent="RBX2">
    <Properties><string name="Name">Players</string></Properties>
  </Item>
</roblox>
"#;

/// Drops a part from 50 studs and says whether it has fallen after half a second's steps.
/// It goes by the steps and not by the clock: a server on a machine that stalls leaves out
/// the time it lost, so how many it runs in half a real second is not certain.
const DROP: &str = r#"
local part = Instance.new("Part")
part.Name = "Dropped"
part.Position = Vector3.new(0, 50, 0)
part.Parent = workspace
local steps = 0
local stepped
stepped = game:GetService("RunService").Stepped:Connect(function(_, dt)
    -- One frame of a machine that is behind stands for several.
    steps += math.round(dt * 60)
    if steps >= 30 then
        stepped:Disconnect()
        print(string.format("fell %s", tostring(part.Position.Y < 49)))
    end
end)
"#;

/// The Baseplate fixture is loaded and its simulation stepped, with nobody connected.
#[test]
fn the_baseplate_steps_with_no_client() {
    let dir = folder("place", "baseplate");
    let script = write(&dir, "drop.luau", DROP);
    let save = dir.join("save");
    let output = run(&[
        "place",
        places::path(BASEPLATE).to_str().unwrap(),
        "--save",
        save.to_str().unwrap(),
        "--server-script",
        &script,
        "--steps",
        "60",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "fell true\n");
    let err = stderr(&output);
    assert!(err.contains("serving `"), "{err}");
    assert!(err.contains("at `local:0`"), "{err}");
    assert!(err.contains("stopped after 60 steps"), "{err}");
    // The game's data is kept in the folder given.
    assert!(save.join("data.sqlite").is_file());
}

/// A folder with a project in it is a place, and is not taken for a pack.
#[test]
fn a_place_that_is_a_folder_is_served() {
    let dir = folder("place", "project-folder");
    places::copy_of_project("two-places", &dir.join("game"));
    let script = write(
        &dir,
        "look.luau",
        "print(workspace.Floor.Size.X, game:GetService('ReplicatedStorage').Shared.Travel.Name)",
    );
    let save = dir.join("save");
    let output = run(&[
        "place",
        dir.join("game/places/lobby").to_str().unwrap(),
        "--save",
        save.to_str().unwrap(),
        "--server-script",
        &script,
        "--steps",
        "5",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "200 Travel\n");
}

#[test]
fn a_time_limit_stops_it() {
    let dir = folder("place", "seconds");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let output = run(&[
        "place",
        &place,
        "--save",
        save.to_str().unwrap(),
        "--seconds",
        "0.3",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stderr(&output).contains("stopped after "));
}

#[test]
fn it_listens_where_it_is_told() {
    let dir = folder("place", "listen");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let save = save.to_str().unwrap();
    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--listen",
        "local:mine",
        "--server-id",
        "7",
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stderr(&output).contains("at `local:mine`"));

    // An IP address and a port is QUIC, with the certificate's hash in the address.
    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--listen",
        "127.0.0.1:0",
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("at `quic://127.0.0.1:"),
        "{}",
        stderr(&output)
    );
    assert!(stderr(&output).contains("/sha256:"));
    // Reached by another name, the address says so.
    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--listen",
        "127.0.0.1:0",
        "--host",
        "localhost",
        "--steps",
        "1",
    ]);
    assert!(
        stderr(&output).contains("at `quic://localhost:"),
        "{}",
        stderr(&output)
    );

    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--listen",
        "somewhere",
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("give an IP address and a port"));
}

#[test]
fn a_stop_on_its_input_ends_it_cleanly() {
    let dir = folder("place", "stop");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let mut process = Process::start(server().args([
        "place",
        &place,
        "--save",
        save.to_str().unwrap(),
        "--listen",
        "127.0.0.1:0",
    ]));
    process.wait_for("serving `");
    // Its input ending asks nothing of a server run by hand.
    std::thread::sleep(Duration::from_millis(200));
    assert!(process.is_running());
    assert_eq!(process.ask_to_stop().code(), Some(0));
    process.wait_for("stopped after ");
}

#[test]
fn a_launched_server_says_where_it_listens_and_stops_when_its_input_ends() {
    let dir = folder("place", "launched");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let script = write(&dir, "hello.luau", "print('hello')");
    let save = dir.join("save");
    let mut process = Process::start(server().args([
        "place",
        &place,
        "--launched",
        "--save",
        save.to_str().unwrap(),
        "--listen",
        "127.0.0.1:0",
        "--server-script",
        &script,
    ]));
    let line = process.read_line();
    assert!(line.starts_with("address quic://127.0.0.1:"), "{line:?}");
    assert!(line.contains("/sha256:"), "{line:?}");
    // What a script prints goes to standard error, out of the launcher's way.
    process.wait_for("hello");
    process.close_input();
    assert_eq!(process.exit().code(), Some(0));
    process.wait_for("stopped after ");
    assert_eq!(process.read_rest(), "", "nothing else on standard output");
}

#[test]
fn a_ticket_key_is_read_as_hex() {
    let dir = folder("place", "key");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let save = save.to_str().unwrap();
    // An Ed25519 public key: the base point's encoding.
    let key = "5866666666666666666666666666666666666666666666666666666666666666";
    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--ticket-key",
        key,
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let output = run(&["place", &place, "--save", save, "--ticket-key", "abc"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("`--ticket-key` needs 64 hex digits"));
}

#[test]
fn a_script_error_fails_the_run() {
    let dir = folder("place", "error");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let script = write(&dir, "bad.luau", "error(\"broken\")");
    let save = dir.join("save");
    let output = run(&[
        "place",
        &place,
        "--save",
        save.to_str().unwrap(),
        "--server-script",
        &script,
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("broken"));
    assert!(stderr(&output).contains("a script on the server wrote an error"));
}

#[test]
fn bad_arguments_are_usage_errors() {
    for (args, says) in [
        (&[][..], "no command given"),
        (&["serve"][..], "unknown command `serve`"),
        (&["place"][..], "`place` needs a place file"),
        (
            &["place", "x.rbxl", "--steps", "0"][..],
            "at least one step",
        ),
        (&["place", "x.rbxl", "--seconds", "-1"][..], "above 0"),
        (&["place", "x.rbxl", "--fly"][..], "unknown option `--fly`"),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let err = stderr(&output);
        assert!(err.contains(says), "{args:?}: {err}");
        assert!(err.contains("usage: placewright-server"), "{args:?}");
    }
    let output = run(&["place", "missing.rbxl", "--save", "unused"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("missing.rbxl: the place file cannot be read"));
}

/// A script saves in one run of the server, and the next run reads what it saved.
#[test]
fn a_data_store_keeps_what_one_run_saves_for_the_next() {
    let dir = folder("place", "data-store");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let save = save.to_str().unwrap();
    let saving = write(
        &dir,
        "save.luau",
        r#"
        local store = game:GetService("DataStoreService"):GetDataStore("Progress")
        store:SetAsync("ann", {level = 3, items = {"lamp"}})
        print("saved", store:IncrementAsync("visits"))
        "#,
    );
    let reading = write(
        &dir,
        "read.luau",
        r#"
        local store = game:GetService("DataStoreService"):GetDataStore("Progress")
        local saved = store:GetAsync("ann")
        print("read", saved.level, saved.items[1], store:IncrementAsync("visits"))
        "#,
    );
    for (script, said) in [(&saving, "saved 1\n"), (&reading, "read 3 lamp 2\n")] {
        let output = run(&[
            "place",
            &place,
            "--save",
            save,
            "--server-script",
            script,
            // Two seconds: the disk answers in its own time, late on a busy machine.
            "--steps",
            "120",
        ]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stdout(&output), said);
    }
}

/// Without Redis, a server's messaging reaches itself: its own subscription hears
/// what it publishes.
#[test]
fn a_server_hears_its_own_messages_without_redis() {
    let dir = folder("place", "messaging-alone");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let script = write(
        &dir,
        "echo.luau",
        r#"
        local messaging = game:GetService("MessagingService")
        messaging:SubscribeAsync("echo", function(message) print("heard", message.Data) end)
        messaging:PublishAsync("echo", "hi")
        local map = game:GetService("MemoryStoreService"):GetHashMap("m")
        map:SetAsync("k", 5, 60)
        print("kept", map:GetAsync("k"))
        "#,
    );
    let output = run(&[
        "place",
        &place,
        "--save",
        save.to_str().unwrap(),
        "--server-script",
        &script,
        "--steps",
        "20",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let out = stdout(&output);
    assert!(
        out.contains("heard hi\n") && out.contains("kept 5\n"),
        "{out}"
    );
}

/// A script reaches a web service on this machine, with a secret, once the server is
/// told it may.
#[test]
fn a_script_makes_a_real_request_when_the_server_allows_it() {
    use std::io::{BufRead, BufReader, Write};
    let web = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = web.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in web.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let head: Vec<String> = lines
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .map(|line| line.to_ascii_lowercase())
                .collect();
            let knows = head.contains(&"x-key: s3cret".to_owned());
            let body = format!("{{\"knows\":{knows}}}");
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
            );
        }
    });
    let dir = folder("place", "web");
    let service = r#"<Item class="HttpService" referent="RBX3">
    <Properties><bool name="HttpEnabled">true</bool></Properties>
  </Item>
</roblox>"#;
    let place = SMALL_PLACE.replace("</roblox>", service);
    let place = write(&dir, "small.rbxlx", &place);
    let secrets = "[key]\nvalue = \"s3cret\"\ndomain = \"127.0.0.1\"\n";
    let secrets = write(&dir, "secrets.toml", secrets);
    let script = format!(
        r#"
        local http = game:GetService("HttpService")
        local ok, answer = pcall(http.RequestAsync, http, {{
            Url = "http://{address}/", Headers = {{["X-Key"] = http:GetSecret("key")}},
        }})
        print(if ok then http:JSONDecode(answer.Body).knows else answer)
        "#
    );
    let script = write(&dir, "ask.luau", &script);
    let ask = |more: &[&str]| {
        let mut args = vec!["place", &place, "--save", dir.to_str().unwrap()];
        args.extend(["--server-script", &script, "--secrets", &secrets]);
        // It stops by itself if the script never says anything.
        args.extend(["--seconds", "60"]);
        args.extend(more);
        // Stopped as soon as it has said what it was answered.
        let mut process = Process::start(server().args(&args));
        let answer = process.read_line();
        assert_eq!(process.ask_to_stop().code(), Some(0), "{}", process.said());
        answer
    };
    assert_eq!(ask(&["--http-allow-private"]).trim_end(), "true");
    let refused = ask(&[]);
    assert!(
        refused.contains("private/reserved IP addresses is not allowed"),
        "{refused}"
    );
    // A file of secrets that is wrong stops the server, and says nothing it holds.
    let wrong = write(&dir, "wrong.toml", "key = \"s3cret\"");
    let output = run(&["place", &place, "--secrets", &wrong, "--steps", "1"]);
    assert_ne!(output.status.code(), Some(0));
    assert!(stderr(&output).contains("wrong.toml") && !stderr(&output).contains("s3cret"));
}

/// Two game servers, each a process, through a real Redis server: one subscribes,
/// the other publishes, and a value one puts in the memory store the other reads.
/// Needs `PLACEWRIGHT_TEST_REDIS`, which `scripts/db-check.sh` gives; skipped
/// without it.
#[test]
fn messages_cross_between_servers_through_redis() {
    let Some(url) = std::env::var("PLACEWRIGHT_TEST_REDIS")
        .ok()
        .filter(|url| !url.is_empty())
    else {
        println!("SKIPPED: no PLACEWRIGHT_TEST_REDIS");
        return;
    };
    let dir = folder("place", "messaging-redis");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    // A topic of this run's own, so runs sharing a server do not hear each other.
    let topic = format!("news{}", std::process::id());
    let listening = write(
        &dir,
        "listen.luau",
        &format!(
            r#"
            game:GetService("MessagingService"):SubscribeAsync("{topic}", function(message)
                print("got " .. message.Data.text)
                local map = game:GetService("MemoryStoreService"):GetHashMap("{topic}")
                print("map " .. tostring(map:GetAsync("shared")))
            end)
            print("listening")
            "#
        ),
    );
    let publishing = write(
        &dir,
        "publish.luau",
        &format!(
            r#"
            local map = game:GetService("MemoryStoreService"):GetHashMap("{topic}")
            map:SetAsync("shared", "from the other server", 60)
            for _ = 1, 40 do
                game:GetService("MessagingService"):PublishAsync("{topic}", {{text = "hello"}})
                task.wait(0.1)
            end
            "#
        ),
    );
    let start = |script: &str, name: &str| {
        let save = dir.join(name);
        server()
            .args(["place", &place, "--save", save.to_str().unwrap()])
            .args(["--server-script", script, "--seconds", "6"])
            .env("PLACEWRIGHT_REDIS_URL", &url)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server should start")
    };
    let listener = start(&listening, "one");
    std::thread::sleep(Duration::from_millis(1500));
    let publisher = start(&publishing, "two");
    let heard = listener.wait_with_output().unwrap();
    let published = publisher.wait_with_output().unwrap();
    assert_eq!(published.status.code(), Some(0), "{}", stderr(&published));
    assert_eq!(heard.status.code(), Some(0), "{}", stderr(&heard));
    let out = stdout(&heard);
    assert!(out.contains("listening\n"), "{out}");
    assert!(out.contains("got hello\n"), "{out}{}", stderr(&heard));
    assert!(out.contains("map from the other server\n"), "{out}");
    // The URL, which holds the password, is never written out.
    let password = url.split('@').next().unwrap_or_default();
    for output in [&heard, &published] {
        assert!(!stderr(output).contains(password) || password.is_empty());
    }
}
