//! What is being looked at: the stories of a project, the one that is chosen, its controls, and
//! a picture of it for each size. It draws nothing of a window.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use placewright_render::{Image, WgpuRenderer};
use placewright_script::{InputEvent, OutputLevel};

use crate::control::{self, Control};
use crate::look::{Backdrop, Look};
use crate::play::{Event, Found, Line, Listing, Play};
use crate::project::{Content, Project};
use crate::watch::Watch;

/// How many lines of what a story wrote are kept.
const MOST_LINES: usize = 500;

/// The longest side of a story, in its own pixels.
pub const LONGEST: u32 = 8192;

/// What a `require` says of a module that failed, as the engine words it.
const NO_REASON: &str = "Requested module experienced an error while loading";

/// What is written of a script that ran for too long.
const STOPPED: &str = "Script timeout: exhausted allowed execution time";

/// The longest side of a story's picture.
const LONGEST_PICTURE: f32 = 8192.0;

/// Fewer pixels of the picture than this to one of the story's are not drawn: the window
/// shows the picture smaller.
const LEAST_SCALE: f32 = 0.5;

/// A screen a story is shown on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Size {
    pub name: String,
    pub pixels: [u32; 2],
}

/// Screens to choose from, in the pixels an interface counts in.
const SCREENS: [(&str, [u32; 2]); 7] = [
    ("Phone", [844, 390]),
    ("Phone, upright", [390, 844]),
    ("Tablet", [1180, 820]),
    ("Tablet, upright", [820, 1180]),
    ("Small window", [800, 600]),
    ("Laptop", [1280, 720]),
    ("Desktop", [1920, 1080]),
];

impl Size {
    pub fn of([width, height]: [u32; 2]) -> Size {
        let pixels = [width, height].map(|side| side.clamp(1, LONGEST));
        let known = SCREENS.iter().find(|(_, size)| *size == pixels);
        Size {
            name: known.map_or_else(String::new, |(name, _)| (*name).to_owned()),
            pixels,
        }
    }

    /// The screens there are to choose from.
    pub fn all() -> Vec<Size> {
        SCREENS.iter().map(|(_, size)| Size::of(*size)).collect()
    }

    /// Those that are shown until others are chosen: one of each kind. **Proposed.**
    pub fn usual() -> Vec<Size> {
        [[844, 390], [1180, 820], [1920, 1080]]
            .map(Size::of)
            .to_vec()
    }

    /// A size as it is written: `1280x720`.
    pub fn read(text: &str) -> Option<Size> {
        let (width, height) = text.trim().split_once(['x', 'X'])?;
        let sides = [width, height].map(|side| side.trim().parse::<u32>().ok());
        let [Some(width), Some(height)] = sides else {
            return None;
        };
        let fits = |side: u32| (1..=LONGEST).contains(&side);
        (fits(width) && fits(height)).then(|| Size::of([width, height]))
    }

    pub fn words(&self) -> String {
        let [width, height] = self.pixels;
        match self.name.is_empty() {
            true => format!("{width} x {height}"),
            false => format!("{}, {width} x {height}", self.name),
        }
    }
}

/// The number of the next pane, of whichever [`Stories`]: one window may show several.
static NEXT: AtomicU64 = AtomicU64::new(1);

/// How a pane's story stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// Its module is being loaded, or it is being mounted.
    Loading,
    Mounted,
    Wrong(String),
}

/// The story at one size.
pub struct Pane {
    id: u64,
    pub size: Size,
    play: Option<Play>,
    look: Option<Look>,
    pub stands: Stands,
    /// How many of the window's pixels a pixel of it is.
    scale: f32,
    /// Whether the window has a picture of it.
    has_picture: bool,
}

impl Pane {
    /// The overlay image its picture is.
    pub fn image(&self) -> u64 {
        // As the images a program gives `egui` are told from `egui`'s own.
        self.id | 1 << 63
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn has_picture(&self) -> bool {
        self.has_picture
    }

    /// Says how large the window shows it: so many of its pixels to one of the story's.
    pub fn show_at(&mut self, scale: f32) {
        let longest = self.size.pixels.into_iter().max().unwrap_or(1) as f32;
        let most = (LONGEST_PICTURE / longest).max(LEAST_SCALE);
        self.scale = scale.clamp(LEAST_SCALE, most);
    }

    /// The story hears this, its pointer in the story's own pixels.
    pub fn hear(&self, event: InputEvent) {
        if let Some(play) = &self.play {
            play.runtime.push_input(event);
        }
    }

    /// The runtime it is mounted in.
    pub fn runtime(&self) -> Option<&placewright_script::Runtime> {
        self.play.as_ref().map(|play| &play.runtime)
    }

    /// Takes the story away. Returns what it still had to say.
    fn end(&mut self) -> Vec<Event> {
        let Some(play) = self.play.take() else {
            return Vec::new();
        };
        play.unmount();
        play.take()
    }
}

/// What is shown first.
#[derive(Clone, Debug)]
pub struct Wanted {
    /// The name of a story, or else the first there is.
    pub story: Option<String>,
    pub sizes: Vec<Size>,
    /// Controls to set, by name.
    pub set: Vec<(String, String)>,
}

impl Default for Wanted {
    fn default() -> Self {
        Wanted {
            story: None,
            sizes: Size::usual(),
            set: Vec::new(),
        }
    }
}

pub struct Stories {
    project: Project,
    content: Content,
    watch: Watch,
    wanted: Wanted,
    /// A runtime that is finding the stories.
    lister: Option<Play>,
    /// Whether the stories are to be found again.
    relist: bool,
    pub listing: Option<Listing>,
    chosen: Option<Found>,
    pub panes: Vec<Pane>,
    /// The pictures of panes that are gone, which the window still has.
    gone: Vec<u64>,
    /// The controls of the chosen story as they are set, and as its panes were last told.
    pub controls: Vec<Control>,
    sent: Vec<Control>,
    /// Whether they are this loading's, and not the last one's.
    described: bool,
    /// What the controls of the stories looked at before were set to.
    kept: HashMap<String, Vec<Control>>,
    pub kind: String,
    pub summary: Option<String>,
    pub backdrop: Backdrop,
    lines: VecDeque<Line>,
    /// What was written since the story was last loaded, for a size to write what another
    /// did only once.
    written: HashSet<String>,
    /// What keeps the project from being read.
    pub trouble: Option<String>,
    /// How often the stories were loaded anew because a file was saved.
    reloads: usize,
}

impl Stories {
    /// The stories of a project. Nothing is read before the first [`tick`](Self::tick).
    pub fn new(project: Project, wanted: Wanted) -> Stories {
        let content = Content::read(&project);
        let sizes = wanted.sizes.clone();
        let mut stories = Stories {
            project,
            content,
            watch: Watch::new(),
            wanted,
            lister: None,
            relist: true,
            listing: None,
            chosen: None,
            panes: Vec::new(),
            gone: Vec::new(),
            controls: Vec::new(),
            sent: Vec::new(),
            described: false,
            kept: HashMap::new(),
            kind: String::new(),
            summary: None,
            backdrop: Backdrop::default(),
            lines: VecDeque::new(),
            written: HashSet::new(),
            trouble: None,
            reloads: 0,
        };
        stories.add_panes(sizes);
        // Until all it is made of is known: what is wrong with it may be put right.
        let place = stories.project.alone.place.clone();
        stories.watch.follow([place].into(), SystemTime::now());
        stories
    }

    /// What the project is called.
    pub fn name(&self) -> &str {
        &self.project.alone.name
    }

    pub fn chosen(&self) -> Option<&Found> {
        self.chosen.as_ref()
    }

    pub fn reloads(&self) -> usize {
        self.reloads
    }

    pub fn lines(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter()
    }

    pub fn clear_lines(&mut self) {
        self.lines.clear();
    }

    fn say(&mut self, level: OutputLevel, text: String) {
        if self.lines.len() >= MOST_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(Line { level, text });
    }

    /// Shows another story, with these of its controls set by name.
    pub fn choose(&mut self, story: Found, set: Vec<(String, String)>) {
        self.leave();
        self.lines.clear();
        self.written.clear();
        self.wanted.set = set;
        self.controls = self.kept.remove(&story.key).unwrap_or_default();
        self.chosen = Some(story);
        self.load();
    }

    fn leave(&mut self) {
        for pane in &mut self.panes {
            pane.end();
            pane.has_picture = false;
        }
        if let Some(story) = self.chosen.take() {
            self.kept
                .insert(story.key, std::mem::take(&mut self.controls));
        }
        self.controls.clear();
        self.kind.clear();
        self.summary = None;
    }

    /// The sizes the story is shown at from now on. Those that were there stay as they are.
    pub fn set_sizes(&mut self, sizes: Vec<Size>) {
        for at in 0..self.panes.len() {
            if !sizes.contains(&self.panes[at].size) {
                self.end(at);
                self.gone.push(self.panes[at].image());
            }
        }
        self.panes.retain(|pane| sizes.contains(&pane.size));
        let has = |size: &Size| self.panes.iter().any(|pane| pane.size == *size);
        let new: Vec<Size> = sizes.into_iter().filter(|size| !has(size)).collect();
        self.add_panes(new);
        self.load();
    }

    fn add_panes(&mut self, sizes: Vec<Size>) {
        for size in sizes {
            self.panes.push(Pane {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                size,
                play: None,
                look: None,
                stands: Stands::Loading,
                scale: 1.0,
                has_picture: false,
            });
        }
    }

    /// Loads everything again, with the controls as they are set.
    pub fn reload(&mut self) {
        for at in 0..self.panes.len() {
            self.end(at);
        }
        self.described = false;
        self.relist = true;
        self.written.clear();
        self.load();
    }

    fn end(&mut self, at: usize) {
        for event in self.panes[at].end() {
            self.take(at, event);
        }
    }

    /// Mounts the chosen story in each pane that has none.
    fn load(&mut self) {
        let Some(key) = self.chosen.as_ref().map(|story| story.key.clone()) else {
            return;
        };
        if self.panes.iter().all(|pane| pane.play.is_none()) {
            self.described = false;
        }
        for at in 0..self.panes.len() {
            if self.panes[at].play.is_some() {
                continue;
            }
            let Some(play) = self.open(self.panes[at].size.pixels) else {
                return;
            };
            play.open(&key);
            let pane = &mut self.panes[at];
            if let Some(look) = &mut pane.look {
                look.begin();
            }
            pane.play = Some(play);
            pane.stands = Stands::Loading;
        }
    }

    /// A new runtime of the project's place.
    fn open(&mut self, size: [u32; 2]) -> Option<Play> {
        let since = SystemTime::now();
        let opened = match self.project.open() {
            Ok(opened) => opened,
            Err(why) => {
                self.trouble = Some(why);
                return None;
            }
        };
        let mut files = opened.files.clone();
        files.extend(self.project.assets());
        self.watch.follow(files, since);
        for warning in &opened.warnings {
            if self.written.insert(warning.clone()) {
                self.say(OutputLevel::Warn, warning.clone());
            }
        }
        match Play::new(&self.project, opened, size) {
            Ok(play) => {
                self.trouble = None;
                Some(play)
            }
            Err(why) => {
                self.trouble = Some(why);
                None
            }
        }
    }

    /// Does what is due between two pictures, and runs the stories on to `now`, in seconds.
    /// Returns whether anything a window shows beside the pictures is another.
    pub fn tick(&mut self, now: f64) -> bool {
        let mut other = false;
        let changed = self.watch.take_changed();
        if !changed.is_empty() {
            self.reloads += 1;
            if changed.iter().any(|file| self.project.shows(file)) {
                self.content = Content::read(&self.project);
            }
            self.reload();
            other = true;
        }
        if self.content.is_coming() {
            if let Err(why) = self.content.poll() {
                self.say(OutputLevel::Warn, why);
            }
            other |= !self.content.is_coming();
        }
        other |= self.look_for_stories(now);
        other |= self.tell_changes();
        for at in 0..self.panes.len() {
            let Some(play) = &mut self.panes[at].play else {
                continue;
            };
            play.step(now, &self.content);
            for event in play.take() {
                self.take(at, event);
                other = true;
            }
        }
        other
    }

    fn look_for_stories(&mut self, now: f64) -> bool {
        if std::mem::take(&mut self.relist) {
            self.lister = self.open([1, 1]);
            if let Some(lister) = &self.lister {
                lister.list();
            }
        }
        let Some(lister) = &mut self.lister else {
            return false;
        };
        lister.step(now, &self.content);
        let mut told = None;
        let mut wrong = None;
        for event in lister.take() {
            match event {
                Event::List(listing) => told = Some(listing),
                Event::Wrong { message, .. } => wrong = Some(message),
                // What the storybooks write.
                _ => {}
            }
        }
        if wrong.is_some() {
            self.trouble = wrong;
            self.lister = None;
            return true;
        }
        let Some(listing) = told else {
            return false;
        };
        self.lister = None;
        let story = match (&self.chosen, self.wanted.story.take()) {
            (Some(_), _) => None,
            (None, Some(name)) => match listing.find(&name) {
                Ok(story) => Some(story.clone()),
                Err(why) => {
                    self.trouble = Some(why);
                    None
                }
            },
            (None, None) => listing.stories().first().map(|story| (*story).clone()),
        };
        self.listing = Some(listing);
        if let Some(story) = story {
            let set = std::mem::take(&mut self.wanted.set);
            self.choose(story, set);
        }
        true
    }

    /// Has each pane hear which controls were set.
    fn tell_changes(&mut self) -> bool {
        if !self.described || self.controls == self.sent {
            return false;
        }
        for setting in control::changes(&self.controls, &self.sent) {
            for pane in &self.panes {
                if let (Some(play), Stands::Mounted) = (&pane.play, &pane.stands) {
                    play.change(&setting);
                }
            }
        }
        self.sent.clone_from(&self.controls);
        true
    }

    fn take(&mut self, at: usize, event: Event) {
        match event {
            Event::Opened {
                kind,
                summary,
                controls,
            } => {
                if !self.described {
                    self.described = true;
                    let before = std::mem::replace(&mut self.controls, controls);
                    control::keep(&mut self.controls, &before);
                    for (name, text) in std::mem::take(&mut self.wanted.set) {
                        if let Err(why) = control::set(&mut self.controls, &name, &text) {
                            self.say(OutputLevel::Error, why);
                        }
                    }
                    self.sent.clone_from(&self.controls);
                    (self.kind, self.summary) = (kind, summary);
                }
                if let Some(play) = &self.panes[at].play {
                    play.mount(&control::settings(&self.sent));
                }
            }
            Event::Mounted => self.panes[at].stands = Stands::Mounted,
            Event::Gone => {
                let words = self.chosen.as_ref().map(|story| story.key.clone());
                let words = format!("{} is no longer there", words.unwrap_or_default());
                self.panes[at].stands = Stands::Wrong(words);
            }
            Event::Now(set) => {
                let value = set.value.as_str().unwrap_or_default();
                for controls in [&mut self.controls, &mut self.sent] {
                    control::correct(controls, &set.path, value);
                }
            }
            Event::Wrong { op, message } => {
                // That a module failed says nothing of why, which was written before.
                let mut lines = self.lines.iter().rev();
                let why = lines.find(|line| line.level == OutputLevel::Error);
                let why = why.filter(|_| message.ends_with(NO_REASON)).cloned();
                if op == "open" || op == "mount" {
                    let why = why.as_ref().map_or(&message, |line| &line.text);
                    self.panes[at].stands = Stands::Wrong(why.clone());
                }
                if why.is_some() {
                    return;
                }
                self.take(
                    at,
                    Event::Line(Line {
                        level: OutputLevel::Error,
                        text: message,
                    }),
                );
            }
            Event::Line(line) => {
                // Nothing in the runtime hears that it was stopped, the host included.
                let is_stopped = line.text.contains(STOPPED) && line.level == OutputLevel::Error;
                if is_stopped && self.panes[at].stands == Stands::Loading {
                    self.panes[at].stands = Stands::Wrong(line.text.clone());
                }
                // Each size writes what the others do.
                let first = at == 0;
                if self.written.insert(line.text.clone()) || first {
                    self.say(line.level, line.text);
                }
            }
            // Only the runtime that looks for them is asked.
            Event::List(_) => {}
        }
    }

    /// Draws each pane whose story looks other than it did, for `window` to show. Returns
    /// whether any was.
    pub fn draw(&mut self, window: &mut WgpuRenderer, clock: &dyn Fn() -> f64) -> bool {
        let mut drew = false;
        let mut said = Vec::new();
        for image in self.gone.drain(..) {
            window.forget_overlay_image(image);
        }
        for pane in &mut self.panes {
            let image = pane.image();
            let Some(play) = pane.play.as_ref() else {
                continue;
            };
            if pane.stands != Stands::Mounted {
                continue;
            }
            let look = pane.look.get_or_insert_with(|| Look::new(window));
            let size = pane.size.pixels;
            let drawn = look.draw(play, size, pane.scale, self.backdrop, &self.content, clock);
            match drawn {
                Ok(true) => {
                    window.show_beside(image, &look.renderer);
                    pane.has_picture = true;
                    drew = true;
                }
                Ok(false) => {}
                Err(why) => said.push(why),
            }
            said.append(&mut look.said);
        }
        for why in said {
            if self.written.insert(why.clone()) {
                self.say(OutputLevel::Warn, why);
            }
        }
        drew
    }

    /// The picture of a pane with all there is to come in it, made on the device of a
    /// renderer that need not have a window.
    pub(crate) fn capture(&mut self, at: usize, of: &WgpuRenderer) -> Result<Image, String> {
        let pane = &mut self.panes[at];
        let Some(play) = &mut pane.play else {
            return Err("the story is not mounted".to_owned());
        };
        let look = pane.look.get_or_insert_with(|| Look::new(of));
        let size = pane.size.pixels;
        let picture = look.capture(play, size, 1.0, self.backdrop, &self.content);
        for why in std::mem::take(&mut look.said) {
            self.say(OutputLevel::Warn, why);
        }
        picture
    }

    /// Says of each pane that still loads that this is why it does not.
    pub(crate) fn give_up(&mut self, why: &str) {
        for at in 0..self.panes.len() {
            if self.panes[at].stands == Stands::Loading {
                self.panes[at].stands = Stands::Wrong(why.to_owned());
                self.say(OutputLevel::Error, why.to_owned());
            }
        }
    }

    /// Whether anything is read on a thread, which no story's time waits for.
    pub(crate) fn reads(&self) -> bool {
        self.content.is_coming()
    }

    /// Hears that the window is drawn by another renderer, whose device is another.
    pub fn renew(&mut self) {
        for pane in &mut self.panes {
            pane.look = None;
            pane.has_picture = false;
        }
    }

    /// Whether anything asked for is still to come: the stories, one that is being mounted, or
    /// a picture.
    pub fn is_settling(&self) -> bool {
        let coming = |pane: &Pane| match pane.stands {
            Stands::Loading => pane.play.is_some(),
            Stands::Mounted => !pane.has_picture || pane.look.as_ref().is_none_or(Look::waits),
            Stands::Wrong(_) => false,
        };
        self.content.is_coming()
            || self.relist
            || self.lister.is_some()
            || (self.chosen.is_some() && self.panes.iter().any(coming))
    }

    /// Whether every pane has a picture, which a layout then has to show.
    pub(crate) fn has_all_pictures(&self) -> bool {
        self.panes.iter().all(Pane::has_picture)
    }

    /// Whether any story is mounted, and so may move by itself.
    pub fn is_live(&self) -> bool {
        let mounted = |pane: &Pane| pane.stands == Stands::Mounted && pane.play.is_some();
        self.panes.iter().any(mounted)
    }
}

impl Drop for Stories {
    fn drop(&mut self) {
        for pane in &mut self.panes {
            pane.end();
        }
    }
}
