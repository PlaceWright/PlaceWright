//! Two players of a game with two places, each in a process of their own, and its servers in
//! a third, as `placewright-cli dev --clients 2 --lag 80` starts them: hidden. Skipped where
//! no window or graphics adapter can be had.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use placewright_testkit::process;

const GAME: &str = "[game]\nname = \"Two rooms\"\nid = 7\n\n\
    [[places]]\nid = 11\nfile = \"code\"\nstart = true\n\n\
    [[places]]\nid = 12\nfile = \"code\"\n";

const PROJECT: &str = r#"{ "name": "Rooms", "tree": { "$className": "DataModel",
    "ServerScriptService": { "Main": { "$path": "Main.server.luau" } },
    "ReplicatedStorage": { "Ask": { "$className": "RemoteFunction" } },
    "StarterPlayer": { "StarterPlayerScripts": { "Main": { "$path": "Main.client.luau" } } },
    "Workspace": { "Floor": { "$className": "Part",
        "$properties": { "Anchored": true, "Size": [64, 1, 64] } } } } }"#;

/// Once both have been answered in the first place, they go to the second together.
const SERVER: &str = r#"
local players = game:GetService("Players")
local heard = 0
game.ReplicatedStorage.Ask.OnServerInvoke = function()
    heard += 1
    if heard == 2 and game.PlaceId == 11 then
        task.delay(0.5, function()
            game:GetService("TeleportService"):TeleportAsync(12, players:GetPlayers())
        end)
    end
    return heard
end
"#;

const CLIENT: &str = r#"
local player = game.Players.LocalPlayer
local began = os.clock()
game.ReplicatedStorage.Ask:InvokeServer()
local took = (os.clock() - began) * 1000
while player:GetNetworkPing() == 0 do task.wait() end
print(`{player.UserId} in {game.PlaceId}: {took // 1} ms, ping {player:GetNetworkPing() * 1000 // 1} ms`)
"#;

/// A program that is stopped when the test is done with it, however that ends.
struct Runs {
    child: Child,
    said: PathBuf,
}

impl Runs {
    fn start(folder: &Path, name: &str, more: &[&str]) -> Runs {
        let said = folder.join(format!("{name}.txt"));
        let file = File::create(&said).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_placewright-dev-player"))
            .arg(folder.join("placewright.toml"))
            .args(["--hidden", "--quality", "1", "--until-input-ends"])
            .arg("--save")
            .arg(folder.join("save"))
            .args(more)
            .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
            .stdin(Stdio::piped())
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .spawn()
            .unwrap();
        Runs { child, said }
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.said).unwrap()
    }

    /// Its input ends, and so does it.
    fn close(mut self) -> String {
        drop(self.child.stdin.take());
        let status = self.child.wait().unwrap();
        assert!(status.success(), "{}", self.said());
        self.said()
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        // One that has ended cannot be stopped.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Waits until it is so, or one of the programs has ended.
fn until(runs: &mut [Runs], what: &str, so: impl Fn(&[Runs]) -> bool) -> bool {
    let began = Instant::now();
    while !so(runs) {
        for one in &mut *runs {
            if one.child.try_wait().unwrap().is_some() {
                return false;
            }
        }
        let said: Vec<String> = runs.iter().map(Runs::said).collect();
        assert!(began.elapsed().as_secs() < 90, "{what}: {said:#?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn two_players_with_lag_go_from_one_place_to_another_together() {
    let folder = process::folder(env!("CARGO_TARGET_TMPDIR"), "inspect", "several");
    let code = folder.join("code");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(folder.join("placewright.toml"), GAME).unwrap();
    std::fs::write(code.join("default.project.json"), PROJECT).unwrap();
    std::fs::write(code.join("Main.server.luau"), SERVER).unwrap();
    std::fs::write(code.join("Main.client.luau"), CLIENT).unwrap();

    let meeting = folder.join("servers");
    let at = meeting.to_str().unwrap();
    let mut runs = vec![Runs::start(
        &folder,
        "servers-said",
        &["--serve", at, "--lag", "80"],
    )];
    let ready = until(&mut runs, "the servers", |_| meeting.is_file());
    assert!(ready, "{}", runs[0].said());
    for player in ["1", "2"] {
        let more = ["--with", at, "--player", player, "--of", "2", "--inspect"];
        runs.push(Runs::start(&folder, player, &more));
    }
    let arrived = until(&mut runs, "the players", |runs| {
        runs[1..].iter().all(|one| one.said().contains(" in 12: "))
    });
    if !arrived {
        let said = runs.iter().map(Runs::said).collect::<String>();
        assert!(process::says_no_graphics(&said), "{said}");
        let required = std::env::var_os(process::REQUIRE_VARIABLE);
        process::no_graphics(required, &said);
        return;
    }
    let servers = runs.remove(0);
    let mut users = Vec::new();
    for one in runs {
        let said = one.close();
        for place in ["11", "12"] {
            let in_place = format!(" in {place}: ");
            let line = said.lines().find_map(|line| line.split_once(&in_place));
            let (user, times) = line.unwrap_or_else(|| panic!("{said}"));
            users.push(user.to_owned());
            let mut times = times.split(|c: char| !c.is_ascii_digit());
            let mut next = || times.find_map(|word| word.parse::<u32>().ok()).unwrap();
            // It is never less than what was asked for.
            let (answer, ping) = (next(), next());
            assert!(answer >= 79 && ping >= 79, "{said}");
        }
    }
    // They are two players, and each is the same one in both places.
    assert!(users[0] == users[1] && users[2] == users[3] && users[0] != users[2]);
    // Both had left before the servers were told to end.
    servers.close();
}
