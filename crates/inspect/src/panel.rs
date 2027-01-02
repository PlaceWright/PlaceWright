//! A window's end of the inspector: what is shown, what is asked for it, and the input that
//! is its own. How it is drawn is in `draw`.

mod draw;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use egui::{Event, Pos2, Rect};
use placewright_client::Client;
use placewright_core::Value;
use placewright_native::clock::GameClock;
use placewright_player::tool::WindowTool;
use placewright_script::{InputEvent, Key, Runtime};

use crate::debug::{self, Debugger, Side as Scripts};
use crate::hub::{step_length, Link};
use crate::look::Look;
use crate::say::{
    About, Answer, Control, FromFile, Kind, Passed, Row, Side, State, ToHub, ToWindow, What, Which,
};
use crate::style::Style;

/// Opens and closes it.
const KEY: Key = Key::F8;

/// How often what is shown is read again, in seconds, and what was searched for, which is
/// looked for in the whole tree.
const READ_EVERY: f64 = 0.25;
const SEARCH_EVERY: f64 = 1.0;

/// The most remotes that are kept here.
const MOST_REMOTES: usize = 1000;

/// A notch of the wheel, in points.
const NOTCH: f32 = 48.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Whether it is open as the game starts.
    pub open: bool,
    /// Whether it is dark, whatever the system is.
    pub dark: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Tree,
    Remotes,
}

/// What is known of one side's tree.
#[derive(Default)]
struct Tree {
    open: HashSet<u64>,
    rows: Vec<Row>,
    more: bool,
}

/// The instance whose properties are shown, by where it was chosen.
#[derive(Clone, Debug)]
struct Selected {
    side: Side,
    own: u64,
    net: Option<u64>,
    /// Its class, where it is a service.
    service: Option<String>,
}

/// What an answer is for.
enum Awaited {
    Rows(Side, String),
    /// Of the instance that was selected for this many-th time.
    About(Side, u64),
    File(u64),
    Remotes(u64),
}

/// A line of the properties.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Heading(&'static str),
    Property {
        name: String,
        server: Option<String>,
        player: Option<String>,
        differs: bool,
    },
}

/// The instance as the two sides have it, once each has answered: none inside where a side
/// has none.
#[derive(Default)]
struct Both {
    server: Option<Option<About>>,
    player: Option<Option<About>>,
}

/// The inspector in the window of one player.
pub struct Inspector {
    link: Link,
    debugger: Option<Debugger>,
    /// The scripts of the client that is played, if they may be stopped.
    scripts: Option<Rc<Scripts>>,
    me: u32,
    /// Whether the window runs by a clock of its own, which follows the servers'.
    apart: bool,
    options: Options,
    open: bool,
    has_pointer: bool,
    /// Whether a button that went down over it is still down.
    held: bool,
    /// Whether its search is typed in.
    typing: bool,
    area: Rect,
    width: f32,
    /// How much of its height the tree has.
    split: f32,
    events: Vec<Event>,
    wheel: f32,

    state: State,
    /// How many of the servers' steps the window's clock has followed.
    steps: Option<u64>,
    /// The place the client is in, as of the last look.
    place: u64,

    tab: Tab,
    /// Which side's tree is shown, and which server and player are compared.
    shows_server: bool,
    server: Option<u64>,
    player: u32,
    trees: HashMap<Side, Tree>,
    search: String,
    search_remotes: String,
    selected: Option<Selected>,
    /// How many times an instance was selected.
    chosen: u64,
    both: Both,
    lines: Vec<Line>,
    only_different: bool,
    /// The file of what a client has for itself.
    file: Option<FromFile>,
    /// Whether the tree is to be opened down to the instance, and a row to be scrolled to.
    reveals: bool,
    scrolls_to: Option<u64>,
    remotes: Vec<Passed>,
    /// Whose they are.
    remotes_of: Option<u64>,

    asked: u64,
    awaited: HashMap<u64, Awaited>,
    rows_due: f64,
    about_due: f64,
    remotes_due: f64,
    /// Until when it says that something was copied.
    copied_until: f64,
}

impl Inspector {
    /// For the window of this player. `apart` is whether the servers are in another process.
    pub fn new(link: Link, player: u32, apart: bool, options: Options) -> Inspector {
        Inspector {
            link,
            debugger: None,
            scripts: None,
            me: player,
            apart,
            options,
            open: options.open,
            has_pointer: options.open,
            held: false,
            typing: false,
            area: Rect::NOTHING,
            width: 440.0,
            split: 0.5,
            events: Vec::new(),
            wheel: 0.0,
            state: State::default(),
            steps: None,
            place: 0,
            tab: Tab::default(),
            shows_server: true,
            server: None,
            player,
            trees: HashMap::new(),
            search: String::new(),
            search_remotes: String::new(),
            selected: None,
            chosen: 0,
            both: Both::default(),
            lines: Vec::new(),
            only_different: false,
            file: None,
            reveals: false,
            scrolls_to: None,
            remotes: Vec::new(),
            remotes_of: None,
            asked: 0,
            awaited: HashMap::new(),
            rows_due: 0.0,
            about_due: 0.0,
            remotes_due: 0.0,
            copied_until: 0.0,
        }
    }

    /// Has the client's scripts stop where a code editor says.
    pub fn debugging(mut self, debugger: Option<Debugger>) -> Inspector {
        self.debugger = debugger;
        self
    }

    fn toggle(&mut self) {
        self.open = !self.open;
        self.has_pointer = self.open;
        self.typing = false;
        self.held = false;
        self.area = Rect::NOTHING;
        self.events.clear();
        self.at_once();
    }

    /// Has all that is shown read again with the next frame.
    fn at_once(&mut self) {
        self.rows_due = 0.0;
        self.about_due = 0.0;
        self.remotes_due = 0.0;
    }

    fn control(&self, control: Control) {
        (self.link.send)(ToHub::Control(control));
    }

    /// The server whose tree is shown: the one that was picked, or else the one of the place
    /// that the player is in.
    fn server_side(&self) -> Option<Side> {
        let servers = &self.state.servers;
        let picked = servers.iter().find(|it| Some(it.number) == self.server);
        let mut newest = servers.iter().rev();
        let own = || newest.find(|it| it.place == self.place);
        let server = picked.or_else(own).or(servers.last())?;
        Some(Side::Server(server.number))
    }

    fn shown(&self) -> Option<Side> {
        match self.shows_server {
            true => self.server_side(),
            false => Some(Side::Player(self.player)),
        }
    }

    fn select(&mut self, side: Side, row: &Row) {
        self.choose(Selected {
            side,
            own: row.own,
            net: row.net,
            // What is at the top is a service.
            service: (row.depth == 0 && row.within.is_empty()).then(|| row.class.clone()),
        });
    }

    fn choose(&mut self, selected: Selected) {
        self.selected = Some(selected);
        self.chosen += 1;
        self.both = Both::default();
        self.file = None;
        self.lines.clear();
        self.about_due = 0.0;
    }

    /// Shows the tree of another side, opened down to what is selected.
    fn show_side(&mut self, server: bool) {
        self.shows_server = server;
        self.reveals = self.selected.is_some();
        self.at_once();
    }

    /// Asks a side, or answers for this window's own client at once.
    fn ask(&mut self, client: &Client, side: Side, what: What, awaited: Awaited) {
        if side == Side::Player(self.me) {
            let answer = answer_of(client, &what);
            return self.take_answer(awaited, answer);
        }
        self.asked += 1;
        self.awaited.insert(self.asked, awaited);
        (self.link.send)(ToHub::Ask {
            number: self.asked,
            side,
            what,
        });
    }

    /// Asks for what is shown, where it is due at `now` and what was asked before has come.
    fn read(&mut self, client: &Client, now: f64) {
        let waits = |all: &HashMap<u64, Awaited>, is: fn(&Awaited) -> bool| all.values().any(is);
        let rows_wait = waits(&self.awaited, |it| matches!(it, Awaited::Rows(..)));
        let due = self.tab == Tab::Tree && now >= self.rows_due && !rows_wait;
        if let Some(side) = self.shown().filter(|_| due) {
            let searches = !self.search.trim().is_empty();
            self.rows_due = now + if searches { SEARCH_EVERY } else { READ_EVERY };
            let open = self.trees.get(&side).map(|tree| tree.open.iter().copied());
            let what = What::Rows {
                open: open.into_iter().flatten().collect(),
                search: self.search.clone(),
            };
            let search = self.search.clone();
            self.ask(client, side, what, Awaited::Rows(side, search));
        }
        let about_waits = waits(&self.awaited, |it| matches!(it, Awaited::About(..)));
        if let Some(selected) = (self.selected.clone()).filter(|_| now >= self.about_due) {
            if !about_waits {
                self.about_due = now + READ_EVERY;
                let sides = [self.server_side(), Some(Side::Player(self.player))];
                for side in sides.into_iter().flatten() {
                    self.ask_about(client, side, &selected);
                }
            }
        }
        let remotes_wait = waits(&self.awaited, |it| matches!(it, Awaited::Remotes(..)));
        if let Some(Side::Server(number)) = self.server_side() {
            if self.remotes_of != Some(number) {
                self.remotes_of = Some(number);
                self.remotes.clear();
            }
            if now >= self.remotes_due && !remotes_wait {
                self.remotes_due = now + READ_EVERY;
                let after = self.remotes.last().map_or(0, |last| last.number);
                let what = What::Remotes { after };
                self.ask(client, Side::Server(number), what, Awaited::Remotes(number));
            }
        }
    }

    fn ask_about(&mut self, client: &Client, side: Side, selected: &Selected) {
        let chosen = self.chosen;
        let which = match (side == selected.side, selected.net, &selected.service) {
            (true, ..) => Which::Own(selected.own),
            (false, Some(net), _) => Which::Net(net),
            (false, None, Some(class)) => Which::Service(class.clone()),
            (false, None, None) => {
                // The other side has none. What it was copied from may say its file.
                self.take_about(side, None);
                let here = self.both.player.clone().flatten();
                if let (Side::Server(_), Some(about), None) = (side, here, &self.file) {
                    let what = What::About(Which::Copy(about.path));
                    self.ask(client, side, what, Awaited::File(chosen));
                }
                return;
            }
        };
        self.ask(
            client,
            side,
            What::About(which),
            Awaited::About(side, chosen),
        );
    }

    fn take_answer(&mut self, awaited: Awaited, answer: Answer) {
        match (awaited, answer) {
            (Awaited::Rows(side, search), Answer::Rows { rows, more }) => {
                // One for other words is out of date.
                if search != self.search {
                    self.rows_due = 0.0;
                    return;
                }
                let tree = self.trees.entry(side).or_default();
                (tree.rows, tree.more) = (rows, more);
            }
            (Awaited::About(side, chosen), answer) if chosen == self.chosen => {
                let about = match answer {
                    Answer::About(about) => about.map(|about| *about),
                    _ => None,
                };
                self.take_about(side, about);
            }
            (Awaited::File(chosen), Answer::About(Some(about))) if chosen == self.chosen => {
                self.file = about.file;
            }
            (Awaited::Remotes(number), Answer::Remotes(passed))
                if Some(number) == self.remotes_of =>
            {
                self.remotes.extend(passed);
                let over = self.remotes.len().saturating_sub(MOST_REMOTES);
                self.remotes.drain(..over);
            }
            _ => {}
        }
    }

    fn take_about(&mut self, side: Side, about: Option<About>) {
        if let (true, Some(about)) = (self.reveals && self.shown() == Some(side), &about) {
            self.reveals = false;
            self.scrolls_to = Some(about.own);
            let tree = self.trees.entry(side).or_default();
            tree.open.extend(about.above.iter().copied());
            self.rows_due = 0.0;
        }
        match side {
            Side::Server(_) => self.both.server = Some(about),
            Side::Player(_) => self.both.player = Some(about),
        }
        self.lines = self.both.lines();
    }

    /// What the instance is on the side whose tree is shown.
    fn own_here(&self) -> Option<u64> {
        let side = match self.shows_server {
            true => &self.both.server,
            false => &self.both.player,
        };
        let about = side.as_ref().and_then(|about| about.as_ref());
        let selected = self.selected.as_ref();
        let chosen = selected.filter(|it| Some(it.side) == self.shown());
        about.map(|it| it.own).or(chosen.map(|it| it.own))
    }

    /// Has the window's own clock follow the servers'.
    fn follow(&mut self, clock: &GameClock) {
        let steps = self.steps.replace(self.state.steps);
        if !self.apart {
            return;
        }
        let scripts = self.scripts.as_ref();
        if !self.state.stands {
            // The servers may not have heard yet that a script stopped here.
            if scripts.is_none_or(|scripts| !scripts.waits_for_clock()) {
                clock.go();
            }
            return;
        }
        if let Some(scripts) = scripts {
            scripts.clock_stands();
        }
        if !clock.stands() {
            clock.stop();
        }
        for _ in steps.unwrap_or(self.state.steps)..self.state.steps {
            clock.step(step_length());
        }
    }
}

/// What this window's own client answers.
fn answer_of(client: &Client, what: &What) -> Answer {
    let model = client.runtime.model().borrow();
    let look = Look {
        model: &model,
        net: &|id| client.net_name(id),
        named: &|name| client.named(name),
    };
    look.answer(what)
}

impl Both {
    /// The properties of both, side by side.
    fn lines(&self) -> Vec<Line> {
        type Cell = [Option<String>; 2];
        let mut all: BTreeMap<(Kind, String), Cell> = BTreeMap::new();
        let sides = [&self.server, &self.player];
        for (n, side) in sides.iter().enumerate() {
            let about = side.as_ref().and_then(|about| about.as_ref());
            for property in about.into_iter().flat_map(|about| &about.properties) {
                let key = (property.kind, property.name.clone());
                all.entry(key).or_default()[n] = Some(property.words.clone());
            }
        }
        let on_both = sides.iter().all(|side| matches!(side, Some(Some(_))));
        let mut lines = Vec::new();
        let mut last = None;
        for ((kind, name), [server, player]) in all {
            if last.replace(kind) != Some(kind) {
                lines.push(Line::Heading(match kind {
                    Kind::Property => "Properties",
                    Kind::Attribute => "Attributes",
                    Kind::Tag => "Tags",
                }));
            }
            lines.push(Line::Property {
                differs: on_both && server != player,
                name,
                server,
                player,
            });
        }
        lines
    }
}

/// A key that does something in a line of text, as the layout knows it.
fn in_text(key: Key) -> Option<egui::Key> {
    Some(match key {
        Key::Backspace => egui::Key::Backspace,
        Key::Delete => egui::Key::Delete,
        Key::Left => egui::Key::ArrowLeft,
        Key::Right => egui::Key::ArrowRight,
        Key::Home => egui::Key::Home,
        Key::End => egui::Key::End,
        Key::Escape => egui::Key::Escape,
        Key::Return => egui::Key::Enter,
        _ => return None,
    })
}

impl WindowTool for Inspector {
    fn before(&mut self, runtime: &Runtime, clock: &GameClock) {
        let Some(debugger) = &self.debugger else {
            return;
        };
        // Those of the place before have gone with it.
        self.scripts = None;
        let (stops, goes) = (Rc::clone(&self.link.send), Rc::clone(&self.link.send));
        let (own, apart) = (clock.clone(), self.apart);
        let game = debug::Game {
            clock: clock.clone(),
            apart,
            stop: Box::new(move || {
                if apart {
                    own.stop();
                }
                stops(ToHub::Control(Control::Pause));
            }),
            go: Box::new(move || goes(ToHub::Control(Control::Resume))),
        };
        let name = format!("Player {}", self.me);
        self.scripts = Some(Scripts::attach(debugger, runtime, &name, game));
    }

    fn turn(&mut self, client: &Client, clock: &GameClock) {
        while let Ok(said) = self.link.from.try_recv() {
            match said {
                ToWindow::State(state) => {
                    self.state = state;
                    self.follow(clock);
                }
                ToWindow::Ask { number, what } => {
                    let answer = answer_of(client, &what);
                    (self.link.send)(ToHub::Answer { number, answer });
                }
                ToWindow::Answer { number, answer } => {
                    if let Some(awaited) = self.awaited.remove(&number) {
                        self.take_answer(awaited, answer);
                    }
                }
            }
        }
        if let Some(scripts) = &self.scripts {
            scripts.turn(&client.runtime);
        }
    }

    fn takes(&mut self, event: &InputEvent, pointer: [f32; 2]) -> bool {
        let over = self.open && self.area.contains(Pos2::from(pointer));
        match *event {
            InputEvent::KeyDown(KEY) => {
                self.toggle();
                true
            }
            InputEvent::KeyUp(KEY) => true,
            _ if !self.open => false,
            InputEvent::MouseButtonDown(_) => {
                self.held |= over;
                self.has_pointer = over;
                self.typing &= over;
                over
            }
            InputEvent::MouseButtonUp(_) => std::mem::take(&mut self.held),
            InputEvent::MouseMove { .. } => over || self.held,
            InputEvent::MouseWheel(notches) if over => {
                self.wheel += notches * NOTCH;
                true
            }
            InputEvent::KeyDown(key) if self.typing => {
                if let Some(key) = in_text(key) {
                    self.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                true
            }
            InputEvent::Text(letter) if self.typing => {
                if !letter.is_control() {
                    self.events.push(Event::Text(letter.to_string()));
                }
                true
            }
            _ => false,
        }
    }

    fn is_open(&self) -> bool {
        self.open
    }

    fn has_pointer(&self) -> bool {
        self.has_pointer
    }

    fn show(&mut self, ui: &mut egui::Ui, client: &Client, _: &GameClock, dark: bool) {
        let (events, wheel) = (std::mem::take(&mut self.events), self.wheel);
        self.wheel = 0.0;
        ui.ctx().input_mut(|input| {
            input.events.extend(events);
            input.smooth_scroll_delta.y += wheel;
        });
        let now = ui.input(|input| input.time);
        self.place = {
            let model = client.runtime.model().borrow();
            match model.get(model.root(), "PlaceId") {
                Ok(Value::Int(id)) => u64::try_from(id).unwrap_or(0),
                Ok(Value::Number(id)) => id as u64,
                _ => 0,
            }
        };
        self.read(client, now);
        let style = Style::of(self.options.dark.unwrap_or(dark));
        self.draw(ui, &style, now);
    }
}

#[cfg(test)]
impl Inspector {
    /// As a press on the instance's row in the server's tree.
    pub(crate) fn look_at_server(&mut self, own: u64, net: Option<u64>) {
        let side = self.server_side().unwrap();
        self.choose(Selected {
            side,
            own,
            net,
            service: None,
        });
    }

    /// Whether it has read anything.
    pub(crate) fn has_looked(&self) -> bool {
        !self.trees.is_empty() && !self.remotes.is_empty() && !self.lines.is_empty()
    }

    /// What differs, with its value on the server and on the client.
    pub(crate) fn differing(&self) -> Vec<(String, String, String)> {
        let differs = self.lines.iter().filter_map(|line| match line {
            Line::Property {
                name,
                server,
                player,
                differs: true,
            } => Some((name.clone(), server.clone()?, player.clone()?)),
            _ => None,
        });
        differs.collect()
    }
}
