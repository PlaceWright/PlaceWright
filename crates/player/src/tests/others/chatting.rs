//! The chat between clients, through the server: from what a player types to what every
//! player sees.

use placewright_chat::{self as chat, Answer, Hooks, Switches, Unfiltered};
use placewright_core::Signal;
use placewright_script::MouseButton;

use super::*;

const DT: f64 = 1.0 / 60.0;

type Told = Rc<RefCell<Vec<String>>>;

/// A game whose clients show whole frames, the chat among them.
struct Talk(Game);

impl Talk {
    fn new(names: &[&str]) -> Talk {
        Talk::over(place(), names)
    }

    fn over(place: DataModel, names: &[&str]) -> Talk {
        let mut talk = Talk(Game::new(place));
        for name in names {
            let at = talk.0.join(name);
            let runtime = &talk.0.clients[at].client.runtime;
            runtime.set_viewport_size([1280.0, 720.0]);
        }
        talk.frames(6);
        talk
    }

    fn frames(&mut self, count: usize) {
        self.frames_of(count, DT);
    }

    fn frames_of(&mut self, count: usize, passed: f64) {
        self.0.whole_frames_of(count, passed);
    }

    fn client(&self, at: usize) -> Rc<RefCell<DataModel>> {
        Rc::clone(self.0.clients[at].client.runtime.model())
    }

    fn server(&self) -> Rc<RefCell<DataModel>> {
        Rc::clone(self.0.server.runtime().model())
    }

    fn typed(&mut self, at: usize, text: &str) {
        self.press(at, Key::Slash);
        for letter in text.chars() {
            self.0.push_input(at, InputEvent::Text(letter));
        }
        self.frames(1);
        self.press(at, Key::Return);
    }

    fn press(&mut self, at: usize, key: Key) {
        self.0.push_input(at, InputEvent::KeyDown(key));
        self.0.push_input(at, InputEvent::KeyUp(key));
        self.frames(1);
    }

    fn says(&mut self, at: usize, channel: &str, text: &str) -> InstanceId {
        let model = self.client(at);
        let channel = named_channel(&model, channel);
        let message = chat::send(&model, channel, text, "").unwrap();
        self.frames(3);
        message
    }

    /// What a client's window shows, a line for each message.
    fn window(&self, at: usize) -> Vec<String> {
        let model = self.client(at);
        let model = model.borrow();
        let list = core(&model, "Chat.Window.Messages").unwrap();
        let mut lines = labels(&model, list, "Message");
        // What every player is told on the way in.
        lines.retain(|line| !line.contains("Type /help"));
        lines
    }

    fn bubbles(&self, at: usize) -> Vec<String> {
        let model = self.client(at);
        let model = model.borrow();
        let gui = model.service("CoreGui").unwrap();
        labels(&model, gui, "Text")
    }

    /// Something of the chat's own on a client, by its place in `CoreGui`.
    fn read<T>(&self, at: usize, path: &str, get: impl Fn(&DataModel, InstanceId) -> T) -> T {
        let model = self.client(at);
        let model = model.borrow();
        let found = core(&model, path).unwrap_or_else(|| panic!("no {path}"));
        get(&model, found)
    }

    fn set(&self, at: usize, class: &str, property: &str, value: Value) {
        let model = self.client(at);
        let mut model = model.borrow_mut();
        let config = config(&model, class);
        model.set(config, property, value).unwrap();
    }
}

fn config(model: &DataModel, class: &str) -> InstanceId {
    let service = model.service("TextChatService").unwrap();
    let found = model.find_first_child_of_class(service, class);
    found.unwrap().unwrap()
}

fn core(model: &DataModel, path: &str) -> Option<InstanceId> {
    let mut at = model.service("CoreGui")?;
    for name in path.split('.') {
        at = model.find_first_child(at, name).ok()??;
    }
    Some(at)
}

/// The texts of what is under an instance and has a name, without their marks.
fn labels(model: &DataModel, under: InstanceId, name: &str) -> Vec<String> {
    let all = model.descendants(under).unwrap();
    let named = all
        .into_iter()
        .filter(|id| &*model.name(*id).unwrap() == name);
    let seen = named.filter(|id| model.read(*id).flag("Visible", true));
    seen.map(|id| bare(&model.read(id).text("Text").unwrap()))
        .collect()
}

fn bare(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for letter in text.chars() {
        match letter {
            '<' => inside = true,
            '>' => inside = false,
            letter if !inside => out.push(letter),
            _ => {}
        }
    }
    out
}

fn named_channel(model: &Rc<RefCell<DataModel>>, name: &str) -> InstanceId {
    let path = format!("TextChatService.TextChannels.{name}");
    find(&model.borrow(), &path).unwrap_or_else(|| panic!("no {name}"))
}

fn status(model: &Rc<RefCell<DataModel>>, message: InstanceId) -> u32 {
    model.borrow().read(message).item("Status", 0)
}

/// Keeps the texts, and the texts of the messages, that a signal is fired with.
fn told(model: &Rc<RefCell<DataModel>>, id: InstanceId, signal: &str) -> Told {
    let told = Told::default();
    let (keeps, of) = (Rc::clone(&told), Rc::downgrade(model));
    let hear = move |args: &[Value]| {
        let of = of.upgrade().unwrap();
        let words = args.iter().filter_map(|arg| match arg {
            Value::String(text) => Some(text.to_string()),
            Value::Instance(Some(id)) => {
                let of = of.borrow();
                let text = of.read(*id).text("Text");
                Some(text.unwrap_or_else(|| of.name(*id).unwrap()).to_string())
            }
            _ => None,
        });
        keeps.borrow_mut().push(words.collect::<Vec<_>>().join("|"));
    };
    let mut model = model.borrow_mut();
    model
        .connect(id, Signal::named(signal), Rc::new(hear))
        .unwrap();
    told
}

fn service(model: &Rc<RefCell<DataModel>>) -> InstanceId {
    model.borrow().service("TextChatService").unwrap()
}

/// New properties of a class, with some set.
fn given(
    model: &Rc<RefCell<DataModel>>,
    class: &str,
    properties: &[(&str, Value)],
) -> Option<InstanceId> {
    let mut model = model.borrow_mut();
    let made = model.create(class).unwrap();
    for (name, value) in properties {
        model.set(made, name, value.clone()).unwrap();
    }
    Some(made)
}

#[test]
fn a_place_has_its_channels_and_commands_and_every_player_is_in_them() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    for model in [talk.server(), talk.client(0), talk.client(1)] {
        for channel in ["RBXGeneral", "RBXSystem"] {
            let channel = named_channel(&model, channel);
            let model = model.borrow();
            let names: Vec<String> = model
                .children(channel)
                .unwrap()
                .into_iter()
                .map(|source| model.name(source).unwrap().to_string())
                .collect();
            assert_eq!(names, ["Ada", "Bob"]);
        }
        let commands = "TextChatService.TextChatCommands.RBXWhisperCommand";
        let model = model.borrow();
        let whisper = find(&model, commands).unwrap();
        let read = model.read(whisper);
        assert_eq!(read.text("PrimaryAlias").as_deref(), Some("/whisper"));
        assert_eq!(read.text("SecondaryAlias").as_deref(), Some("/w"));
    }
    talk.0.clients.remove(1);
    talk.frames(3);
    let left = named_channel(&talk.server(), "RBXGeneral");
    assert_eq!(talk.server().borrow().children(left).unwrap().len(), 1);
}

#[test]
fn what_a_player_types_is_seen_by_all_in_the_window_and_in_bubbles() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    let server = talk.server();
    let chatted = told(&server, talk.0.server_player("Ada"), "Chatted");
    let [sending, own, others] = [
        (0, "SendingMessage"),
        (0, "MessageReceived"),
        (1, "MessageReceived"),
    ]
    .map(|(at, signal)| {
        let model = talk.client(at);
        told(&model, service(&model), signal)
    });
    talk.typed(0, "Hello <b>there</b>");
    talk.frames(4);
    // Shown letter for letter, so nobody can write marks for others to see.
    let said = "Hello &lt;b&gt;there&lt;/b&gt;";
    for at in [0, 1] {
        assert_eq!(talk.window(at), [format!("Ada: {said}")]);
        assert_eq!(talk.bubbles(at), [said]);
    }
    assert_eq!(*chatted.borrow(), ["Hello <b>there</b>"]);
    for told in [sending, own, others] {
        assert_eq!(*told.borrow(), [said]);
    }
    // The bar is empty again and nobody types in it.
    let entry = talk.read(0, "Chat.Bar.Entry", |model, id| model.read(id).text("Text"));
    assert_eq!(entry.as_deref(), Some(""));
    assert!(!talk.0.clients[0].client.runtime.is_typing());
}

#[test]
fn a_message_is_answered_with_what_became_of_it() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    let model = talk.client(0);
    let channel = named_channel(&model, "RBXGeneral");
    chat::set_clock(&model.borrow(), Rc::new(|| 1_700_000_000.0));
    let sent = chat::send(&model, channel, "hi", "note").unwrap();
    let stamp = model.borrow().get(sent, "Timestamp").unwrap();
    let expected = placewright_classdata::Record::DateTime(1_700_000_000_000);
    assert_eq!(stamp, expected.into());
    assert_eq!(status(&model, sent), 3);
    talk.frames(3);
    assert_eq!(status(&model, sent), 2);
    let read = model
        .borrow()
        .read(sent)
        .text("Metadata")
        .unwrap()
        .to_string();
    assert_eq!(read, "note");

    let long = "x".repeat(201);
    for (text, metadata) in [(&*long, ""), ("hi", &*long)] {
        let refused = chat::send(&model, channel, text, metadata).unwrap();
        assert_eq!(status(&model, refused), 8);
        assert_eq!(
            model.borrow().read(refused).text("Text").as_deref(),
            Some("")
        );
    }
    // Nobody but the system speaks in its channel.
    let refused = talk.says(0, "RBXSystem", "hi");
    assert_eq!(status(&model, refused), 7);
    // Too many at once.
    let sent: Vec<InstanceId> = (0..9)
        .map(|n| chat::send(&model, channel, &format!("again {n}"), "").unwrap())
        .collect();
    talk.frames(3);
    let status: Vec<u32> = sent.iter().map(|sent| status(&model, *sent)).collect();
    assert_eq!(status, [2, 2, 2, 2, 2, 2, 5, 5, 5]);
    let seen = talk.window(1);
    assert_eq!(seen.len(), 7, "{seen:?}");
    // The server's scripts are done with each as it is answered.
    assert!(chat::take_done(&talk.server().borrow()).is_empty());
}

#[test]
fn a_player_taken_out_of_a_channel_neither_speaks_nor_hears() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    let server = talk.server();
    let bob = find(
        &server.borrow(),
        "TextChatService.TextChannels.RBXGeneral.Bob",
    )
    .unwrap();
    let mute = Value::Bool(false);
    server.borrow_mut().set(bob, "CanSend", mute).unwrap();
    talk.frames(2);
    let refused = talk.says(1, "RBXGeneral", "hi");
    assert_eq!(status(&talk.client(1), refused), 7);
    server.borrow_mut().destroy(bob).unwrap();
    talk.says(0, "RBXGeneral", "alone");
    assert_eq!(talk.window(0), ["Ada: alone"]);
    assert_eq!(talk.window(1), [""; 0]);
    // And is let in again by a script.
    let channel = named_channel(&server, "RBXGeneral");
    let user = named("Bob").user_id;
    let (first, second) = {
        let mut model = server.borrow_mut();
        let first = chat::add_user(&mut model, channel, user).unwrap();
        (first, chat::add_user(&mut model, channel, user).unwrap())
    };
    assert!(first.1 && !second.1 && first.0 == second.0);
    assert_eq!(chat::add_user(&mut server.borrow_mut(), channel, 5), None);
    talk.frames(2);
    talk.says(0, "RBXGeneral", "together");
    assert_eq!(talk.window(1), ["Ada: together"]);
}

#[test]
fn the_place_decides_who_receives_and_the_filter_what_they_read() {
    let mut talk = Talk::new(&["Ada", "Bob", "Cid"]);
    let server = talk.server();
    let channel = named_channel(&server, "RBXGeneral");
    let of = Rc::downgrade(&server);
    let hooks = Hooks::of(&server.borrow(), channel);
    hooks.set_should_deliver(Some(Rc::new(move |_, source| {
        let of = of.upgrade().unwrap();
        let name = of.borrow().name(source).unwrap();
        &*name == "Bob"
    })));
    // The filter takes its time over one, and those after it wait.
    let held: Rc<RefCell<Vec<Answer>>> = Rc::default();
    let holds = Rc::clone(&held);
    let filter = move |asked: Unfiltered<'_>, answer: Answer| match asked.text {
        "slow" => holds.borrow_mut().push(answer),
        "bad" => answer(Err("no".to_owned())),
        text => answer(Ok(text.replace("darn", "####"))),
    };
    chat::set_filter(&server.borrow(), Rc::new(filter));
    talk.says(0, "RBXGeneral", "darn it");
    // Its sender sees it whatever the place says.
    assert_eq!(talk.window(0), ["Ada: #### it"]);
    assert_eq!(talk.window(1), ["Ada: #### it"]);
    assert_eq!(talk.window(2), [""; 0]);
    talk.says(0, "RBXGeneral", "slow");
    talk.says(0, "RBXGeneral", "after");
    assert_eq!(talk.window(1).len(), 1);
    held.borrow_mut().pop().unwrap()(Ok("slow".to_owned()));
    talk.frames(3);
    assert_eq!(talk.window(1)[1..], ["Ada: slow", "Ada: after"]);
    let bad = talk.says(0, "RBXGeneral", "bad");
    assert_eq!(status(&talk.client(0), bad), 4);
    assert_eq!(talk.window(1).len(), 3);
}

#[test]
fn the_place_changes_how_a_message_looks() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    let model = talk.client(1);
    let at = service(&model);
    let hooks = Hooks::of(&model.borrow(), at);
    let (a, b, c) = (Rc::clone(&model), Rc::clone(&model), Rc::clone(&model));
    hooks.set_incoming(Some(Rc::new(move |message| {
        let was = a.borrow().read(message).text("PrefixText").unwrap();
        let prefix = Value::string(format!("[VIP] {was}"));
        given(&a, "TextChatMessageProperties", &[("PrefixText", prefix)])
    })));
    hooks.set_window_added(Some(Rc::new(move |_| {
        let made = chat::derive_message_properties(&mut b.borrow_mut());
        let red = Value::Color3([1.0, 0.0, 0.0]);
        b.borrow_mut().set(made?, "TextColor3", red).unwrap();
        made
    })));
    hooks.set_bubble_added(Some(Rc::new(move |_, over| {
        assert_eq!(over, None);
        let black = Value::Color3([0.0; 3]);
        let look = [("BackgroundColor3", black), ("Text", Value::string("..."))];
        given(&c, "BubbleChatMessageProperties", &look)
    })));
    talk.says(0, "RBXGeneral", "hi");
    assert_eq!(talk.window(0), ["Ada: hi"]);
    assert_eq!(talk.window(1), ["[VIP] Ada: hi"]);
    let model = model.borrow();
    let all = model
        .descendants(model.service("CoreGui").unwrap())
        .unwrap();
    let find = |name: &str| {
        let mut all = all.iter().rev().copied();
        all.find(|id| &*model.name(*id).unwrap() == name).unwrap()
    };
    let line = model.read(find("Message")).color("TextColor3", [0.0; 3]);
    assert_eq!(line, [1.0, 0.0, 0.0]);
    let bubble = model.read(find("Text"));
    assert_eq!(bubble.color("BackgroundColor3", [1.0; 3]), [0.0; 3]);
    assert_eq!(bubble.text("Text").as_deref(), Some("..."));
}

#[test]
fn a_command_runs_on_its_sender_and_the_server_and_is_not_said() {
    let mut place = place();
    let service = place.create_service("TextChatService").unwrap();
    for (name, delivers) in [("/spin", false), ("gg", true)] {
        let command = place.create("TextChatCommand").unwrap();
        place.set(command, "Name", Value::string(name)).unwrap();
        let alias = Value::string(name);
        place.set(command, "PrimaryAlias", alias).unwrap();
        let delivers = Value::Bool(delivers);
        place.set(command, "DeliverMessage", delivers).unwrap();
        place.set_parent(command, Some(service)).unwrap();
    }
    let mut talk = Talk::over(place, &["Ada", "Bob"]);
    let sides = [talk.server(), talk.client(0), talk.client(1)];
    let told = |name: &str| {
        let path = format!("TextChatService.{name}");
        sides.each_ref().map(|model| {
            let command = find(&model.borrow(), &path).unwrap();
            told(model, command, "Triggered")
        })
    };
    let [spin, good] = ["/spin", "gg"].map(told);
    talk.says(0, "RBXGeneral", "/Spin fast");
    talk.says(0, "RBXGeneral", "GG all");
    let heard = |told: [Told; 3]| told.map(|told| told.borrow().clone());
    let once = |text: &str| vec![text.to_owned()];
    assert_eq!(
        heard(spin),
        [once("Ada|/Spin fast"), once("Ada|/Spin fast"), vec![]]
    );
    // One that is said too is told the alias.
    assert_eq!(heard(good), [once("Ada|gg"), once("Ada|gg"), vec![]]);
    assert_eq!(talk.window(1), ["Ada: GG all"]);
}

#[test]
fn a_whisper_is_between_two_and_a_muted_player_is_not_seen() {
    let mut talk = Talk::new(&["Ada", "Bob", "Cid"]);
    talk.typed(0, "/w bo");
    talk.frames(4);
    talk.typed(0, "psst");
    talk.frames(4);
    assert_eq!(talk.window(0), ["[To Bob] Ada: psst"]);
    assert_eq!(talk.window(1), ["[From Ada] Ada: psst"]);
    assert_eq!(talk.window(2), [""; 0]);
    let to = talk.read(0, "Chat.Bar.To", |model, id| model.read(id).text("Text"));
    assert_eq!(to.as_deref(), Some("[To Bob]"));
    // Backspace in the empty bar goes back to everyone.
    talk.press(0, Key::Slash);
    talk.press(0, Key::Backspace);
    talk.press(0, Key::Return);
    talk.typed(0, "all");
    talk.frames(4);
    assert_eq!(talk.window(2), ["Ada: all"]);

    talk.typed(2, "/mute Ada");
    talk.says(0, "RBXGeneral", "unheard");
    assert_eq!(talk.window(2).len(), 2);
    assert!(talk.window(2)[1].contains("no longer see what Ada says"));
    talk.typed(2, "/unmute Ada");
    talk.says(0, "RBXGeneral", "heard");
    assert_eq!(talk.window(2).last().unwrap(), "Ada: heard");
    talk.typed(2, "/cls");
    talk.frames(2);
    assert_eq!(talk.window(2), [""; 0]);
    talk.typed(2, "/w nobody");
    talk.typed(2, "/e nothing");
    talk.typed(2, "/t");
    talk.frames(2);
    let says = talk.window(2);
    assert_eq!(says.len(), 3, "{says:?}");
}

#[test]
fn a_team_has_a_channel_of_its_own() {
    let mut talk = Talk::new(&["Ada", "Bob", "Cid"]);
    talk.0.server.run_source(
        "teams",
        r#"
        local red = Instance.new("Team")
        red.Name = "Reds"
        red.TeamColor = BrickColor.new("Bright red")
        red.AutoAssignable = false
        red.Parent = game:GetService("Teams")
        for _, name in { "Ada", "Bob" } do
            game.Players[name].Team = red
        end
        "#,
    );
    talk.frames(6);
    assert!(talk.window(0)[0].contains("on the team Reds"));
    talk.typed(0, "/team");
    talk.typed(0, "go left");
    talk.frames(4);
    assert_eq!(talk.window(1).last().unwrap(), "[Team] Ada: go left");
    assert_eq!(talk.window(2), [""; 0]);
    // Off the team, and out of its channel.
    talk.0
        .server
        .run_source("off", "game.Players.Bob.Team = nil");
    talk.frames(3);
    talk.says(0, "RBXTeamBright red", "go right");
    assert_eq!(talk.window(1).last().unwrap(), "[Team] Ada: go left");
}

#[test]
fn the_window_is_where_and_as_its_configurations_say() {
    let mut talk = Talk::new(&["Ada"]);
    let place = |talk: &Talk, class: &str| {
        let model = talk.client(0);
        let model = model.borrow();
        let read = model.read(config(&model, class));
        let pair = |name| read.pair(name).unwrap();
        (pair("AbsolutePosition"), pair("AbsoluteSize"))
    };
    let (at, size) = place(&talk, "ChatWindowConfiguration");
    assert_eq!((at, size[0]), ([8.0, 4.0], 475.0));
    let (bar, _) = place(&talk, "ChatInputBarConfiguration");
    assert!(bar[1] >= at[1] + size[1]);

    let right = Value::enum_item("HorizontalAlignment", 2);
    let foot = Value::enum_item("VerticalAlignment", 2);
    let window = "ChatWindowConfiguration";
    talk.set(0, window, "HorizontalAlignment", right);
    talk.set(0, window, "VerticalAlignment", foot);
    // No more than twice as wide, nor less than half as tall.
    talk.set(0, window, "WidthScale", Value::Number(0.6));
    talk.set(0, window, "HeightScale", Value::Number(0.1));
    talk.frames(3);
    let (now, small) = place(&talk, window);
    assert_eq!(small[0], 285.0);
    assert!((small[1] - size[1] / 2.0).abs() <= 1.0, "{small:?}");
    assert_eq!(now[0], 1280.0 - 285.0 - 8.0);
    let (bar, tall) = place(&talk, "ChatInputBarConfiguration");
    assert_eq!(bar[1] + tall[1], 720.0 - 58.0 - 8.0);

    talk.set(0, window, "Enabled", Value::Bool(false));
    talk.set(
        0,
        "ChatInputBarConfiguration",
        "Enabled",
        Value::Bool(false),
    );
    talk.frames(2);
    let shown = |model: &DataModel, id| model.read(id).flag("Visible", false);
    for path in ["Chat.Window", "Chat.Bar", "ChatButton.Button"] {
        assert!(!talk.read(0, path, shown), "{path}");
    }
}

#[test]
fn a_window_nobody_minds_fades_and_comes_back() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    talk.says(0, "RBXGeneral", "hi");
    let look = |talk: &Talk| {
        let clear = |name: &'static str| {
            move |model: &DataModel, id| (model.read(id).number(name, 0.0) * 100.0).round()
        };
        [
            talk.read(1, "Chat.Window", clear("BackgroundTransparency")),
            talk.read(1, "Chat.Window.Messages.Message", clear("TextTransparency")),
            talk.read(1, "Chat.Bar", clear("BackgroundTransparency")),
            talk.read(1, "Chat.Bar.Entry", clear("TextTransparency")),
        ]
    };
    assert_eq!(look(&talk), [30.0, 0.0, 20.0, 0.0]);
    talk.frames_of(50, 0.1);
    assert_eq!(look(&talk), [100.0, 0.0, 100.0, 100.0]);
    talk.frames_of(300, 0.1);
    assert_eq!(look(&talk), [100.0; 4]);
    // A new message brings back the words and nothing else.
    talk.says(0, "RBXGeneral", "again");
    talk.frames(60);
    assert_eq!(look(&talk), [100.0, 0.0, 100.0, 100.0]);
    // The mouse over it brings it back.
    let over = InputEvent::MouseMove {
        position: [60.0, 120.0],
        delta: [0.0; 2],
    };
    talk.0.push_input(1, over);
    talk.frames(60);
    assert_eq!(look(&talk), [30.0, 0.0, 20.0, 0.0]);
}

#[test]
fn the_older_chat_starts_closed_and_opens_at_the_top_left() {
    let mut place = place();
    let service = place.create_service("TextChatService").unwrap();
    let older = Value::enum_item("ChatVersion", 0);
    place.set_unchecked(service, "ChatVersion", older).unwrap();
    let mut talk = Talk::over(place, &["Ada"]);
    let flag = |talk: &Talk, path: &str, name: &'static str| {
        talk.read(0, path, |model, id| model.read(id).flag(name, true))
    };
    assert!(!flag(&talk, "Chat", "Enabled"));
    // What greets the player is nothing to be read, and what comes later is.
    assert!(!flag(&talk, "ChatButton.Button.Unread", "Visible"));
    talk.says(0, "RBXGeneral", "hi");
    assert!(flag(&talk, "ChatButton.Button.Unread", "Visible"));
    talk.frames_of(50, 0.1);

    let gui = "local gui = game:GetService('StarterGui')";
    talk.run(
        Some(0),
        &format!("{gui} print('>', gui:GetCore('ChatActive')) gui:SetCore('ChatActive', true)"),
    );
    assert_eq!(talk.heard(Some(0)), ["> false"]);
    assert!(flag(&talk, "Chat", "Enabled"));
    let look = |talk: &Talk, path: &str| {
        talk.read(0, path, |model, id| {
            let read = model.read(id);
            let pair = |name| read.pair(name).unwrap().map(f32::round);
            let clear = (read.number("BackgroundTransparency", 0.0) * 10.0).round();
            (pair("AbsolutePosition"), pair("AbsoluteSize"), clear)
        })
    };
    // It takes 0.4 by 0.34 of the 1280 by 662 under the top bar, with its bar at the foot.
    assert_eq!(
        look(&talk, "Chat.Window"),
        ([0.0, 2.0], [512.0, 179.0], 6.0)
    );
    assert_eq!(look(&talk, "Chat.Bar"), ([0.0, 183.0], [512.0, 42.0], 6.0));
    // It goes with nobody having touched the mouse.
    talk.frames_of(50, 0.1);
    for path in ["Chat.Window", "Chat.Bar", "Chat.Bar.Field"] {
        assert_eq!(look(&talk, path).2, 10.0, "{path}");
    }
}

#[test]
fn a_place_that_names_no_chat_has_the_older_one() {
    let place = placewright_testkit::tree::model();
    let mut talk = Talk::over(place, &["Ada"]);
    let open = |talk: &Talk| talk.read(0, "Chat", |model, id| model.read(id).flag("Enabled", true));
    assert!(!open(&talk));
    talk.press(0, Key::Slash);
    talk.frames(2);
    assert!(open(&talk));
}

#[test]
fn the_button_in_the_top_bar_opens_and_closes_the_window() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    let open =
        |talk: &Talk| talk.read(1, "Chat", |model, id| model.read(id).flag("Enabled", false));
    assert!(open(&talk));
    let press = |talk: &mut Talk| {
        let position = [30.0, 29.0];
        let delta = [0.0; 2];
        talk.0
            .push_input(1, InputEvent::MouseMove { position, delta });
        for event in [
            InputEvent::MouseButtonDown(MouseButton::Left),
            InputEvent::MouseButtonUp(MouseButton::Left),
        ] {
            talk.0.push_input(1, event);
            talk.frames(2);
        }
    };
    press(&mut talk);
    assert!(!open(&talk));
    talk.says(0, "RBXGeneral", "hi");
    let unread = |model: &DataModel, id| model.read(id).flag("Visible", false);
    assert!(talk.read(1, "ChatButton.Button.Unread", unread));
    press(&mut talk);
    assert!(open(&talk));
    assert!(!talk.read(1, "ChatButton.Button.Unread", unread));
    // What scripts put in the bar begins after it.
    let taken = talk.0.clients[1].client.runtime.gui().taken_of_bar;
    assert_eq!(taken, 64.0);
    // Scripts turn it all off.
    Switches::of(&talk.client(1).borrow()).off.set(true);
    talk.frames(2);
    assert!(!talk.read(1, "Chat.Window", unread));
    assert!(!talk.read(1, "ChatButton.Button", unread));
}

#[test]
fn a_tab_shows_its_channel_and_is_spoken_in() {
    let mut place = place();
    let service = place.create_service("TextChatService").unwrap();
    let trade = place.create("TextChannel").unwrap();
    place.set(trade, "Name", Value::string("Trade")).unwrap();
    let joins = Value::Bool(true);
    place.set(trade, "AddPlayersOnJoin", joins).unwrap();
    place.set_parent(trade, Some(service)).unwrap();
    let mut talk = Talk::over(place, &["Ada", "Bob"]);
    talk.set(0, "ChannelTabsConfiguration", "Enabled", Value::Bool(true));
    talk.frames(3);
    let tabs = |talk: &Talk| {
        let model = talk.client(0);
        let model = model.borrow();
        let strip = core(&model, "Chat.Window.Tabs").unwrap();
        let mut names = labels(&model, strip, "Tab");
        names.sort();
        names
    };
    assert_eq!(tabs(&talk), ["General", "Trade"]);
    let [x, y] = {
        let model = talk.client(0);
        let model = model.borrow();
        let strip = core(&model, "Chat.Window.Tabs").unwrap();
        let mut all = model.children(strip).unwrap().into_iter();
        let is = |id: &InstanceId| model.read(*id).text("Text").as_deref() == Some("Trade");
        let tab = model.read(all.find(is).unwrap());
        let at = tab.pair("AbsolutePosition").unwrap();
        [at[0] + 10.0, at[1] + 58.0 + 10.0]
    };
    talk.says(1, "RBXGeneral", "hi all");
    let delta = [0.0; 2];
    let position = [x, y];
    talk.0
        .push_input(0, InputEvent::MouseMove { position, delta });
    let button = MouseButton::Left;
    talk.0.push_input(0, InputEvent::MouseButtonDown(button));
    talk.frames(1);
    talk.0.push_input(0, InputEvent::MouseButtonUp(button));
    talk.frames(3);
    assert_eq!(talk.window(0), [""; 0]);
    talk.typed(0, "selling hats");
    talk.frames(4);
    assert_eq!(talk.window(0), ["Ada: selling hats"]);
    // Bob's one window shows every channel, until it is to show the default ones.
    assert_eq!(talk.window(1), ["Bob: hi all", "Ada: selling hats"]);
    let mode = Value::enum_item("TextChannelDisplayMode", 1);
    talk.set(1, "ChatWindowConfiguration", "TextChannelDisplayMode", mode);
    talk.frames(2);
    assert_eq!(talk.window(1), ["Bob: hi all"]);
}

#[test]
fn a_place_may_have_its_own_window_and_its_own_text_box() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    let model = talk.client(1);
    let (window, entry) = {
        let general = named_channel(&model, "RBXGeneral");
        let mut model = model.borrow_mut();
        let players = model.service("Players").unwrap();
        let own = model.read(players).instance("LocalPlayer").unwrap();
        let gui = model.find_first_child_of_class(own, "PlayerGui");
        let screen = model.create("ScreenGui").unwrap();
        model.set_parent(screen, gui.unwrap()).unwrap();
        let window = model.create("TextChannelWindow").unwrap();
        let target = Value::Instance(Some(general));
        model.set(window, "Target", target).unwrap();
        model.set_parent(window, Some(screen)).unwrap();
        let entry = model.create("TextBox").unwrap();
        model.set(entry, "Text", Value::string("")).unwrap();
        model.set_parent(entry, Some(screen)).unwrap();
        (window, entry)
    };
    talk.set(
        1,
        "ChatInputBarConfiguration",
        "TextBox",
        Value::Instance(Some(entry)),
    );
    talk.frames(3);
    talk.says(0, "RBXGeneral", "hi");
    assert_eq!(
        labels(&model.borrow(), window, "Message"),
        ["Ada: hi"],
        "the place's window"
    );
    talk.press(1, Key::Slash);
    assert_eq!(
        talk.0.clients[1].client.runtime.gui().focused(),
        Some(entry)
    );
    talk.frames(1);
    let bar = |model: &DataModel| {
        let bar = config(model, "ChatInputBarConfiguration");
        model.read(bar).flag("IsFocused", false)
    };
    assert!(bar(&model.borrow()));
    for letter in "yes".chars() {
        talk.0.push_input(1, InputEvent::Text(letter));
    }
    talk.frames(1);
    talk.press(1, Key::Return);
    talk.frames(4);
    assert!(!bar(&model.borrow()));
    assert_eq!(talk.window(0), ["Ada: hi", "Bob: yes"]);
}

#[test]
fn what_is_typed_after_a_stroke_is_completed() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    talk.press(0, Key::Slash);
    for letter in "/w".chars() {
        talk.0.push_input(0, InputEvent::Text(letter));
    }
    talk.frames(2);
    let rows = |talk: &Talk| {
        let model = talk.client(0);
        let model = model.borrow();
        let top = core(&model, "Chat.Suggestions").unwrap();
        labels(&model, top, "Suggestion")
    };
    assert_eq!(rows(&talk), ["/whisper speaks to one player only"]);
    talk.0.push_input(0, InputEvent::Text(' '));
    talk.frames(2);
    assert_eq!(rows(&talk), ["/w Bob"]);
    let off = Value::Bool(false);
    talk.set(0, "ChatInputBarConfiguration", "AutocompleteEnabled", off);
    talk.frames(2);
    assert_eq!(rows(&talk), [""; 0]);
}

#[test]
fn bubbles_go_after_a_while_and_are_no_more_than_a_few() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    for text in ["one", "two", "three", "four"] {
        talk.says(0, "RBXGeneral", text);
    }
    assert_eq!(talk.bubbles(1), ["two", "three", "four"]);
    talk.set(
        1,
        "BubbleChatConfiguration",
        "BubbleDuration",
        Value::Number(2.0),
    );
    talk.frames_of(30, 0.1);
    assert_eq!(talk.bubbles(1), [""; 0]);
    assert_eq!(talk.bubbles(0).len(), 3);
    talk.set(1, "BubbleChatConfiguration", "Enabled", Value::Bool(false));
    talk.says(0, "RBXGeneral", "five");
    assert_eq!(talk.bubbles(1), [""; 0]);
}

#[test]
fn a_part_speaks_on_one_client_or_on_all() {
    let mut talk = Talk::new(&["Ada", "Bob"]);
    let model = talk.client(0);
    let over = find(&model.borrow(), "Workspace.Baseplate").unwrap();
    let displayed = told(&model, service(&model), "BubbleDisplayed");
    chat::display_bubble(&model, over, "Only you");
    talk.frames(2);
    assert_eq!(talk.bubbles(0), ["Only you"]);
    assert_eq!(talk.bubbles(1), [""; 0]);
    assert_eq!(*displayed.borrow(), ["Baseplate|Only you"]);

    let server = talk.server();
    let over = find(&server.borrow(), "Workspace.Baseplate").unwrap();
    chat::speak(&server, over, "All of you", 0);
    talk.frames(3);
    assert_eq!(talk.bubbles(1), ["All of you"]);
}

impl Talk {
    /// Runs a script on a client, or on the server for none, with the service as `chat` and
    /// its usual channel as `all`.
    fn run(&mut self, at: Option<usize>, source: &str) {
        let runtime = match at {
            Some(at) => &self.0.clients[at].client.runtime,
            None => self.0.server.runtime(),
        };
        let source = format!(
            "local chat = game:GetService('TextChatService')
            local all = chat:WaitForChild('TextChannels'):WaitForChild('RBXGeneral')
            {source}"
        );
        runtime.run_source("test", &source);
        self.frames(8);
    }

    /// What a script printed that begins with a `>`.
    fn heard(&self, at: Option<usize>) -> Vec<String> {
        let printed = match at {
            Some(at) => self.0.printed(at),
            None => self.0.server_printed(),
        };
        lines_of(&printed, &[">"])
    }
}

#[test]
fn a_script_sends_a_message_and_waits_for_the_answer() {
    let mut talk = Talk::new(&["Ada", "Bea"]);
    let hears = "local function tell(name)
            return function(message)
                print('>', name, message.Status.Name, message.Text, message.TextSource)
            end
        end
        chat.SendingMessage:Connect(tell('sending'))
        chat.MessageReceived:Connect(tell('received'))
        all.MessageReceived:Connect(tell('in channel'))";
    talk.run(Some(0), hears);
    talk.run(Some(1), hears);
    talk.run(
        Some(0),
        "local message = all:SendAsync('hello', 'note')
        print('> sent', message.Status.Name, message.Metadata, message.Parent)
        print('>', pcall(function() message.Text = 'changed' end))
        print('> long', all:SendAsync(string.rep('a', 201)).Status.Name)",
    );
    assert_eq!(
        talk.heard(Some(0)),
        [
            "> sending Sending hello Ada",
            "> received Success hello Ada",
            "> in channel Success hello Ada",
            "> sent Success note nil",
            "> false test:5: Unable to assign property Text. Property is read only",
            "> received Success <font color=\"#CDD0D6\">Your message is too long.</font> nil",
            "> long MessageTooLong",
        ]
    );
    let other = [
        "> received Success hello Ada",
        "> in channel Success hello Ada",
    ];
    assert_eq!(talk.heard(Some(1)), other);
    // What nobody can do where they are.
    talk.run(None, "print('>', pcall(all.SendAsync, all, 'x'))");
    let refused = "> false SendAsync can only be called from the client";
    assert_eq!(talk.heard(None), [refused]);
}

#[test]
fn a_scripts_callbacks_change_what_is_shown_and_say_who_hears() {
    let mut talk = Talk::new(&["Ada", "Bea"]);
    talk.run(
        None,
        "all.ShouldDeliverCallback = function(message, source)
            return if message.Text == 'secret' and source.Name == 'Bea' then nil else 0
        end",
    );
    talk.run(
        Some(1),
        "chat.OnIncomingMessage = function(message)
            local made = Instance.new('TextChatMessageProperties')
            made.PrefixText = 'someone:'
            return made
        end
        all.OnIncomingMessage = function(message)
            local made = Instance.new('TextChatMessageProperties')
            made.Text = message.PrefixText .. message.Text:upper()
            return made
        end
        chat.OnChatWindowAdded = function(message)
            local made = chat.ChatWindowConfiguration:DeriveNewMessageProperties()
            print('>', made.TextSize == chat.ChatWindowConfiguration.TextSize)
            made.TextSize = 30
            return made
        end
        chat.OnBubbleAdded = function(message, over)
            print('> bubble', message.Text, over)
        end
        print('>', pcall(function() return chat.OnIncomingMessage end))
        print('>', pcall(function() chat.OnIncomingMessage = 3 end))",
    );
    talk.run(Some(0), "all:SendAsync('secret') all:SendAsync('hello')");
    assert_eq!(talk.window(1), ["someone: someone:HELLO"]);
    assert_eq!(
        talk.heard(Some(1)),
        [
            "> false test:22: OnIncomingMessage is a callback member of TextChatService; you can only set the callback value, get is not available",
            "> false test:23: Unable to assign callback OnIncomingMessage. function expected, got number",
            "> true",
            "> bubble someone:HELLO nil",
        ]
    );
    // A function taken away says nothing any more.
    talk.run(
        Some(1),
        "chat.OnIncomingMessage = nil all.OnIncomingMessage = nil chat.OnChatWindowAdded = nil",
    );
    talk.run(Some(0), "all:SendAsync('again')");
    assert_eq!(talk.window(1).last().unwrap(), "Ada: again");
}

#[test]
fn a_script_shows_words_of_the_systems_and_bubbles() {
    let mut talk = Talk::new(&["Ada", "Bea"]);
    let hears = "chat.BubbleDisplayed:Connect(function(over, message)
            print('> bubble', over, message.Text)
        end)
        game:GetService('Chat').Chatted:Connect(function(over, says, color)
            print('> chatted', over, says, color.Name)
        end)";
    talk.run(Some(0), hears);
    talk.run(Some(1), hears);
    talk.run(
        Some(0),
        "local made = all:DisplaySystemMessage('a <b>bold</b> word', 'about')
        print('>', made.Status.Name, made.TextSource, made.Metadata)
        chat:DisplayBubble(workspace.Ada, 'mine')
        game.StarterGui:SetCore('ChatMakeSystemMessage', {
            Text = 'a < b', Color = Color3.new(1, 0, 0), Font = Enum.Font.Arcade, TextSize = 20,
        })",
    );
    assert_eq!(talk.window(0), ["a bold word", "a &lt; b"]);
    assert_eq!(talk.bubbles(0), ["mine"]);
    assert_eq!(talk.window(1), Vec::<String>::new());
    talk.run(
        None,
        "game:GetService('Chat'):Chat(workspace.Bea, 'to all', 'Red')",
    );
    assert_eq!(
        talk.heard(Some(1)),
        ["> chatted Bea to all Red", "> bubble Bea to all"]
    );
    let first = ["> Success nil about", "> bubble Ada mine"];
    assert_eq!(talk.heard(Some(0))[..2], first);
}

#[test]
fn a_script_of_the_server_seats_players_and_asks_who_may_speak() {
    let mut talk = Talk::new(&["Ada", "Bea"]);
    talk.run(
        None,
        "local ada, bea = game.Players.Ada, game.Players.Bea
        local own = Instance.new('TextChannel')
        own.Name = 'Own'
        own.Parent = chat
        print('>', own:AddUserAsync(ada.UserId))
        print('>', own:AddUserAsync(ada.UserId))
        print('>', own:AddUserAsync(1))
        local direct = Instance.new('TextChannel')
        direct.Parent = chat
        direct:SetDirectChatRequester(bea)
        print('>', direct.DirectChatRequester, direct:FindFirstChildOfClass('TextSource'))
        print('>', chat:CanUserChatAsync(ada.UserId), chat:CanUsersChatAsync(ada.UserId, bea.UserId))
        print('>', pcall(chat.CanUserChatAsync, chat, 1))
        local may = chat:CanUsersDirectChatAsync(ada.UserId, {bea.UserId, 1})
        print('>', #may, may[1] == bea.UserId)
        local groups = chat:GetChatGroupsAsync({ada, bea})
        print('>', #groups, groups[1][1] == groups[2][1])
        chat.TextChatCommands.RBXHelpCommand.Triggered:Connect(function(source, text)
            print('> command', source, text)
        end)
        local older = game:GetService('Chat')
        print('>', older:FilterStringAsync('hello', ada, bea), older:CanUserChatAsync(ada.UserId))
        older:RegisterChatCallback(Enum.ChatCallbackType.OnServerReceivingMessage, function(a, b)
            return b, a
        end)
        print('>', older:InvokeChatCallback(Enum.ChatCallbackType.OnServerReceivingMessage, 1, 2))",
    );
    talk.run(
        Some(0),
        "print('>', chat:CanUserChatAsync(game.Players.LocalPlayer.UserId))
        print('>', pcall(chat.CanUserChatAsync, chat, game.Players.Bea.UserId))
        all:SendAsync('/help')",
    );
    talk.frames(10);
    assert_eq!(
        talk.heard(None),
        [
            "> Ada true",
            "> Ada false",
            "> nil false",
            "> Bea Bea",
            "> true true",
            "> false The user 1 is not in this server",
            "> 1 true",
            "> 2 true",
            "> hello true",
            "> 2 1",
            "> command Ada /help",
        ]
    );
    assert_eq!(
        talk.heard(Some(0)),
        [
            "> true",
            "> false CanUserChatAsync can only be called for the local player on the client"
        ]
    );
}

#[test]
fn a_script_turns_the_chat_off_and_opens_and_closes_it() {
    let mut talk = Talk::new(&["Ada"]);
    let shows = |talk: &Talk| {
        talk.read(0, "Chat", |model, id| model.read(id).flag("Enabled", false))
            && talk.read(0, "Chat.Window", |model, id| {
                model.read(id).flag("Visible", false)
            })
    };
    assert!(shows(&talk));
    let gui = "local gui = game:GetService('StarterGui')";
    talk.run(Some(0), &format!("{gui} print('>', gui:GetCore('ChatActive')) gui:SetCore('ChatActive', false) print('>', gui:GetCore('ChatActive'))"));
    assert!(!shows(&talk));
    talk.press(0, Key::Slash);
    talk.run(
        Some(0),
        &format!("{gui} print('>', gui:GetCore('ChatActive'))"),
    );
    assert!(shows(&talk));
    talk.run(
        Some(0),
        &format!("{gui} gui:SetCoreGuiEnabled(Enum.CoreGuiType.All, false)"),
    );
    assert!(!shows(&talk));
    talk.run(
        Some(0),
        &format!("{gui} gui:SetCoreGuiEnabled(Enum.CoreGuiType.Chat, true)"),
    );
    assert!(shows(&talk));
    assert_eq!(talk.heard(Some(0)), ["> true", "> false", "> true"]);
}

#[test]
fn the_games_filter_is_asked_of_what_is_said() {
    let mut talk = Talk::new(&["Ada", "Bea"]);
    talk.0
        .server
        .runtime()
        .set_outside(placewright_script::Outside {
            filter: Some(Box::new(placewright_roles::WordFilter::new("rude"))),
            ..Default::default()
        });
    talk.run(Some(0), "all:SendAsync('a rude word')");
    assert_eq!(talk.window(1), ["Ada: a #### word"]);
}

#[test]
fn bubbles_of_the_older_chat_are_as_its_service_says() {
    let mut place = place();
    let service = place.create_service("TextChatService").unwrap();
    let older = Value::enum_item("ChatVersion", 0);
    place.set_unchecked(service, "ChatVersion", older).unwrap();
    place.create_service("Chat").unwrap();
    let mut talk = Talk::over(place, &["Ada"]);
    talk.run(Some(0), "chat:DisplayBubble(workspace.Ada, 'no')");
    assert!(talk.bubbles(0).is_empty());
    talk.run(
        Some(0),
        "local older = game:GetService('Chat')
        older.BubbleChatEnabled = true
        older:SetBubbleChatSettings({
            TextSize = 30, Transparency = 0.5, CornerRadius = UDim.new(0, 3), Padding = 7,
        })
        local config = chat.BubbleChatConfiguration
        print('>', config.TextSize, config.BackgroundTransparency, config.UICorner.CornerRadius,
            config.UIPadding.PaddingLeft)
        chat:DisplayBubble(workspace.Ada, 'yes')",
    );
    assert_eq!(talk.bubbles(0), ["yes"]);
    assert_eq!(talk.heard(Some(0)), ["> 30 0.5 0, 3 0, 7"]);
}

/// What the animations on a client's own character are, as they start.
const TELL_EMOTES: &str = "local humanoid = game.Players.LocalPlayer.Character.Humanoid
    humanoid.AnimationPlayed:Connect(function(track)
        print('>', (string.gsub(track.Animation.AnimationId, '^.*animations/', '')))
    end)";

/// Says something in a client's chat, and gives what the window says to it with the
/// metadata of that.
fn emote(talk: &mut Talk, said: &str) -> Vec<String> {
    let before = talk.heard(Some(0)).len();
    talk.run(
        Some(0),
        &format!(
            "local heard = chat.MessageReceived:Connect(function(message)
                print('>', message.Metadata)
            end)
            task.spawn(function() all:SendAsync('{said}') end)
            task.wait(0.1)
            heard:Disconnect()"
        ),
    );
    talk.heard(Some(0)).split_off(before)
}

const WEAR_EMOTES: &str = "local worn = Instance.new('HumanoidDescription')
    worn:AddEmote('Bow', 77)
    worn:AddEmote('wave', 78)
    game.Players.Ada.Character.Humanoid:ApplyDescription(worn)";

#[test]
fn an_emote_is_played_by_its_name() {
    let mut talk = Talk::new(&["Ada"]);
    talk.run(None, WEAR_EMOTES);
    talk.frames(40);
    talk.run(Some(0), TELL_EMOTES);
    let error = |of: &str| vec![format!("> Roblox.Emote.Error.{of}")];
    // Those every character has, before those of its description.
    assert_eq!(emote(&mut talk, "/e dance"), ["> dance"]);
    assert_eq!(emote(&mut talk, "/emote WAVE"), ["> wave"]);
    // The place has no such animation, so it is over at once.
    let bow = ["> rbxassetid://77", "> idle"];
    assert_eq!(emote(&mut talk, "/e bow"), bow);
    assert_eq!(talk.window(0), [""; 0]);
    for said in ["/e dance1", "/e idle", "/e wave hi", "/e  point"] {
        assert_eq!(emote(&mut talk, said), error("NotOwnedGeneric"), "{said}");
    }
    assert_eq!(talk.window(0)[0], "You have no emote of that name.");
    assert_eq!(emote(&mut talk, "/e"), error("DoesNotExist"));

    // It does something else just now: of the usual ones nothing is said.
    talk.0.push_input(0, InputEvent::KeyDown(Key::W));
    talk.frames(20);
    assert_eq!(emote(&mut talk, "/e dance"), [""; 0]);
    assert_eq!(emote(&mut talk, "/e bow"), error("AnimationPlaying"));
    talk.0.push_input(0, InputEvent::KeyUp(Key::W));
    talk.frames(20);

    talk.run(
        Some(0),
        "game.Players.LocalPlayer.Character.Animate.PlayEmote:Destroy()",
    );
    assert_eq!(emote(&mut talk, "/e dance"), error("NotSupported"));
}

#[test]
fn a_character_of_six_parts_has_emotes_of_its_own() {
    let mut talk = Talk::over(super::animate_script::of_six_parts(), &["Ada"]);
    talk.frames(40);
    talk.run(Some(0), TELL_EMOTES);
    assert_eq!(emote(&mut talk, "/e dance2"), ["> classic/dance2"]);
    assert_eq!(emote(&mut talk, "/e dance1"), ["> classic/dance"]);
    assert_eq!(emote(&mut talk, "/e cheer"), ["> classic/cheer"]);
    let any = emote(&mut talk, "/e dance");
    assert!(any[0].starts_with("> classic/dance"), "{any:?}");
    assert_eq!(
        emote(&mut talk, "/e bow"),
        ["> Roblox.Emote.Error.SwitchToR15"]
    );
}

#[test]
fn a_script_plays_an_emote_of_the_description_on_its_own_client() {
    let mut talk = Talk::new(&["Ada"]);
    talk.run(None, WEAR_EMOTES);
    talk.frames(40);
    let ask = "local humanoid = game.Players.Ada.Character.Humanoid
        for _, name in { 'Bow', 'bow', 'dance' } do
            print('>', pcall(humanoid.PlayEmoteAsync, humanoid, name))
        end";
    talk.run(Some(0), &format!("{TELL_EMOTES} {ask}"));
    assert_eq!(
        talk.heard(Some(0))[..4],
        [
            "> rbxassetid://77",
            "> true true",
            "> false No emote exists with name bow",
            "> false No emote exists with name dance",
        ]
    );
    talk.run(None, ask);
    assert_eq!(
        talk.heard(None),
        ["> false You can only play emotes on the client"; 3]
    );
    talk.0.push_input(0, InputEvent::KeyDown(Key::W));
    talk.frames(20);
    talk.run(
        Some(0),
        "print('>', game.Players.Ada.Character.Humanoid:PlayEmoteAsync('Bow'))",
    );
    assert_eq!(talk.heard(Some(0)).last().unwrap(), "> false");
}

/// A game's own script that plays emotes has the last word, and may take its time.
#[test]
fn a_games_own_play_emote_is_asked() {
    let mut talk = Talk::new(&["Ada"]);
    talk.run(None, WEAR_EMOTES);
    talk.run(
        Some(0),
        "game.Players.Ada.Character.Animate.PlayEmote.OnInvoke = function(emote)
            task.wait(0.05)
            print('>', emote)
            return emote ~= 'dance'
        end",
    );
    assert_eq!(emote(&mut talk, "/e wave"), ["> wave"]);
    talk.run(
        Some(0),
        "print('>', game.Players.Ada.Character.Humanoid:PlayEmoteAsync('Bow'))",
    );
    talk.frames(10);
    assert_eq!(talk.heard(Some(0))[1..], ["> Bow", "> true"]);
}

#[test]
fn an_attribute_kept_apart_reaches_the_other_side() {
    let mut talk = Talk::new(&["Ada"]);
    talk.run(
        None,
        "workspace.Baseplate:SetAttribute('Fade', TweenInfo.new(2))",
    );
    talk.run(
        Some(0),
        "local base = workspace.Baseplate
        print('>', base:GetAttribute('Fade').Time)
        base:GetAttributeChangedSignal('Fade'):Connect(function()
            print('>', base:GetAttribute('Fade').Time)
        end)",
    );
    talk.run(
        None,
        "workspace.Baseplate:SetAttribute('Fade', TweenInfo.new(3))",
    );
    assert_eq!(talk.heard(Some(0)), ["> 2", "> 3"]);
}
