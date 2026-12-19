//! Runs the built server executable's `place` command, with no client attached.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_placewright-server"))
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

/// A folder of its own for one test, under the target folder.
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("place")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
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

/// Drops a part from 50 studs and says where it is half a second later, and how many
/// steps the server ran by then.
const DROP: &str = r#"
local part = Instance.new("Part")
part.Name = "Dropped"
part.Position = Vector3.new(0, 50, 0)
part.Parent = workspace
local steps = 0
game:GetService("RunService").Stepped:Connect(function()
    steps += 1
end)
task.delay(0.5, function()
    print(string.format("fell %s, stepped %s", tostring(part.Position.Y < 49), tostring(steps >= 25)))
end)
"#;

/// The place is loaded and its simulation stepped, with nobody connected.
fn steps_with_no_client(place: &str, save: &Path, script: &str) {
    let output = run(&[
        "place",
        place,
        "--save",
        save.to_str().unwrap(),
        "--server-script",
        script,
        "--steps",
        "60",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "fell true, stepped true\n");
    let err = stderr(&output);
    assert!(err.contains("serving `"), "{err}");
    assert!(err.contains("at `local:0`"), "{err}");
    let steps: u64 = err
        .split("stopped after ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no step count in {err}"));
    assert!((60..=62).contains(&steps), "{err}");
    // The game's data is kept in the folder given.
    assert!(save.join("data.sqlite").is_file());
}

#[test]
fn a_small_place_steps_with_no_client() {
    let dir = folder("small");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let script = write(&dir, "drop.luau", DROP);
    steps_with_no_client(&place, &dir.join("save"), &script);
}

/// The saved Baseplate, which is kept out of git: skipped with a note where absent.
#[test]
fn the_baseplate_steps_with_no_client() {
    let dir = folder("baseplate");
    let script = write(&dir, "drop.luau", DROP);
    let places = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../places/01-baseplate");
    for name in ["Baseplate.rbxl", "Baseplate.rbxlx"] {
        let place = places.join(name);
        if !place.exists() {
            println!("SKIPPED: no {}", place.display());
            continue;
        }
        steps_with_no_client(place.to_str().unwrap(), &dir.join(name), &script);
    }
}

#[test]
fn a_time_limit_stops_it() {
    let dir = folder("seconds");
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
    let dir = folder("listen");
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

/// Starts the `place` command with its input and output piped, and reads its
/// standard error on a thread, line by line.
fn start(args: &[&str]) -> (Child, std::sync::mpsc::Receiver<String>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the server should start");
    let (said, lines) = std::sync::mpsc::channel();
    let errors = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(errors).lines().map_while(Result::ok) {
            let _ = said.send(line);
        }
    });
    (child, lines)
}

/// The lines up to and including the first holding `text`.
fn until(lines: &std::sync::mpsc::Receiver<String>, text: &str) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        let line = lines
            .recv_timeout(Duration::from_secs(60))
            .unwrap_or_else(|_| panic!("no `{text}` in {seen:#?}"));
        let found = line.contains(text);
        seen.push(line);
        if found {
            return seen;
        }
    }
}

#[test]
fn a_stop_on_its_input_ends_it_cleanly() {
    let dir = folder("stop");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let (mut child, lines) = start(&[
        "place",
        &place,
        "--save",
        save.to_str().unwrap(),
        "--listen",
        "127.0.0.1:0",
    ]);
    until(&lines, "serving `");
    // Its input ending asks nothing of a server run by hand.
    let mut input = child.stdin.take().unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert!(child.try_wait().unwrap().is_none());
    writeln!(input, "stop").unwrap();
    input.flush().unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
    until(&lines, "stopped after ");
}

#[test]
fn a_launched_server_says_where_it_listens_and_stops_when_its_input_ends() {
    let dir = folder("launched");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let script = write(&dir, "hello.luau", "print('hello')");
    let save = dir.join("save");
    let (mut child, lines) = start(&[
        "place",
        &place,
        "--launched",
        "--save",
        save.to_str().unwrap(),
        "--listen",
        "127.0.0.1:0",
        "--server-script",
        &script,
    ]);
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    output.read_line(&mut line).unwrap();
    assert!(line.starts_with("address quic://127.0.0.1:"), "{line:?}");
    assert!(line.contains("/sha256:"), "{line:?}");
    // What a script prints goes to standard error, out of the launcher's way.
    until(&lines, "hello");
    drop(child.stdin.take());
    assert_eq!(child.wait().unwrap().code(), Some(0));
    until(&lines, "stopped after ");
    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "", "nothing else on standard output");
}

#[test]
fn a_ticket_key_is_read_as_hex() {
    let dir = folder("key");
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
    let dir = folder("error");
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
    assert!(stderr(&output).contains("cannot read `missing.rbxl`"));
}

/// A script saves in one run of the server, and the next run reads what it saved.
#[test]
fn a_data_store_keeps_what_one_run_saves_for_the_next() {
    let dir = folder("data-store");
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
            "--steps",
            "20",
        ]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stdout(&output), said);
    }
}

/// Without Redis, a server's messaging reaches itself: its own subscription hears
/// what it publishes.
#[test]
fn a_server_hears_its_own_messages_without_redis() {
    let dir = folder("messaging-alone");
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
    let dir = folder("messaging-redis");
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
    let server = |script: &str, name: &str| {
        let save = dir.join(name);
        Command::new(env!("CARGO_BIN_EXE_placewright-server"))
            .args(["place", &place, "--save", save.to_str().unwrap()])
            .args(["--server-script", script, "--seconds", "6"])
            .env("PLACEWRIGHT_REDIS_URL", &url)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the server should start")
    };
    let listener = server(&listening, "one");
    std::thread::sleep(Duration::from_millis(1500));
    let publisher = server(&publishing, "two");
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
