//! What a client shows of the chat: the window with its tabs, the bar to type in, what
//! it suggests, the button in the top bar, and each `TextChannelWindow`. It is made of
//! real instances in the client's own `CoreGui`, and looks as Studio's does, by
//! observation.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use placewright_core::{DataModel, InstanceId, Signal, Value};
use placewright_gui::build::{colour, dress, face, pixels, place, put};
use placewright_gui::{Camera, INSET};

use crate::bubbles::Bubbles;
use crate::client::{hear, send, system, whispers_to};
use crate::commands::{is_for, DEFAULT};
use crate::pane::{text_in, Bar, BarLook, Did, Doings, Look, Pane, EDGE};
use crate::server::is_of_team;
use crate::tree::{
    self, channel, channels, commands, config, is, local_player, players, shown_name, source, text,
    user_of, GENERAL, SYSTEM, WHISPER,
};
use crate::{Event, Model, Room, Switches, LONGEST};

/// Seconds without a new message or the player's attention until the ground of the
/// window goes, and until its words do, and how long either takes.
const GROUND_STAYS: f32 = 3.5;
const WORDS_STAY: f32 = 30.0;
const FADES: f32 = 0.3;

/// The space between the window and the edges of the screen, in pixels.
const APART: f32 = 8.0;
const TABS: f32 = 36.0;
/// The button in the top bar.
const BUTTON: f32 = 44.0;
/// The most suggestions shown.
const MOST_SUGGESTED: usize = 6;
/// A touch screen no larger than this across its short side begins with the chat closed.
const SMALL: f32 = 500.0;

/// The numbers of the `KeyCode` items for `/` and for backspace.
const SLASH: u32 = 47;
const BACKSPACE: u32 = 8;

/// What the client says of itself as it shows a frame.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// The size of the window it draws in, in the interface's pixels.
    pub size: [f32; 2],
    pub camera: Option<Camera>,
    /// The text box the player types in.
    pub focused: Option<InstanceId>,
    /// Whether the player uses fingers.
    pub touch: bool,
    /// How much of the top bar is taken from its left, before the chat's own button.
    pub taken: f32,
    /// Whether there is a top bar.
    pub bar: bool,
}

/// What the client is to do after it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Asks {
    /// The text box to have the player type in.
    pub focus: Option<InstanceId>,
    /// How much of the top bar the chat's button takes.
    pub takes: f32,
}

#[derive(Default)]
struct Heard {
    mouse: Option<[f32; 2]>,
    keys: Vec<(u32, bool)>,
}

/// A tab: the channels in it, by the first, and what it says.
#[derive(Clone, Debug, PartialEq)]
struct Tab {
    channel: InstanceId,
    says: String,
}

/// The default window and what belongs to it.
struct Window {
    top: InstanceId,
    ground: InstanceId,
    pane: Pane,
    bar: Bar,
    strip: InstanceId,
    tabs: Vec<(Tab, InstanceId)>,
    suggests: InstanceId,
    rows: Vec<(InstanceId, String)>,
    button: InstanceId,
    dot: InstanceId,
}

/// A `TextChannelWindow` of the place's.
struct Own {
    of: InstanceId,
    pane: Pane,
    bar: Bar,
    target: Option<InstanceId>,
}

/// The chat of one client. Its host gives it a [`frame`](Self::frame) once a frame, after
/// scripts had the frame's input and before the interface is drawn.
#[derive(Default)]
pub struct Chat {
    heard: Rc<RefCell<Heard>>,
    listens: bool,
    doings: Doings,
    window: Option<Window>,
    own: Vec<Own>,
    bubbles: Bubbles,
    mouse: [f32; 2],
    /// Seconds since something was new or minded.
    quiet: f32,
    unread: bool,
    /// The channel the player chose to speak in, if not the usual one.
    target: Option<InstanceId>,
    /// The player who is to be whispered to, once the server made the channel.
    whisper: Option<i64>,
    tab: Option<InstanceId>,
    /// The place's own text box that sends, once it is listened to.
    boxes: Vec<InstanceId>,
    /// What was in the bar in the last frame.
    typed: String,
    welcomed: bool,
    team: Option<String>,
}

fn item(name: &str, value: u32) -> Value {
    Value::enum_item(name, value)
}

fn listen(model: &Model, heard: &Rc<RefCell<Heard>>) -> bool {
    let mut tree = model.borrow_mut();
    let Ok(service) = tree.create_service("UserInputService") else {
        return false;
    };
    for signal in ["InputBegan", "InputChanged"] {
        let heard = Rc::clone(heard);
        let of: Weak<RefCell<DataModel>> = Rc::downgrade(model);
        let hear = move |args: &[Value]| {
            let [Value::Instance(Some(object)), Value::Bool(taken)] = args else {
                return;
            };
            let Some(tree) = of.upgrade() else {
                return;
            };
            let Ok(tree) = tree.try_borrow() else {
                return;
            };
            let read = tree.read(*object);
            match read.item_name("UserInputType").as_deref() {
                Some("Keyboard") if signal == "InputBegan" => {
                    let key = (read.item("KeyCode", 0), *taken);
                    heard.borrow_mut().keys.push(key);
                }
                Some("MouseMovement" | "Touch") => {
                    let at = read.vector("Position").unwrap_or_default();
                    heard.borrow_mut().mouse = Some([at[0], at[1]]);
                }
                _ => {}
            }
        };
        let _ = tree.connect(service, Signal::named(signal), Rc::new(hear));
    }
    true
}

fn inside(model: &DataModel, id: InstanceId, at: [f32; 2]) -> bool {
    let read = model.read(id);
    let (Some(from), Some(size)) = (read.pair("AbsolutePosition"), read.pair("AbsoluteSize"))
    else {
        return false;
    };
    [0, 1]
        .into_iter()
        .all(|i| at[i] >= from[i] && at[i] < from[i] + size[i])
}

/// Tells a configuration where what it is for is.
fn tell_place(model: &mut DataModel, config: Option<InstanceId>, of: InstanceId) {
    let Some(config) = config else {
        return;
    };
    for name in ["AbsolutePosition", "AbsoluteSize"] {
        let now = model.read(of).pair(name).unwrap_or_default();
        if model.read(config).pair(name) != Some(now) {
            let _ = model.set_unchecked(config, name, Value::Vector2(now));
        }
    }
}

fn round(model: &mut DataModel, of: InstanceId, radius: f32) {
    let corner = [("CornerRadius", pixels(radius))];
    put(model, Some(of), "UICorner", "Corner", &corner);
}

/// The tab a channel is in: the system's is that of everyone.
fn tab_of(model: &DataModel, of: InstanceId) -> InstanceId {
    let own = model.name(of).unwrap_or_default();
    let is_default = model.read(of).flag("IsDefaultTextChannel", false);
    if &*own == SYSTEM && is_default {
        return channel(model, GENERAL).unwrap_or(of);
    }
    of
}

fn title(model: &DataModel, of: InstanceId) -> String {
    let own = model.name(of).unwrap_or_default();
    if !model.read(of).flag("IsDefaultTextChannel", false) {
        return own.to_string();
    }
    match &*own {
        GENERAL | SYSTEM => "General".to_owned(),
        own if is_of_team(own) => "Team".to_owned(),
        own if own.starts_with(WHISPER) => {
            let other = whispers_to(model, of);
            other.map_or(String::new(), |other| shown_name(model, other))
        }
        own => own.to_owned(),
    }
}

impl Window {
    fn make(model: &mut DataModel, doings: &Doings) -> Option<Window> {
        let core = model.create_service("CoreGui").ok()?;
        let line = ("BorderSizePixel", Value::Int(0));
        let hidden = ("Visible", Value::Bool(false));
        let layer = |order: i64, insets: u32| {
            [
                ("ResetOnSpawn", Value::Bool(false)),
                ("DisplayOrder", Value::Int(order)),
                ("ScreenInsets", item("ScreenInsets", insets)),
                ("ZIndexBehavior", item("ZIndexBehavior", 1)),
            ]
        };
        let top = put(model, Some(core), "ScreenGui", "Chat", &layer(0, 2))?;
        let active = ("Active", Value::Bool(true));
        let ground = [line.clone(), active.clone()];
        let ground = put(model, Some(top), "Frame", "Window", &ground)?;
        round(model, ground, 8.0);
        let pane = Pane::make(model, ground)?;
        let strip = [
            line.clone(),
            hidden.clone(),
            ("Size", place([1.0, 0.0], [0.0, TABS])),
        ];
        let strip = put(model, Some(ground), "Frame", "Tabs", &strip)?;
        round(model, strip, 8.0);
        let row = [
            ("FillDirection", item("FillDirection", 0)),
            ("SortOrder", item("SortOrder", 2)),
            ("Padding", pixels(4.0)),
        ];
        put(model, Some(strip), "UIListLayout", "Row", &row)?;
        let bar = Bar::make(model, top, doings)?;
        round(model, bar.frame, 8.0);
        let suggests = [
            line.clone(),
            hidden.clone(),
            active,
            ("ZIndex", Value::Int(3)),
            ("BackgroundColor3", colour([25, 27, 29])),
            ("BackgroundTransparency", Value::Number(0.1)),
        ];
        let suggests = put(model, Some(top), "Frame", "Suggestions", &suggests)?;
        round(model, suggests, 8.0);
        put(model, Some(suggests), "UIListLayout", "Column", &[])?;

        // The button: a bubble with three dots in it.
        let whole = put(model, Some(core), "ScreenGui", "ChatButton", &layer(0, 0))?;
        let button = [
            line.clone(),
            hidden,
            ("Size", place([0.0; 2], [BUTTON; 2])),
            ("Text", Value::string("")),
            ("BackgroundColor3", colour([18, 18, 21])),
            ("BackgroundTransparency", Value::Number(0.08)),
            ("Selectable", Value::Bool(false)),
        ];
        let button = put(model, Some(whole), "TextButton", "Button", &button)?;
        round(model, button, BUTTON / 2.0);
        let white = ("BackgroundColor3", colour([247, 247, 248]));
        let middle = ("AnchorPoint", Value::Vector2([0.5; 2]));
        let tail = [
            line.clone(),
            white.clone(),
            middle.clone(),
            ("Size", place([0.0; 2], [7.0; 2])),
            ("Position", place([0.5; 2], [-4.0, 7.0])),
            ("Rotation", Value::Number(45.0)),
        ];
        put(model, Some(button), "Frame", "Tail", &tail)?;
        let mark = [
            line.clone(),
            white,
            middle.clone(),
            ("Size", place([0.0; 2], [22.0, 16.0])),
            ("Position", place([0.5; 2], [0.0, -1.0])),
        ];
        let mark = put(model, Some(button), "Frame", "Mark", &mark)?;
        round(model, mark, 5.0);
        for at in [-5.0, 0.0, 5.0] {
            let dot = [
                line.clone(),
                middle.clone(),
                ("BackgroundColor3", colour([18, 18, 21])),
                ("Size", place([0.0; 2], [3.0; 2])),
                ("Position", place([0.5; 2], [at, 0.0])),
            ];
            put(model, Some(mark), "Frame", "Dot", &dot)?;
        }
        let dot = [
            line,
            ("Visible", Value::Bool(false)),
            ("BackgroundColor3", colour([255, 80, 80])),
            ("Size", place([0.0; 2], [10.0; 2])),
            ("Position", place([1.0, 0.0], [-12.0, 2.0])),
        ];
        let dot = put(model, Some(button), "Frame", "Unread", &dot)?;
        round(model, dot, 5.0);
        doings.of_button(model, button);
        Some(Window {
            top,
            ground,
            pane,
            bar,
            strip,
            tabs: Vec::new(),
            suggests,
            rows: Vec::new(),
            button,
            dot,
        })
    }
}

/// What the player may mean by what is typed: what it stands for, and what it says of it.
fn suggestions(model: &DataModel, typed: &str, target: Option<InstanceId>) -> Vec<[String; 2]> {
    let mut found = Vec::new();
    if !typed.starts_with('/') {
        return found;
    }
    let small = typed.to_lowercase();
    if let Some((command, name)) = small.split_once(' ') {
        // A command that takes a player.
        let takes = ["/whisper", "/w", "/mute", "/m", "/unmute", "/um"].contains(&command);
        let own = local_player(model);
        for player in players(model).into_iter().filter(|_| takes) {
            let shown = shown_name(model, player);
            let is = Some(player) != own && shown.to_lowercase().starts_with(name);
            if is && shown.to_lowercase() != name {
                found.push([format!("{command} {shown}"), String::new()]);
            }
        }
    } else {
        for command in commands(model) {
            let read = model.read(command);
            let here = target.is_none_or(|target| is_for(model, command, target));
            if !read.flag("Enabled", true) || !read.flag("AutocompleteVisible", true) || !here {
                continue;
            }
            let alias = text(model, command, "PrimaryAlias");
            if alias.to_lowercase().starts_with(&*small) && alias.to_lowercase() != small {
                let name = model.name(command).unwrap_or_default();
                let does = DEFAULT.iter().find(|(own, ..)| *own == &*name);
                found.push([alias, does.map_or("", |does| does.3).to_owned()]);
            }
        }
    }
    found.truncate(MOST_SUGGESTED);
    found
}

/// How much of something is left so long after the last sign of life.
fn left(quiet: f32, stays: f32) -> f32 {
    1.0 - ((quiet - stays) / FADES).clamp(0.0, 1.0)
}

/// Whether the window is open before a script or the player says: it is, but for on a small
/// touch screen.
pub fn starts_open(touch: bool, size: [f32; 2]) -> bool {
    !touch || size[0].min(size[1]) > SMALL
}

impl Chat {
    /// The channel the player speaks in: the one chosen, or else the configuration's, or
    /// that of everyone.
    fn speaks_in(&self, model: &DataModel) -> Option<InstanceId> {
        let config = config(model, "ChatInputBarConfiguration");
        let set = config.and_then(|c| {
            model
                .read(c)
                .instance_of("TargetTextChannel", "TextChannel")
        });
        self.target.or(set).or_else(|| channel(model, GENERAL))
    }

    /// One frame: takes in what the server said and what the player did, and shows it.
    /// Nothing may be borrowed: the place's functions are called.
    pub fn frame(&mut self, model: &Model, seen: &Seen, passed: f64) -> Asks {
        let mut asks = Asks::default();
        if tree::service(&model.borrow()).is_none() {
            return asks;
        }
        if Switches::of(&model.borrow()).left_out.get() {
            hear(model);
            Room::of(&model.borrow()).events.take();
            return asks;
        }
        if !self.listens {
            self.listens = listen(model, &self.heard);
        }
        hear(model);
        self.greet(model);
        self.quiet += passed as f32;
        let heard = self.heard.take();
        if let Some(at) = heard.mouse {
            self.mouse = at;
        }
        if self.window.is_none() {
            self.window = Window::make(&mut model.borrow_mut(), &self.doings);
        }
        self.heed(model, seen, &heard.keys, &mut asks);
        let room = Room::of(&model.borrow());
        let events = room.events.take();
        self.take(model, events, seen);
        self.own_windows(&mut model.borrow_mut());
        self.bubbles
            .frame(&mut model.borrow_mut(), seen.camera, passed as f32);
        self.show(&mut model.borrow_mut(), seen, &mut asks);
        asks
    }

    /// Tells the player of the commands as it comes in, and of the team it comes to.
    fn greet(&mut self, model: &Model) {
        let team = {
            let model = model.borrow();
            let Some(player) = local_player(&model) else {
                return;
            };
            let user = user_of(&model, player);
            let there = channel(&model, SYSTEM);
            if there
                .and_then(|there| source(&model, there, user))
                .is_none()
            {
                return;
            }
            let team = model.read(player).instance_of("Team", "Team");
            team.map(|team| model.name(team).unwrap_or_default().to_string())
        };
        if !self.welcomed {
            self.welcomed = true;
            let has = {
                let model = model.borrow();
                let mut all = commands(&model).into_iter();
                all.any(|command| {
                    let is = model
                        .name(command)
                        .is_ok_and(|name| &*name == "RBXHelpCommand");
                    is && model.read(command).flag("Enabled", true)
                })
            };
            if has {
                system(model, "Type /help to see what else the chat can do.", "");
            }
        }
        if team != self.team {
            self.team = team;
            // It spoke to the team it left.
            self.target = None;
            if let Some(team) = &self.team {
                let says = format!("You are now on the team {}.", tree::plain(team));
                system(model, &says, "Roblox.Team.Success.NowInTeam");
            }
        }
    }

    fn is_open(&self, model: &DataModel, seen: &Seen) -> bool {
        let set = Switches::of(model).active.get();
        set.unwrap_or_else(|| starts_open(seen.touch, seen.size))
    }

    /// Does what the player's keys and presses are for.
    fn heed(&mut self, model: &Model, seen: &Seen, keys: &[(u32, bool)], asks: &mut Asks) {
        let doings = self.doings.take();
        let Some(window) = &self.window else {
            return;
        };
        let (config, own, open, code) = {
            let model = model.borrow();
            let config = config(&model, "ChatInputBarConfiguration");
            let read = config.map(|config| model.read(config));
            let own = read.and_then(|read| read.instance_of("TextBox", "TextBox"));
            let code = read.map_or(SLASH, |read| read.item("KeyboardKeyCode", SLASH));
            (config, own, self.is_open(&model, seen), code)
        };
        let entry = own.unwrap_or(window.bar.entry);
        let on = config.is_some_and(|config| model.borrow().read(config).flag("Enabled", true));
        let chat_on = !Switches::of(&model.borrow()).off.get() && on;
        let opens = |(key, taken): &(u32, bool)| !taken && (*key == SLASH || *key == code);
        if chat_on && seen.focused.is_none() && keys.iter().any(opens) {
            Switches::of(&model.borrow()).active.set(Some(true));
            asks.focus = Some(entry);
            self.quiet = 0.0;
        }
        if seen.focused == Some(entry) {
            self.quiet = 0.0;
            let back = keys.iter().any(|(key, _)| *key == BACKSPACE);
            if back && self.typed.is_empty() {
                self.target = None;
            }
        }
        if let Some(own) = own.filter(|own| !self.boxes.contains(own)) {
            self.doings.of_box(&mut model.borrow_mut(), own);
            self.boxes.push(own);
        }

        let mut says: Vec<(InstanceId, Option<InstanceId>)> = Vec::new();
        let target = self.speaks_in(&model.borrow());
        for (id, did) in doings {
            let left = did == Did::Left(true);
            if (id == entry && left) || (did == Did::Pressed && id == window.bar.send) {
                says.push((entry, target));
            } else if id == window.button && did == Did::Pressed {
                Switches::of(&model.borrow()).active.set(Some(!open));
                self.quiet = 0.0;
                self.unread = false;
            } else if id == window.bar.whom && did == Did::Pressed {
                self.target = None;
            } else if let Some((tab, _)) = window.tabs.iter().find(|(_, tab)| *tab == id) {
                self.tab = Some(tab.channel);
                self.target = Some(tab.channel);
            } else if let Some((_, fills)) = window.rows.iter().find(|(row, _)| *row == id) {
                let fills = Value::string(format!("{fills} "));
                let mut model = model.borrow_mut();
                let _ = model.set(window.bar.entry, "Text", fills);
                asks.focus = Some(window.bar.entry);
            } else if let Some(own) = self.own.iter().find(|own| {
                (own.bar.entry == id && left) || (own.bar.send == id && did == Did::Pressed)
            }) {
                says.push((own.bar.entry, own.target));
            }
        }
        for (entry, target) in says {
            let said = text_in(&model.borrow(), entry);
            let _ = model.borrow_mut().set(entry, "Text", Value::string(""));
            let said = said.trim();
            if let (false, Some(target)) = (said.is_empty(), target) {
                send(model, target, said, "");
            }
        }
    }

    /// Shows what came in.
    fn take(&mut self, model: &Model, events: Vec<Event>, seen: &Seen) {
        let mut model = model.borrow_mut();
        let look = Look::of(&model, config(&model, "ChatWindowConfiguration"));
        for event in events {
            match event {
                Event::Line(message) => {
                    self.quiet = 0.0;
                    self.unread |= !self.is_open(&model, seen);
                    let seen = 1.0;
                    if let Some(window) = &mut self.window {
                        window.pane.write(&mut model, message, &look, seen);
                    }
                    let of = model.read(message).instance("TextChannel");
                    for own in self.own.iter_mut().filter(|own| own.target == of) {
                        let look = own_look(&model, own.of);
                        own.pane.write(&mut model, message, &look, seen);
                    }
                }
                Event::Bubble {
                    message,
                    over,
                    again,
                } => {
                    self.bubbles.add(&mut model, message, over, again);
                }
                Event::Clear => {
                    if let Some(window) = &mut self.window {
                        window.pane.clear(&mut model);
                    }
                }
                Event::Target(target) => {
                    self.target = target;
                    self.whisper = None;
                }
                Event::Whisper(user) => self.whisper = Some(user),
            }
        }
        if let Some(user) = self.whisper {
            let with = |of: &InstanceId| {
                whispers_to(&model, *of).is_some_and(|other| user_of(&model, other) == user)
            };
            if let Some(there) = channels(&model).iter().find(|of| with(of)) {
                self.target = Some(*there);
                self.tab = Some(*there);
                self.whisper = None;
            }
        }
        // A channel the player is no longer in is spoken in no more.
        let user = local_player(&model).map(|player| user_of(&model, player));
        let still = |of: &InstanceId| {
            model.contains(*of) && user.is_some_and(|user| source(&model, *of, user).is_some())
        };
        self.target = self.target.filter(still);
    }

    /// Keeps the insides of the place's own windows.
    fn own_windows(&mut self, model: &mut DataModel) {
        let there: Vec<InstanceId> = model.instances_of("TextChannelWindow").collect();
        self.own.retain(|own| there.contains(&own.of));
        for of in there {
            if self.own.iter().any(|own| own.of == of) {
                continue;
            }
            // Only one that may be seen has any.
            let shown = local_player(model).is_some_and(|own| {
                let kept = model.is_descendant_of(of, own) == Ok(true);
                let world = model.service("Workspace");
                kept || world.is_some_and(|world| model.is_descendant_of(of, world) == Ok(true))
            });
            if !shown {
                continue;
            }
            let Some(pane) = Pane::make(model, of) else {
                continue;
            };
            if let Some(bar) = Bar::make(model, of, &self.doings) {
                self.own.push(Own {
                    of,
                    pane,
                    bar,
                    target: None,
                });
            }
        }
        for own in &mut self.own {
            let target = model.read(own.of).instance_of("Target", "TextChannel");
            if own.target != target {
                own.target = target;
                own.pane.clear(model);
            }
            let look = own_look(model, own.of);
            own.pane.dress(model, &look, 1.0);
            let how = BarLook {
                look,
                placeholder: colour([178; 3]),
                hint: Value::string("Type a message"),
            };
            let tall = own.bar.dress(model, &how, "", true, 1.0);
            let bar = [
                ("AnchorPoint", Value::Vector2([0.0, 1.0])),
                ("Position", place([0.0, 1.0], [0.0; 2])),
                ("Size", place([1.0, 0.0], [0.0, tall])),
                ("BackgroundColor3", colour([25, 27, 29])),
                ("BackgroundTransparency", Value::Number(0.2)),
                ("Visible", Value::Bool(target.is_some())),
            ];
            dress(model, own.bar.frame, &bar);
            let list = [("Size", place([1.0; 2], [0.0, -tall]))];
            dress(model, own.pane.list, &list);
            own.pane.follow(model);
        }
    }

    /// Lays the window out as the configurations say.
    fn show(&mut self, model: &mut DataModel, seen: &Seen, asks: &mut Asks) {
        let speaks = self.speaks_in(model);
        let open = self.is_open(model, seen);
        let Some(window) = &mut self.window else {
            return;
        };
        let older = tree::is_older(model) && {
            let chat = model.service("Chat");
            chat.is_some_and(|chat| !model.read(chat).flag("LoadDefaultChat", true))
        };
        let allowed = !older && !Switches::of(model).off.get();
        let [list, bar, tabs] = [
            "ChatWindowConfiguration",
            "ChatInputBarConfiguration",
            "ChannelTabsConfiguration",
        ]
        .map(|class| config(model, class));
        let on = |model: &DataModel, config: Option<InstanceId>| {
            config.is_some_and(|config| model.read(config).flag("Enabled", true))
        };
        let own_box = bar.and_then(|bar| model.read(bar).instance_of("TextBox", "TextBox"));
        let has_list = allowed && on(model, list);
        let has_bar = allowed && on(model, bar) && own_box.is_none();
        let has_tabs = has_list && on(model, tabs);

        // The button is there while there is something to open.
        let button = seen.bar && (has_list || has_bar);
        let at = if seen.taken > 0.0 { seen.taken } else { 12.0 };
        if button {
            asks.takes = at + BUTTON + 8.0 - seen.taken;
        }
        let shown = [
            ("Visible", Value::Bool(button)),
            ("Position", place([0.0; 2], [at, (INSET - BUTTON) / 2.0])),
        ];
        dress(model, window.button, &shown);
        if open {
            self.unread = false;
        }
        dress(
            model,
            window.dot,
            &[("Visible", Value::Bool(self.unread && !open))],
        );
        dress(model, window.top, &[("Enabled", Value::Bool(open))]);

        let writing = seen.focused == Some(window.bar.entry);
        let over = |id| inside(model, id, self.mouse);
        if open && (writing || over(window.ground) || over(window.bar.frame)) && !seen.touch {
            self.quiet = 0.0;
        }
        let ground = left(self.quiet, GROUND_STAYS);
        let words = left(self.quiet, WORDS_STAY);

        // Where it is.
        let read = |name: &str, otherwise: f32| {
            list.map_or(otherwise, |list| model.read(list).number(name, otherwise))
        };
        let scale = ["WidthScale", "HeightScale"].map(|name| read(name, 1.0).clamp(0.5, 2.0));
        let align = |name: &str| list.map_or(1, |list| model.read(list).item(name, 1));
        let [across, down] = [align("HorizontalAlignment"), align("VerticalAlignment")];
        let room = [seen.size[0], (seen.size[1] - INSET).max(0.0)];
        let wide = ((room[0] * 0.4).clamp(280.0, 475.0) * scale[0]).min(room[0] - APART * 2.0);
        let how = BarLook {
            look: Look::of(model, bar),
            placeholder: bar
                .and_then(|bar| model.get(bar, "PlaceholderColor3").ok())
                .unwrap_or_else(|| colour([178; 3])),
            hint: Value::string(if seen.touch {
                "Tap here to chat"
            } else {
                "To chat click here or press / key"
            }),
        };
        let whom = speaks.filter(|_| self.target.is_some()).map(|of| {
            let own = model.name(of).unwrap_or_default();
            let everyone = &*own == GENERAL || has_tabs;
            if everyone {
                String::new()
            } else if own.starts_with(WHISPER) {
                format!("[To {}]", title(model, of))
            } else {
                format!("[{}]", title(model, of))
            }
        });
        let whom = whom.unwrap_or_default();
        let bar_tall = window.bar.dress(model, &how, &whom, writing, words);
        let bar_room = if has_bar { bar_tall + 4.0 } else { 0.0 };
        let tall = ((room[1] * 0.3).clamp(130.0, 275.0) * scale[1])
            .min(room[1] - APART * 2.0 - bar_room)
            .max(0.0);
        let list_room = if has_list { tall } else { 0.0 };
        let gap = if has_list { 4.0 } else { 0.0 };
        let both = list_room + bar_room;
        let left_edge = match across {
            0 => (room[0] - wide) / 2.0,
            2 => room[0] - wide - APART,
            _ => APART,
        };
        let top_edge = match down {
            0 => (room[1] - both) / 2.0,
            2 => room[1] - both - APART,
            _ => 4.0,
        };
        let cover = |config: Option<InstanceId>, otherwise: f64, seen: f32| {
            let own = config.map_or(otherwise, |config| {
                model
                    .read(config)
                    .wide_number("BackgroundTransparency", otherwise)
            });
            Value::Number(1.0 - (1.0 - own) * f64::from(seen))
        };
        let fill = |config: Option<InstanceId>| {
            let own = config.and_then(|config| model.get(config, "BackgroundColor3").ok());
            own.unwrap_or_else(|| colour([25, 27, 29]))
        };
        let frame = [
            ("Visible", Value::Bool(has_list)),
            ("Position", place([0.0; 2], [left_edge, top_edge])),
            ("Size", place([0.0; 2], [wide, tall])),
            ("BackgroundColor3", fill(list)),
            ("BackgroundTransparency", cover(list, 0.3, ground)),
        ];
        let line = [
            ("Visible", Value::Bool(has_bar)),
            (
                "Position",
                place([0.0; 2], [left_edge, top_edge + list_room + gap]),
            ),
            ("Size", place([0.0; 2], [wide, bar_tall])),
            ("BackgroundColor3", fill(bar)),
            ("BackgroundTransparency", cover(bar, 0.2, ground.max(0.4))),
        ];
        let strip = [
            ("Visible", Value::Bool(has_tabs)),
            ("BackgroundColor3", fill(tabs)),
            ("BackgroundTransparency", cover(tabs, 0.0, ground)),
        ];
        dress(model, window.ground, &frame);
        dress(model, window.bar.frame, &line);
        dress(model, window.strip, &strip);
        let above = if has_tabs { TABS } else { 0.0 };
        let messages = [
            ("Position", place([0.0; 2], [0.0, above])),
            ("Size", place([1.0; 2], [0.0, -above])),
        ];
        dress(model, window.pane.list, &messages);

        // What it says.
        let look = Look::of(model, list);
        window.pane.dress(model, &look, words);
        let chosen = self
            .tab
            .filter(|tab| has_tabs && model.contains(*tab))
            .or_else(|| channel(model, GENERAL).filter(|_| has_tabs));
        let default_only =
            list.is_some_and(|list| model.read(list).item("TextChannelDisplayMode", 0) == 1);
        let kept: Vec<InstanceId> = channels(model)
            .into_iter()
            .filter(|of| chosen.is_none_or(|chosen| tab_of(model, *of) == chosen))
            .filter(|of| !default_only || model.read(*of).flag("IsDefaultTextChannel", false))
            .collect();
        let limited = chosen.is_some() || default_only;
        window.pane.only(model, &|of| {
            !limited || of.is_some_and(|of| kept.contains(&of))
        });
        window.pane.follow(model);
        if has_tabs {
            let strip = Tabs {
                config: tabs,
                chosen,
                hovered: window
                    .tabs
                    .iter()
                    .map(|(_, button)| *button)
                    .find(|button| inside(model, *button, self.mouse)),
            };
            strip.show(model, window, &self.doings);
        }

        // What it suggests.
        let typed = text_in(model, window.bar.entry);
        let completes = bar.is_some_and(|bar| model.read(bar).flag("AutocompleteEnabled", true));
        let found = if completes && has_bar && open && writing {
            suggestions(model, &typed, speaks)
        } else {
            Vec::new()
        };
        if typed.chars().count() > LONGEST {
            let cut: String = typed.chars().take(LONGEST).collect();
            let _ = model.set(window.bar.entry, "Text", Value::string(cut));
        }
        self.typed = typed;
        let under = top_edge + both + 4.0;
        let high = found.len() as f32 * ROW;
        let below = under + high <= room[1];
        let at = if below {
            under
        } else {
            (top_edge + list_room + gap - high - 4.0).max(0.0)
        };
        let box_of = [
            ("Visible", Value::Bool(!found.is_empty())),
            ("Position", place([0.0; 2], [left_edge, at])),
            ("Size", place([0.0; 2], [wide, high])),
        ];
        dress(model, window.suggests, &box_of);
        let same = window
            .rows
            .iter()
            .map(|(_, fills)| fills)
            .eq(found.iter().map(|[fills, _]| fills));
        if !same {
            for (row, _) in window.rows.drain(..) {
                let _ = model.destroy(row);
            }
            for [fills, does] in found {
                let row = suggestion(model, window.suggests, &fills, &does);
                if let Some(row) = row {
                    self.doings.of_button(model, row);
                    window.rows.push((row, fills));
                }
            }
        }

        // What scripts read of it.
        tell_place(model, list, window.ground);
        tell_place(model, bar, own_box.unwrap_or(window.bar.frame));
        tell_place(model, tabs, window.strip);
        if let Some(bar) = bar {
            let entry = own_box.unwrap_or(window.bar.entry);
            let now = seen.focused == Some(entry);
            if model.read(bar).flag("IsFocused", false) != now {
                let _ = model.set_unchecked(bar, "IsFocused", Value::Bool(now));
            }
        }
    }
}

/// How tall a suggestion is.
const ROW: f32 = 28.0;

fn suggestion(
    model: &mut DataModel,
    parent: InstanceId,
    fills: &str,
    does: &str,
) -> Option<InstanceId> {
    let says = match does {
        "" => tree::plain(fills),
        does => format!(
            "{} {}",
            tree::plain(fills),
            tree::tinted(does, [178, 178, 178])
        ),
    };
    let row = [
        ("Size", place([1.0, 0.0], [0.0, ROW])),
        ("BackgroundTransparency", Value::Number(1.0)),
        ("RichText", Value::Bool(true)),
        ("Text", Value::string(says)),
        ("TextXAlignment", item("TextXAlignment", 0)),
        ("TextColor3", colour([255; 3])),
        ("TextSize", Value::Int(14)),
        ("FontFace", face(500)),
        ("Selectable", Value::Bool(false)),
    ];
    let row = put(model, Some(parent), "TextButton", "Suggestion", &row)?;
    let edge = [("PaddingLeft", pixels(EDGE))];
    put(model, Some(row), "UIPadding", "Edge", &edge)?;
    Some(row)
}

/// The tabs of a frame.
struct Tabs {
    config: Option<InstanceId>,
    chosen: Option<InstanceId>,
    hovered: Option<InstanceId>,
}

impl Tabs {
    fn show(&self, model: &mut DataModel, window: &mut Window, doings: &Doings) {
        let user = local_player(model).map(|player| user_of(model, player));
        let mut now: Vec<Tab> = Vec::new();
        for of in channels(model) {
            // Those the player is in.
            let here = user.is_some_and(|user| source(model, of, user).is_some());
            let tab = tab_of(model, of);
            if here && !now.iter().any(|have| have.channel == tab) {
                now.push(Tab {
                    channel: tab,
                    says: title(model, tab),
                });
            }
        }
        if !now.iter().eq(window.tabs.iter().map(|(tab, _)| tab)) {
            for (_, button) in window.tabs.drain(..) {
                let _ = model.destroy(button);
            }
            for tab in now {
                let looks = [
                    ("Size", place([0.0, 1.0], [0.0; 2])),
                    ("AutomaticSize", item("AutomaticSize", 1)),
                    ("AutoButtonColor", Value::Bool(false)),
                    ("BorderSizePixel", Value::Int(0)),
                    ("Selectable", Value::Bool(false)),
                    ("Text", Value::string(&*tab.says)),
                ];
                let button = put(model, Some(window.strip), "TextButton", "Tab", &looks);
                let Some(button) = button else {
                    continue;
                };
                round(model, button, 8.0);
                let edge = [
                    ("PaddingLeft", pixels(12.0)),
                    ("PaddingRight", pixels(12.0)),
                ];
                put(model, Some(button), "UIPadding", "Edge", &edge);
                doings.of_button(model, button);
                window.tabs.push((tab, button));
            }
        }
        let look = Look::of(model, self.config);
        let color = |name: &str, otherwise: [u8; 3]| {
            let own = self.config.and_then(|config| model.get(config, name).ok());
            own.unwrap_or_else(|| colour(otherwise))
        };
        let hover = color("HoverBackgroundColor3", [125; 3]);
        let selected = color("SelectedTabTextColor3", [255; 3]);
        for (tab, button) in &window.tabs {
            let chosen = Some(tab.channel) == self.chosen;
            let over = Some(*button) == self.hovered;
            dress(model, *button, &look.properties(1.0));
            let mut looks = vec![
                ("BackgroundColor3", hover.clone()),
                (
                    "BackgroundTransparency",
                    Value::Number(if over { 0.5 } else { 1.0 }),
                ),
            ];
            if chosen {
                looks.push(("TextColor3", selected.clone()));
            }
            dress(model, *button, &looks);
        }
    }
}

/// How the words of a place's own window look.
fn own_look(model: &DataModel, of: InstanceId) -> Look {
    let mut look = Look::of(model, None);
    let read = model.read(of);
    if !read.flag("UseDefaultFont", true) {
        if let Ok(font @ Value::Font(_)) = model.get(of, "FontFace") {
            look.font = font;
        }
    }
    look
}

/// Whether an instance is one a chat may be shown over.
pub fn may_speak(model: &DataModel, over: InstanceId) -> bool {
    is(model, over, "BasePart") || is(model, over, "Model") || is(model, over, "Attachment")
}
