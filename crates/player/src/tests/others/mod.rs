//! Other players: several clients on one game server, each seeing the others'
//! characters walk, jump, stop, die, come back and leave.

use std::cell::Cell;

use placewright_roles::ServerNotice;

use super::join::next_left;
use placewright_testkit::links::{CountReceived, Vanishing};

use super::*;

mod animate_script;
mod animated;
mod between;
mod chatting;
mod coming;
mod cost;
mod crowd;
mod death;
mod driving;
mod heard;
mod ik;
mod playing;
mod walking;
mod welded;

/// One client in a [`Game`].
struct Joined {
    client: Client,
    output: Output,
    /// Its own `Player`, in its own tree.
    player: InstanceId,
}

/// A game server and the clients joined to it, all in this thread.
struct Game {
    server: GameServer,
    network: LoopbackNetwork,
    clients: Vec<Joined>,
    server_output: Output,
    notices: mpsc::Receiver<ServerNotice>,
    /// For each connection the server accepted, in order: makes it vanish as the
    /// server sees it.
    vanish: Rc<RefCell<Vec<Rc<Cell<bool>>>>>,
}

/// A user of the tests' server, by name.
fn named(name: &str) -> User {
    User {
        name: name.to_owned(),
        display_name: name.to_owned(),
        user_id: name.bytes().fold(100, |id, byte| id * 31 + i64::from(byte)),
    }
}

/// What every side's scripts print of players coming and going.
const WATCH_PLAYERS: &str = r#"
    local Players = game:GetService("Players")
    local function watch(player)
        player.CharacterAdded:Connect(function(character)
            print("character " .. player.Name .. " " .. tostring(character.Parent == workspace))
        end)
    end
    for _, player in Players:GetPlayers() do
        watch(player)
    end
    Players.PlayerAdded:Connect(function(player)
        print("added " .. player.Name)
        watch(player)
    end)
    Players.PlayerRemoving:Connect(function(player)
        print("removing " .. player.Name)
    end)
"#;

impl Game {
    fn new(place: DataModel) -> Game {
        let network = LoopbackNetwork::new();
        let listener = network.listen("game").unwrap();
        let flags = Rc::new(RefCell::new(Vec::new()));
        let listener = Vanishing {
            inner: Box::new(listener),
            flags: Rc::clone(&flags),
        };
        let (tell, notices) = mpsc::channel();
        let door = Door {
            max_players: None,
            notices: Box::new(move |notice| tell.send(notice.clone()).unwrap()),
            ..door()
        };
        let (server, server_output) = serve(place, Box::new(listener), door);
        server.run_source("watch", WATCH_PLAYERS);
        Game {
            server,
            network,
            clients: Vec::new(),
            server_output,
            notices,
            vanish: flags,
        }
    }

    /// Joins a client as the named user, with its connection wrapped by `wrap`, and
    /// starts its scripts. Returns its index.
    fn join_with(
        &mut self,
        name: &str,
        wrap: impl FnOnce(LoopbackConnection) -> Box<dyn Connection>,
    ) -> usize {
        let (mut client, output) = visitor(wrap(self.network.connect("game").unwrap()));
        let player = let_in(&mut self.server, &mut client, &named(name));
        client.start_scripts(Wanted::ALL).unwrap();
        client.runtime.run_source("watch", WATCH_PLAYERS);
        self.clients.push(Joined {
            client,
            output,
            player,
        });
        self.clients.len() - 1
    }

    fn join(&mut self, name: &str) -> usize {
        self.join_with(name, |connection| Box::new(connection))
    }

    /// One frame of each side, a step long: the server's turn, then each client's.
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.server.pump_steps(1);
            for joined in &mut self.clients {
                step(&mut joined.client);
            }
        }
    }

    /// The same, with each client's frame the whole of what its host runs.
    fn whole_frames(&mut self, count: usize) {
        self.whole_frames_of(count, Pace::step_length());
    }

    /// Whole frames that are taken to have lasted `passed` seconds each.
    fn whole_frames_of(&mut self, count: usize, passed: f64) {
        for _ in 0..count {
            self.server.pump_steps(1);
            for joined in &mut self.clients {
                joined.client.frame(1, passed).unwrap();
            }
        }
    }

    fn model(&self, index: usize) -> std::cell::Ref<'_, DataModel> {
        self.clients[index].client.runtime.model().borrow()
    }

    /// The `Player` of that name in a client's tree.
    fn player_in(&self, index: usize, name: &str) -> Option<InstanceId> {
        find(&self.model(index), &format!("Players.{name}"))
    }

    /// Where a client has the root part of the named player's character.
    fn root_in(&self, index: usize, name: &str) -> Option<CFrame> {
        let player = self.player_in(index, name)?;
        root_cframe(&self.model(index), player)
    }

    fn printed(&self, index: usize) -> Vec<String> {
        texts(&self.clients[index].output)
    }

    fn server_printed(&self) -> Vec<String> {
        texts(&self.server_output)
    }

    fn push_input(&self, index: usize, event: InputEvent) {
        self.clients[index].client.runtime.push_input(event);
    }

    /// The server's copy of the named player.
    fn server_player(&self, name: &str) -> InstanceId {
        let model = self.server.runtime().model().borrow();
        find(&model, &format!("Players.{name}")).unwrap()
    }
}

const NAMES: [&str; 3] = ["Ada", "Bob", "Cid"];

/// The lines of an output that tell of players and characters.
fn comings(printed: &[String]) -> Vec<String> {
    lines_of(printed, &["added", "character", "removing"])
}

/// What a client's script prints of the named player's `Humanoid`.
fn watch_humanoid(name: &str) -> String {
    format!(
        r#"
        local humanoid = workspace:WaitForChild("{name}"):WaitForChild("Humanoid")
        humanoid.StateChanged:Connect(function(_, new) print("state " .. new.Name) end)
        humanoid.Jumping:Connect(function(active) print("jumping", active) end)
        local told = false
        humanoid.Running:Connect(function(speed)
            if speed > 15.9 and not told then
                told = true
                print("running at walk speed")
            end
        end)
        humanoid.Died:Connect(function() print("died") end)
        "#
    )
}

fn across(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The tracks that play with some weight, by what they play.
fn playing(tracks: &[placewright_script::TrackMirror]) -> Vec<String> {
    let mut names: Vec<String> = tracks
        .iter()
        .filter(|track| track.playing && track.weight > 0.5)
        .map(|track| track.animation.clone())
        .collect();
    names.sort();
    names
}

fn animator_of(game: &Game, index: usize, name: &str) -> Vec<placewright_script::TrackMirror> {
    let animator = {
        let model = game.model(index);
        let player = find(&model, &format!("Players.{name}")).unwrap();
        in_character(&model, player, "Humanoid.Animator").unwrap()
    };
    game.clients[index].client.runtime.animator_tracks(animator)
}
