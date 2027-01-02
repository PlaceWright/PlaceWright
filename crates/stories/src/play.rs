//! A story at one size: a runtime of its own, with a player and a screen and with none of the
//! game's own scripts started, and the host in Luau that mounts the story there.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use placewright_core::Value;
use placewright_script::{OutputLevel, Runtime, User};
use placewright_simulation::animations::AnimationFeed;
use placewright_simulation::details::DetailFeed;
use placewright_simulation::models::ModelFeed;
use placewright_simulation::pace::Pace;
use serde_json::{json, Value as Json};

use crate::control::{self, Control, Setting};
use crate::project::{Content, Opened, Project};

const HOST: &str = include_str!("host.luau");

/// What the lines the host tells its events in start with. No text a game writes does.
const MARK: &str = "\u{1}placewright-stories\u{1}";

/// What the host is found under in `_G`.
const NAME: &str = "placewright-stories";

/// How long a story may run without yielding, in seconds, before it is stopped: the window
/// stands still for as long. **Proposed.**
const SCRIPT_TIMEOUT: f64 = 3.0;

/// The most steps one picture runs, however late it is.
const MOST_STEPS: u32 = 4;

/// The longest a picture is taken to have lasted, in seconds.
const LONGEST: f64 = 0.25;

/// A line a script wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub level: OutputLevel,
    pub text: String,
}

/// A story that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Its module's full name, and told apart from others of that name.
    pub key: String,
    pub name: String,
    /// The folders it is in.
    pub path: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Storybook {
    pub name: String,
    pub stories: Vec<Found>,
    /// Why it could not be read.
    pub wrong: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub books: Vec<Storybook>,
    /// The stories in no storybook.
    pub others: Vec<Found>,
}

impl Listing {
    /// Every story, once.
    pub fn stories(&self) -> Vec<&Found> {
        let mut all: Vec<&Found> = Vec::new();
        let books = self.books.iter().flat_map(|book| &book.stories);
        for story in books.chain(&self.others) {
            if !all.iter().any(|known| known.key == story.key) {
                all.push(story);
            }
        }
        all
    }

    /// The one story that a person means by a name: its full name, its module's, or that
    /// without `.story`.
    pub fn find(&self, name: &str) -> Result<&Found, String> {
        let all = self.stories();
        if let Some(story) = all.iter().find(|story| story.key == name) {
            return Ok(story);
        }
        let short = name.strip_suffix(".story").unwrap_or(name);
        let mut named = all.iter().filter(|story| {
            let ends = story.key.strip_suffix(".story").unwrap_or(&story.key);
            story.name == short || ends == short || ends.ends_with(&format!(".{short}"))
        });
        match (named.next(), named.next()) {
            (Some(story), None) => Ok(story),
            (Some(one), Some(other)) => Err(format!(
                "several stories are called `{name}`: give one's full name, such as {} or {}",
                one.key, other.key
            )),
            _ => Err(format!("there is no story `{name}`")),
        }
    }
}

/// What the host told of.
pub(crate) enum Event {
    List(Listing),
    /// No module has the story's name any more.
    Gone,
    Opened {
        kind: String,
        summary: Option<String>,
        controls: Vec<Control>,
    },
    Mounted,
    Now(Setting),
    Wrong {
        /// What it was asked to do.
        op: String,
        message: String,
    },
    Line(Line),
}

pub(crate) struct Play {
    pub runtime: Runtime,
    came: Rc<RefCell<Vec<Event>>>,
    pace: Pace,
    last: Option<f64>,
    feeds: Option<(AnimationFeed, ModelFeed, DetailFeed)>,
}

fn words(said: &Json) -> String {
    said.as_str().unwrap_or_default().to_owned()
}

fn found(said: &Json) -> Vec<Found> {
    let all = said.as_array().into_iter().flatten();
    let mut all: Vec<Found> = all
        .map(|said| {
            let path = said["path"].as_array().into_iter().flatten();
            Found {
                key: words(&said["key"]),
                name: words(&said["name"]),
                path: path.map(words).collect(),
            }
        })
        .collect();
    all.sort_by(|a, b| (&a.path, &a.name).cmp(&(&b.path, &b.name)));
    all
}

fn event(said: &Json) -> Option<Event> {
    Some(match said["event"].as_str()? {
        "list" => {
            let books = said["books"].as_array().into_iter().flatten();
            let mut books: Vec<Storybook> = books
                .map(|said| Storybook {
                    name: words(&said["name"]),
                    stories: found(&said["stories"]),
                    wrong: said["wrong"].as_str().map(str::to_owned),
                })
                .collect();
            books.sort_by(|a, b| a.name.cmp(&b.name));
            let others = found(&said["others"]);
            Event::List(Listing { books, others })
        }
        "gone" => Event::Gone,
        "opened" => Event::Opened {
            kind: words(&said["kind"]),
            summary: said["summary"].as_str().map(str::to_owned),
            controls: control::read(&said["controls"]),
        },
        "mounted" => Event::Mounted,
        "now" => Event::Now(Setting {
            path: said["path"].as_array()?.clone(),
            value: said["value"].clone(),
        }),
        "wrong" => Event::Wrong {
            op: words(&said["op"]),
            message: words(&said["message"]),
        },
        _ => return None,
    })
}

/// A text as Luau source, whatever it holds.
fn quoted(text: &str) -> String {
    let bytes = text.bytes().map(|byte| format!("\\{byte:03}"));
    format!("\"{}\"", bytes.collect::<String>())
}

impl Play {
    /// A runtime of a place, for a screen of this many pixels. Nothing is mounted yet.
    pub fn new(project: &Project, opened: Opened, size: [u32; 2]) -> Result<Play, String> {
        let mut model = opened.model;
        // A story is the whole of what is shown: there is no character, which would have the
        // place's own interface copied for it too.
        let players = model.create_service("Players");
        let players = players.map_err(|why| why.to_string())?;
        let _ = model.set(players, "CharacterAutoLoads", Value::Bool(false));
        let came: Rc<RefCell<Vec<Event>>> = Rc::default();
        let sink = {
            let came = Rc::clone(&came);
            move |level: OutputLevel, text: &str| {
                let said = text.strip_prefix(MARK);
                let said = said.and_then(|said| event(&serde_json::from_str(said).ok()?));
                came.borrow_mut().push(said.unwrap_or_else(|| {
                    Event::Line(Line {
                        level,
                        text: text.to_owned(),
                    })
                }));
            }
        };
        let model = Rc::new(RefCell::new(model));
        let runtime = Runtime::new(model, sink).map_err(|why| why.to_string())?;
        let started = Instant::now();
        runtime.set_clock(move || started.elapsed().as_secs_f64());
        runtime.set_script_timeout(SCRIPT_TIMEOUT);
        runtime.feed_animations();
        runtime.feed_models();
        runtime.feed_details();
        runtime.leave_out_chat();
        runtime.leave_out_player_list();
        let player = runtime.add_local_player(&User::default());
        let player = player.map_err(|why| why.to_string())?;
        runtime.set_viewport_size(size.map(|side| side as f32));
        {
            let fonts = &mut runtime.gui().fonts;
            fonts.find_system_fonts_with(placewright_native::system_fonts::finder());
        }
        runtime.show_interface(player);
        let source = format!(
            "local ROOT, MARK, NAME = {}, {}, {}\n{HOST}",
            quoted(&json!(project.root).to_string()),
            quoted(MARK),
            quoted(NAME),
        );
        runtime.run_file(NAME, &source, "Script");
        Ok(Play {
            runtime,
            came,
            pace: Pace::default(),
            last: None,
            feeds: None,
        })
    }

    fn ask(&self, asked: &Json) {
        let source = format!("_G[{}]({})", quoted(NAME), quoted(&asked.to_string()));
        self.runtime.run_source(NAME, &source);
    }

    /// Has the stories told of.
    pub fn list(&self) {
        self.ask(&json!({ "op": "list" }));
    }

    /// Loads a story and has its controls told of.
    pub fn open(&self, key: &str) {
        self.ask(&json!({ "op": "open", "key": key }));
    }

    /// Mounts the story that was opened, with these of its controls set.
    pub fn mount(&self, settings: &[Setting]) {
        let values: Vec<Json> = settings
            .iter()
            .map(|set| json!({ "path": set.path, "value": set.value }))
            .collect();
        self.ask(&json!({ "op": "mount", "values": values }));
    }

    pub fn change(&self, setting: &Setting) {
        self.ask(&json!({
            "op": "change",
            "path": setting.path,
            "value": setting.value,
        }));
    }

    pub fn unmount(&self) {
        self.ask(&json!({ "op": "unmount" }));
    }

    pub fn take(&self) -> Vec<Event> {
        self.came.take()
    }

    /// Runs the story on to `now`, in seconds on any clock that goes forward.
    pub fn step(&mut self, now: f64, content: &Content) {
        let passed = now - self.last.replace(now).unwrap_or(now);
        for _ in 0..self.pace.steps_due_at_most(now, MOST_STEPS) {
            self.runtime.step(Pace::step_length());
        }
        self.feed(now, content);
        self.runtime.render_step(passed.clamp(0.0, LONGEST));
    }

    fn feed(&mut self, now: f64, content: &Content) {
        if self.feeds.is_none() {
            let three = (content.loader(), content.loader(), content.loader());
            if let (Some(one), Some(two), Some(three)) = three {
                let animations = AnimationFeed::new(one);
                self.feeds = Some((animations, ModelFeed::new(two), DetailFeed::new(three)));
            }
        }
        if let Some((animations, models, details)) = &mut self.feeds {
            animations.run(&self.runtime, now, &|| true);
            models.run(&self.runtime, now);
            details.run(&self.runtime, now);
        }
    }
}
