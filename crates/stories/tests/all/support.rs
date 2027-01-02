//! A game with stories, what shows them with no window, and what a person does there.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::accesskit::{Node, Role, TreeUpdate};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use placewright_core::Value;
use placewright_render::{Gpu, Graphics, Image, Instance};
use placewright_script::OutputLevel;
use placewright_stories::{Canvas, Control, Kind, Pane, Panel, Project, Stands, Stories, Wanted};
use placewright_testkit::places;
use placewright_testkit::process::{self, PATIENCE, REQUIRE_VARIABLE, SOFTWARE_VARIABLE};

/// Which graphics device the tests draw with.
pub fn gpu() -> Gpu {
    match std::env::var_os(SOFTWARE_VARIABLE) {
        Some(_) => Gpu::Software,
        None => Gpu::Best,
    }
}

/// A graphics device that draws off screen. `None`, noted, where there is none.
pub fn graphics() -> Option<Graphics> {
    match pollster::block_on(Graphics::request(&Instance::new(), gpu())) {
        Ok(graphics) => Some(graphics),
        Err(error) => {
            process::no_graphics(std::env::var_os(REQUIRE_VARIABLE), &error.to_string());
            None
        }
    }
}

/// A copy of the game for a test of this name.
pub fn game(name: &str) -> PathBuf {
    let folder = process::folder(env!("CARGO_TARGET_TMPDIR"), "stories", name);
    places::copy_of_project("stories", &folder);
    folder
}

pub fn project(folder: &Path) -> Project {
    Project {
        alone: placewright_project::alone(&folder.join("default.project.json")),
        root: Vec::new(),
    }
}

pub fn wanted(story: &str) -> Wanted {
    Wanted {
        story: Some(story.to_owned()),
        ..Wanted::default()
    }
}

/// What a label, or whatever has a `Text`, says in a pane.
pub fn text(pane: &Pane, name: &str) -> Option<String> {
    let model = pane.runtime()?.model().borrow();
    let all = ["TextLabel", "TextButton", "TextBox"];
    let mut all = all.iter().flat_map(|class| model.instances_of(class));
    let named = all.find(|id| {
        let path = model.full_name(*id).unwrap_or_default();
        path.contains(".Story.Target") && path.ends_with(name)
    })?;
    match model.get(named, "Text") {
        Ok(Value::String(text)) => Some(text.to_string()),
        _ => None,
    }
}

/// What every pane says.
pub fn texts(stories: &Stories, name: &str) -> Vec<String> {
    let all = stories.panes.iter().map(|pane| text(pane, name));
    all.map(|text| text.unwrap_or_else(|| "nothing".to_owned()))
        .collect()
}

pub fn lines(stories: &Stories) -> Vec<String> {
    stories.lines().map(|line| line.text.clone()).collect()
}

/// What was written that is an error.
pub fn errors(stories: &Stories) -> Vec<String> {
    let errors = stories
        .lines()
        .filter(|line| line.level == OutputLevel::Error);
    errors.map(|line| line.text.clone()).collect()
}

/// A control by its name, in whichever group.
#[track_caller]
pub fn control<'a>(controls: &'a mut [Control], name: &str) -> &'a mut Kind {
    fn find<'a>(controls: &'a mut [Control], name: &str) -> Option<&'a mut Kind> {
        controls.iter_mut().find_map(|control| {
            if control.name == name {
                return Some(&mut control.kind);
            }
            match &mut control.kind {
                Kind::Group(inner) => find(inner, name),
                _ => None,
            }
        })
    }
    find(controls, name).unwrap_or_else(|| panic!("there is no control {name}"))
}

/// Stories with no window, whose time is the test's.
pub struct Shown {
    pub stories: Stories,
    pub time: f64,
}

impl Shown {
    pub fn new(folder: &Path, wanted: Wanted) -> Shown {
        Shown {
            stories: Stories::new(project(folder), wanted),
            time: 0.0,
        }
    }

    /// The story of a game, mounted at each size.
    pub fn of(folder: &Path, story: &str) -> Shown {
        let mut shown = Shown::new(folder, wanted(story));
        shown.until_mounted();
        shown
    }

    pub fn step(&mut self) {
        self.time += 1.0 / 60.0;
        self.stories.tick(self.time);
    }

    /// Runs until something is so, for which files may have to be read.
    #[track_caller]
    pub fn until(&mut self, what: &str, is_so: impl Fn(&Stories) -> bool) {
        let began = Instant::now();
        while !is_so(&self.stories) {
            self.step();
            std::thread::sleep(Duration::from_millis(1));
            let said = (&self.stories.trouble, lines(&self.stories));
            assert!(began.elapsed() < PATIENCE, "never {what}: {said:?}");
        }
    }

    #[track_caller]
    pub fn until_mounted(&mut self) {
        self.until("mounted", |stories| {
            let panes = &stories.panes;
            !panes.is_empty() && panes.iter().all(|pane| pane.stands == Stands::Mounted)
        });
        // What the story does a step later is done.
        self.rest();
    }

    pub fn rest(&mut self) {
        for _ in 0..10 {
            self.step();
        }
    }
}

/// The whole window, with no window.
pub struct Screen {
    pub shown: Shown,
    pub canvas: Canvas,
    pub panel: Panel,
    size: [u32; 2],
    /// What a screen reader is told of it.
    told: Option<TreeUpdate>,
}

impl Screen {
    /// `None` with no graphics device.
    pub fn new(shown: Shown, size: [u32; 2]) -> Option<Screen> {
        let attached = graphics()?.off_screen(size[0], size[1], true);
        let canvas = Canvas::new(attached, size, 1.0);
        canvas.ctx.enable_accesskit();
        Some(Screen {
            shown,
            canvas,
            panel: Panel::default(),
            size,
            told: None,
        })
    }

    /// One picture's worth of time, in which this happened.
    pub fn step(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                Vec2::from(self.size.map(|side| side as f32)),
            )),
            time: Some(self.shown.time),
            focused: true,
            events,
            ..RawInput::default()
        };
        let (panel, stories) = (&mut self.panel, &mut self.shown.stories);
        let laid = self.canvas.lay_out(input, |ui| panel.show(ui, stories));
        self.told = laid.platform.accesskit_update;
        self.shown.step();
        let time = self.shown.time;
        let stories = &mut self.shown.stories;
        stories.draw(&mut self.canvas.renderer, &|| time);
    }

    /// Steps until all there is to come has come, and is laid out.
    #[track_caller]
    pub fn settle(&mut self) {
        let began = Instant::now();
        let mut still = 0;
        while still < 20 {
            self.step(Vec::new());
            still = match self.shown.stories.is_settling() {
                true => 0,
                false => still + 1,
            };
            std::thread::sleep(Duration::from_millis(1));
            assert!(began.elapsed() < PATIENCE, "it never settles");
        }
    }

    /// The window's pixels.
    pub fn picture(&mut self) -> Image {
        self.canvas.capture().unwrap()
    }

    fn find(&self, role: Role, name: &str) -> Option<&Node> {
        let nodes = &self.told.as_ref()?.nodes;
        let labelled = |node: &Node| {
            let by = node.labelled_by().iter();
            by.filter_map(|by| nodes.iter().find(|(id, _)| id == by))
                .any(|(_, by)| by.label() == Some(name) || by.value() == Some(name))
        };
        let named = |node: &&Node| {
            let own = node.label() == Some(name) || node.value() == Some(name);
            node.role() == role && (own || labelled(node))
        };
        nodes.iter().map(|(_, node)| node).find(named)
    }

    /// Where what has this name is in the window.
    #[track_caller]
    pub fn place(&self, role: Role, name: &str) -> Rect {
        let node = self.find(role, name);
        let node = node.unwrap_or_else(|| panic!("there is no {role:?} `{name}`"));
        let bounds = node.bounds().unwrap();
        Rect::from_min_max(
            Pos2::new(bounds.x0 as f32, bounds.y0 as f32),
            Pos2::new(bounds.x1 as f32, bounds.y1 as f32),
        )
    }

    #[track_caller]
    pub fn press(&mut self, role: Role, name: &str) {
        self.click(self.place(role, name).center());
    }

    pub fn click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.step(vec![Event::PointerMoved(at)]);
        self.step(vec![button(true)]);
        self.step(vec![button(false)]);
        self.step(Vec::new());
    }

    pub fn key(&mut self, key: egui::Key) {
        for pressed in [true, false] {
            self.step(vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
    }

    /// Where a place in the story, from 0 to 1 each way, is in the window.
    #[track_caller]
    pub fn inside(&self, picture: &str, at: [f32; 2]) -> Pos2 {
        let place = self.place(Role::Canvas, picture);
        place.min + place.size() * Vec2::from(at)
    }
}

/// Writes a picture where a person can look at it.
pub fn keep(picture: &Image, name: &str) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("stories-pictures");
    std::fs::create_dir_all(&folder).unwrap();
    let (width, height) = (picture.width(), picture.height());
    let png = placewright_pack::image::encode_png(width, height, picture.rgba()).unwrap();
    std::fs::write(folder.join(name), png).unwrap();
}
