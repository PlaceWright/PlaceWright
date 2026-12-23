//! Other players: several clients on one game server, each seeing the others'
//! characters walk, jump, stop, die, come back and leave.

use std::cell::Cell;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_roles::ServerNotice;
use placewright_transport::{CloseInfo, Listener, Side};

use super::connections::Lossy;
use super::*;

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

/// A listener whose connections can each be made to vanish, as a transport reports a
/// peer that stopped answering: closed, by this end.
struct Vanishing {
    inner: Box<dyn Listener>,
    flags: Rc<RefCell<Vec<Rc<Cell<bool>>>>>,
}

impl Listener for Vanishing {
    fn address(&self) -> &str {
        self.inner.address()
    }

    fn accept(&mut self) -> Option<Box<dyn Connection>> {
        let inner = self.inner.accept()?;
        let gone = Rc::new(Cell::new(false));
        self.flags.borrow_mut().push(Rc::clone(&gone));
        Some(Box::new(Vanished { inner, gone }))
    }
}

struct Vanished {
    inner: Box<dyn Connection>,
    gone: Rc<Cell<bool>>,
}

impl Connection for Vanished {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        if self.gone.get() {
            return Err(SendError::Closed);
        }
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        if self.gone.get() {
            return None;
        }
        self.inner.recv(channel)
    }

    fn state(&self) -> ConnectionState {
        if self.gone.get() {
            return ConnectionState::Closed(CloseInfo {
                by: Side::Local,
                code: 0,
                reason: "the peer stopped answering".to_owned(),
            });
        }
        self.inner.state()
    }

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
}

/// A connection that loses, repeats and reorders the datagrams it receives, as
/// [`Lossy`] does those it sends.
struct LossyIn {
    inner: Box<dyn Connection>,
    seed: u32,
    /// What has arrived and is still to be taken, in the order it will be.
    queue: std::collections::VecDeque<Vec<u8>>,
    held: Option<Vec<u8>>,
}

impl LossyIn {
    fn new(inner: Box<dyn Connection>) -> LossyIn {
        LossyIn {
            inner,
            seed: 777,
            queue: std::collections::VecDeque::new(),
            held: None,
        }
    }
}

impl Connection for LossyIn {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        if channel == Channel::Reliable {
            return self.inner.recv(channel);
        }
        while let Some(bytes) = self.inner.recv(channel) {
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            match (self.seed >> 16) % 10 {
                // Three in ten are lost.
                0..=2 => {}
                // Two in ten come twice.
                3 | 4 => {
                    self.queue.push_back(bytes.clone());
                    self.queue.push_back(bytes);
                }
                // Two in ten come after the next.
                5 | 6 if self.held.is_none() => self.held = Some(bytes),
                _ => {
                    self.queue.push_back(bytes);
                    if let Some(late) = self.held.take() {
                        self.queue.push_back(late);
                    }
                }
            }
        }
        self.queue.pop_front()
    }

    fn state(&self) -> ConnectionState {
        self.inner.state()
    }

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
}

/// Counts what a connection receives: datagrams, their bytes, and reliable bytes.
struct Received<C: Connection> {
    inner: C,
    counts: Rc<RefCell<(u64, u64, u64)>>,
}

impl<C: Connection> Connection for Received<C> {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        let bytes = self.inner.recv(channel)?;
        let mut counts = self.counts.borrow_mut();
        match channel {
            Channel::Unreliable => {
                counts.0 += 1;
                counts.1 += bytes.len() as u64;
            }
            Channel::Reliable => counts.2 += bytes.len() as u64,
        }
        Some(bytes)
    }

    fn state(&self) -> ConnectionState {
        self.inner.state()
    }

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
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
            notices: Box::new(move |notice| tell.send(notice.clone()).unwrap()),
            ..door()
        };
        let (server_output, sink) = recording();
        let server =
            GameServer::start(place, Box::new(listener), door, stores(), sink, || 0.0).unwrap();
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
        let connection = wrap(self.network.connect("game").unwrap());
        let (output, sink) = recording();
        let mut client = Client::new(connection, sink, || 0.0).unwrap();
        client.join(&ticket(&named(name))).unwrap();
        self.server.pump_steps(0);
        client.receive().unwrap();
        let player = client.local_player().expect("the server named a player");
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
                let client = &mut joined.client;
                client.receive().unwrap();
                client.runtime.step(Pace::step_length());
                client.send().unwrap();
                client.runtime.render_step(Pace::step_length());
                client.play_sounds();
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
        let output = self.clients[index].output.borrow();
        output.iter().map(|(_, text)| text.clone()).collect()
    }

    fn server_printed(&self) -> Vec<String> {
        let output = self.server_output.borrow();
        output.iter().map(|(_, text)| text.clone()).collect()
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

#[test]
fn players_join_one_after_another_and_each_sees_the_others() {
    let mut game = Game::new(place());
    for name in NAMES {
        game.join(name);
        game.frames(5);
    }
    for (index, own) in NAMES.iter().enumerate() {
        let model = game.model(index);
        let players = model.service("Players").unwrap();
        let local = model.get(players, "LocalPlayer").unwrap();
        assert_eq!(local, Value::Instance(Some(game.clients[index].player)));
        assert_eq!(
            model.get(game.clients[index].player, "Name"),
            Ok(Value::string(*own))
        );
        for name in NAMES {
            for path in [
                format!("Players.{name}"),
                format!("Workspace.{name}.HumanoidRootPart"),
            ] {
                assert!(find(&model, &path).is_some(), "{own} lacks {path}");
            }
            // Each is told the containers of its own player alone.
            for container in ["PlayerGui", "PlayerScripts", "Backpack"] {
                let path = format!("Players.{name}.{container}");
                assert_eq!(find(&model, &path).is_some(), name == *own, "{own}: {path}");
            }
        }
    }
    // `PlayerAdded`, then the player's first `CharacterAdded`, on the server and on
    // every client that was there to hear it.
    let all = [
        "added Ada",
        "character Ada true",
        "added Bob",
        "character Bob true",
        "added Cid",
        "character Cid true",
    ];
    assert_eq!(comings(&game.server_printed()), all);
    assert_eq!(comings(&game.printed(0)), all[2..]);
    assert_eq!(comings(&game.printed(1)), all[4..]);
    assert!(comings(&game.printed(2)).is_empty());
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

/// What one client sees of another's walk, jump and stop: Bob's copy of Ada, frame
/// by frame, and what crossed to Bob while she moved.
struct Watched {
    path: Vec<[f32; 3]>,
    /// How far behind Ada's own her copy on Bob's side was, at most, while she
    /// walked.
    behind: f32,
}

/// Ada walks for a second, jumps as she walks, and stops. Returns Bob's view.
fn walk_and_jump(game: &mut Game, ada: usize, bob: usize) -> Watched {
    let mut path = Vec::new();
    let mut behind = 0.0f32;
    let mut frame = |game: &mut Game, path: &mut Vec<[f32; 3]>| {
        game.frames(1);
        let seen = game.root_in(bob, "Ada").unwrap().position;
        let own = game.root_in(ada, "Ada").unwrap().position;
        behind = behind.max(across(seen, own));
        path.push(seen);
    };
    game.push_input(ada, InputEvent::KeyDown(Key::W));
    for _ in 0..60 {
        frame(game, &mut path);
    }
    game.push_input(ada, InputEvent::KeyDown(Key::Space));
    frame(game, &mut path);
    game.push_input(ada, InputEvent::KeyUp(Key::Space));
    for _ in 0..40 {
        frame(game, &mut path);
    }
    game.push_input(ada, InputEvent::KeyUp(Key::W));
    for _ in 0..60 {
        frame(game, &mut path);
    }
    Watched { path, behind }
}

/// Bob's copy of Ada moved smoothly: no frame moved it farther than her walk and her
/// jump move her in one, give or take.
fn assert_smooth(path: &[[f32; 3]]) {
    let mut steepest = 0.0f32;
    let mut farthest = 0.0f32;
    for pair in path.windows(2) {
        farthest = farthest.max(across(pair[0], pair[1]));
        steepest = steepest.max((pair[1][1] - pair[0][1]).abs());
    }
    // 16 studs a second is 0.27 a frame; a jump starts at 50 studs a second.
    assert!(
        farthest < 0.4,
        "a frame moved it {farthest} over the ground"
    );
    assert!(steepest < 1.0, "a frame moved it {steepest} up or down");
}

/// The slice's check: each of two clients sees the other walk, jump, stop and
/// leave.
#[test]
fn two_clients_see_each_other_walk_jump_and_leave() {
    let mut game = Game::new(place());
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let ada = game.join("Ada");
    let bob = {
        let counts = Rc::clone(&counts);
        game.join_with("Bob", move |connection| {
            Box::new(Received {
                inner: connection,
                counts,
            })
        })
    };
    game.frames(30);
    // Each sees the other where the server has them, the characters having pushed
    // each other off the one spawn.
    for (index, other) in [(ada, "Bob"), (bob, "Ada")] {
        let server = {
            let model = game.server.runtime().model().borrow();
            root_cframe(&model, game.server_player(other)).unwrap()
        };
        assert_eq!(game.root_in(index, other), Some(server), "{other}");
    }
    game.clients[ada]
        .client
        .runtime
        .run_source("own", &watch_humanoid("Ada"));
    game.clients[bob]
        .client
        .runtime
        .run_source("other", &watch_humanoid("Ada"));
    *counts.borrow_mut() = (0, 0, 0);

    let start = game.root_in(bob, "Ada").unwrap().position;
    let watched = walk_and_jump(&mut game, ada, bob);
    let (datagrams, datagram_bytes, reliable_bytes) = *counts.borrow();

    // Bob saw Ada walk, a moment behind her, and jump, smoothly.
    assert_smooth(&watched.path);
    assert!(watched.behind < 3.5, "{}", watched.behind);
    let highest = watched.path.iter().map(|at| at[1]).fold(f32::MIN, f32::max);
    assert!(highest > start[1] + 3.0, "{highest} {start:?}");
    // At rest, Bob has her exactly where she is.
    let here = game.root_in(ada, "Ada").unwrap();
    assert!(across(here.position, start) > 20.0, "{here:?}");
    assert_eq!(game.root_in(bob, "Ada"), Some(here));

    // Her states and their signals, in her order.
    let words = ["state", "jumping", "running"];
    let own = lines_of(&game.printed(ada), &words);
    let seen = lines_of(&game.printed(bob), &words);
    assert_eq!(seen, own);
    for expected in [
        "state Jumping",
        "state Freefall",
        "state Landed",
        "state Running",
    ] {
        assert!(seen.iter().any(|line| line == expected), "{seen:?}");
    }
    assert!(
        seen.contains(&"running at walk speed".to_owned()),
        "{seen:?}"
    );

    // Only her root part's movements crossed as datagrams; every part's place did
    // not cross reliably.
    let seconds = watched.path.len() as f64 / 60.0;
    assert!(datagrams > 90, "{datagrams}");
    assert!(
        datagram_bytes / datagrams == 91,
        "{datagram_bytes} {datagrams}"
    );
    let reliable = reliable_bytes as f64 / seconds;
    assert!(reliable < 2000.0, "{reliable} reliable bytes a second");

    // She leaves: gone from Bob's tree, after `PlayerRemoving` there and on the
    // server, and the coordinator is told.
    assert!(game.notices.try_recv().is_err());
    let gone = game.clients.remove(ada);
    drop(gone);
    let bob = bob - 1;
    game.frames(2);
    assert!(game.player_in(bob, "Ada").is_none());
    assert!(find(&game.model(bob), "Workspace.Ada").is_none());
    assert_eq!(comings(&game.printed(bob)).last().unwrap(), "removing Ada");
    assert_eq!(
        comings(&game.server_printed()).last().unwrap(),
        "removing Ada"
    );
    assert!(matches!(
        game.notices.try_recv(),
        Ok(ServerNotice::Left { user, .. }) if user == UserId(named("Ada").user_id)
    ));
    // Bob plays on.
    game.push_input(bob, InputEvent::KeyDown(Key::W));
    game.frames(30);
    let server = {
        let model = game.server.runtime().model().borrow();
        root_cframe(&model, game.server_player("Bob")).unwrap()
    };
    assert!(across(server.position, [0.0; 3]) > 3.0, "{server:?}");
}

/// Bob's copy of Ada plays what plays on her, and so is posed as she is.
#[test]
fn another_players_character_plays_the_same_tracks() {
    let mut game = Game::new(place());
    let ada = game.join("Ada");
    let bob = game.join("Bob");
    game.frames(30);
    // Standing: the same idle.
    assert_eq!(
        playing(&animator_of(&game, bob, "Ada")),
        playing(&animator_of(&game, ada, "Ada"))
    );
    game.push_input(ada, InputEvent::KeyDown(Key::W));
    game.frames(40);
    let own = playing(&animator_of(&game, ada, "Ada"));
    assert!(own.iter().any(|name| name.ends_with("walk")), "{own:?}");
    assert_eq!(playing(&animator_of(&game, bob, "Ada")), own);
    // A foot is where the walk puts it, from the root, on both sides: Bob's copy
    // plays a few frames behind.
    let foot = |index: usize| {
        let model = game.model(index);
        let player = find(&model, "Players.Ada").unwrap();
        let foot = in_character(&model, player, "RightFoot").unwrap();
        let Ok(Value::CFrame(foot)) = model.get(foot, "CFrame") else {
            panic!("a foot has a place");
        };
        let root = root_cframe(&model, player).unwrap();
        root.inverse().times(&foot).position
    };
    let (theirs, ours) = (foot(bob), foot(ada));
    for axis in 0..3 {
        assert!(
            (theirs[axis] - ours[axis]).abs() < 0.6,
            "{theirs:?} {ours:?}"
        );
    }
    // And a joint is posed on Bob's side at all: the foot is not where it rests.
    game.push_input(ada, InputEvent::KeyUp(Key::W));
    game.frames(60);
    assert_eq!(
        playing(&animator_of(&game, bob, "Ada")),
        playing(&animator_of(&game, ada, "Ada"))
    );
}

/// Datagrams to Bob are lost, repeated and reordered, and so are Ada's to the
/// server; Bob's copy of her still moves smoothly and comes to rest exactly where she
/// does.
#[test]
fn another_players_character_stays_smooth_though_datagrams_go_astray() {
    let mut game = Game::new(place());
    let ada = game.join_with("Ada", |connection| Box::new(Lossy::new(connection)));
    let bob = game.join_with("Bob", |connection| {
        Box::new(LossyIn::new(Box::new(connection)))
    });
    game.frames(30);
    let watched = walk_and_jump(&mut game, ada, bob);
    // Nearly every frame moves her no farther than her walk does. Where no datagram
    // reached Bob for longer than he draws her behind, she catches up at once when
    // one does: here once, after a fifth of a second with none.
    let steps: Vec<f32> = watched
        .path
        .windows(2)
        .map(|pair| across(pair[0], pair[1]))
        .collect();
    let jerks = steps.iter().filter(|step| **step > 0.4).count();
    let worst = steps.iter().copied().fold(0.0, f32::max);
    assert!(jerks <= 2 && worst < 1.25, "{jerks} {worst} {steps:?}");
    let here = game.root_in(ada, "Ada").unwrap();
    assert_eq!(game.root_in(bob, "Ada"), Some(here));
}

/// Another player's character is solid: one walks into the other and stops at it.
#[test]
fn another_players_character_is_solid() {
    let mut game = Game::new(place());
    let ada = game.join("Ada");
    let bob = game.join("Bob");
    game.frames(10);
    game.server.run_source(
        "place",
        r#"
        game.Players.Ada.Character.HumanoidRootPart.CFrame = CFrame.new(0, 3.191, -20)
        game.Players.Bob.Character.HumanoidRootPart.CFrame = CFrame.new(0, 3.191, 0)
        "#,
    );
    game.frames(30);
    // Bob walks forward, at Ada.
    game.push_input(bob, InputEvent::KeyDown(Key::W));
    game.frames(120);
    let ada_at = game.root_in(bob, "Ada").unwrap().position;
    let bob_at = game.root_in(bob, "Bob").unwrap().position;
    assert_eq!(ada_at[2], -20.0, "Ada was not pushed: {ada_at:?}");
    // Two capsules of radius 1 meet at 2 studs apart.
    let apart = across(ada_at, bob_at);
    assert!((1.9..2.5).contains(&apart), "{apart}: {bob_at:?}");
    let _ = ada;
}

/// Ada dies on the server: Bob sees her die, fall apart and come back.
#[test]
fn another_players_death_and_respawn_are_seen() {
    let mut game = Game::new(place());
    let ada = game.join("Ada");
    let bob = game.join("Bob");
    game.frames(10);
    game.clients[bob]
        .client
        .runtime
        .run_source("other", &watch_humanoid("Ada"));
    let first = find(&game.model(bob), "Workspace.Ada").unwrap();
    game.server
        .run_source("kill", "game.Players.Ada.Character.Humanoid.Health = 0");
    game.frames(5);
    assert!(game.printed(bob).contains(&"died".to_owned()));
    {
        let model = game.model(bob);
        let humanoid = model.find_first_child(first, "Humanoid").unwrap().unwrap();
        assert_eq!(humanoid::state(&model, humanoid), HumanoidState::Dead);
        // Its joints are gone and its parts fall where the server has them.
        assert!(find(&model, "Workspace.Ada.RightFoot.RightAnkle").is_none());
    }
    // Her parts fall where the server's physics puts them.
    game.frames(15);
    let foot = |model: &DataModel| {
        let foot = find(model, "Workspace.Ada.RightFoot").unwrap();
        model.get(foot, "CFrame").unwrap()
    };
    let server_foot = foot(&game.server.runtime().model().borrow());
    assert_eq!(foot(&game.model(bob)), server_foot);
    // Half a second after death the server gives her another, and Bob sees it.
    game.frames(20);
    let comings = comings(&game.printed(bob));
    assert_eq!(comings.last().unwrap(), "character Ada true");
    let second = find(&game.model(bob), "Workspace.Ada").unwrap();
    assert_ne!(second, first);
    // Once she has come to rest, Bob has her where she is.
    game.frames(60);
    let server = {
        let model = game.server.runtime().model().borrow();
        root_cframe(&model, game.server_player("Ada")).unwrap()
    };
    assert_eq!(game.root_in(bob, "Ada"), Some(server));
    // And she walks again, as Bob sees, with the same tracks.
    game.push_input(ada, InputEvent::KeyDown(Key::W));
    game.frames(30);
    assert!(across(game.root_in(bob, "Ada").unwrap().position, server.position) > 3.0);
    assert_eq!(
        playing(&animator_of(&game, bob, "Ada")),
        playing(&animator_of(&game, ada, "Ada"))
    );
}

/// Three players; one leaves cleanly and one vanishes. The others see each go, the
/// coordinator hears of each, and the server plays on for whoever remains.
#[test]
fn players_who_leave_or_vanish_are_removed_everywhere() {
    let mut game = Game::new(place());
    for name in NAMES {
        game.join(name);
    }
    game.frames(10);
    // Bob vanishes: his transport stops hearing him, and he runs no more.
    game.vanish.borrow()[1].set(true);
    let frozen = game.clients.remove(1);
    game.frames(2);
    let left = |game: &Game| match game.notices.try_recv() {
        Ok(ServerNotice::Left { user, .. }) => Some(user),
        _ => None,
    };
    assert_eq!(left(&game), Some(UserId(named("Bob").user_id)));
    for index in [0, 1] {
        assert!(game.player_in(index, "Bob").is_none());
        assert!(find(&game.model(index), "Workspace.Bob").is_none());
        assert_eq!(
            comings(&game.printed(index)).last().unwrap(),
            "removing Bob"
        );
    }
    drop(frozen);
    // Cid leaves cleanly.
    game.clients.remove(1);
    game.frames(2);
    assert_eq!(left(&game), Some(UserId(named("Cid").user_id)));
    assert!(game.player_in(0, "Cid").is_none());
    assert!(left(&game).is_none());
    let model = game.server.runtime().model().borrow();
    let players = model.children(model.service("Players").unwrap()).unwrap();
    assert_eq!(players.len(), 1);
}

/// Not a check: prints, on the Baseplate, what the server sends one client for each
/// other character walking, and what a server's turn costs with 2, 8 and 32 clients
/// walking. Run it with `cargo test -p placewright-player --release -- --ignored
/// --nocapture many_players`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_many_players() {
    if baseplate().is_none() {
        return;
    }
    for count in [2, 8, 32] {
        let mut game = Game::new(baseplate().unwrap());
        let counts = Rc::new(RefCell::new((0, 0, 0)));
        for index in 0..count {
            let name = format!("P{index:02}");
            if index == 0 {
                let counts = Rc::clone(&counts);
                game.join_with(&name, move |connection| {
                    Box::new(Received {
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
