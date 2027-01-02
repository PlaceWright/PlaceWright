//! An editor with a canvas and no window, and what a person does in it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::accesskit::{Node, Role, TreeUpdate};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Theme, Vec2};
use placewright_editor::canvas::Canvas;
use placewright_editor::output::Level;
use placewright_editor::Editor;
use placewright_render::{Gpu, Graphics, Image, Instance};
use placewright_testkit::process::{self, REQUIRE_VARIABLE, SOFTWARE_VARIABLE};

/// A graphics device that draws off screen. `None`, noted, where there is none.
pub fn graphics() -> Option<Graphics> {
    let gpu = match std::env::var_os(SOFTWARE_VARIABLE) {
        Some(_) => Gpu::Software,
        None => Gpu::Best,
    };
    match pollster::block_on(Graphics::request(&Instance::new(), gpu)) {
        Ok(graphics) => Some(graphics),
        Err(error) => {
            process::no_graphics(std::env::var_os(REQUIRE_VARIABLE), &error.to_string());
            None
        }
    }
}

/// A folder of a test's own.
pub fn folder(name: &str) -> PathBuf {
    process::folder(env!("CARGO_TARGET_TMPDIR"), "editor", name)
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|why| why.to_string())
    }
}

pub struct Screen {
    pub editor: Editor,
    pub canvas: Canvas,
    pub theme: Theme,
    size: [u32; 2],
    scale: f32,
    time: f64,
    /// Files that are let go of over the window in the next step.
    dropped: Vec<PathBuf>,
    /// What a screen reader is told of the window.
    told: Option<TreeUpdate>,
}

impl Screen {
    /// An editor in a window of this many pixels, or `None` with no graphics device.
    pub fn new(editor: Editor, size: [u32; 2], scale: f32) -> Option<Screen> {
        let attached = graphics()?.off_screen(size[0], size[1], true);
        let canvas = Canvas::new(attached, size, scale);
        canvas.ctx.enable_accesskit();
        Some(Screen {
            editor,
            canvas,
            told: None,
            theme: Theme::Dark,
            size,
            scale,
            time: 0.0,
            dropped: Vec::new(),
        })
    }

    /// One picture's worth of time, in which this happened.
    pub fn step(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        self.editor.tick(self.time);
        let [width, height] = self.size.map(|side| side as f32 / self.scale);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
            time: Some(self.time),
            system_theme: Some(self.theme),
            focused: true,
            events,
            dropped_files: (self.dropped.drain(..))
                .map(|path| Arc::new(Dropped(path)) as Arc<_>)
                .collect(),
            ..RawInput::default()
        };
        let laid = self.canvas.lay_out(&mut self.editor, input);
        self.told = laid.platform.accesskit_update;
    }

    /// Lets go of files over the window.
    pub fn drop_files(&mut self, files: &[PathBuf]) {
        self.dropped = files.to_vec();
        self.step(Vec::new());
    }

    /// Waits for what a thread does, as the window does: until this is so.
    #[track_caller]
    pub fn until(&mut self, what: &str, mut is_so: impl FnMut(&Screen) -> bool) {
        let began = Instant::now();
        loop {
            self.step(Vec::new());
            if is_so(self) {
                return;
            }
            let late = began.elapsed() > Duration::from_secs(60);
            assert!(!late, "never {what}: {:?}", self.troubles());
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Everything a screen reader is told of the window, as text.
    pub fn told(&self) -> String {
        format!("{:?}", self.told)
    }

    /// Some steps in which nothing happens: panels slide and lists settle.
    pub fn rest(&mut self) {
        for _ in 0..30 {
            self.step(Vec::new());
        }
    }

    /// Some time in which nothing happens, longer than saving waits.
    pub fn wait(&mut self) {
        self.step(Vec::new());
        self.time += 2.0;
        self.rest();
    }

    /// Opens a place as it is, to look at.
    pub fn open(&mut self, place: &Path) {
        self.editor.state.look(place);
        self.rest();
    }

    /// What is in the window by that name, as a screen reader is told of it.
    pub fn find(&self, role: Role, name: &str) -> Option<&Node> {
        let nodes = &self.told.as_ref()?.nodes;
        let named = |node: &&Node| {
            node.role() == role && (node.label() == Some(name) || node.value() == Some(name))
        };
        nodes.iter().map(|(_, node)| node).find(named)
    }

    /// The middle of what is in the window by that name.
    #[track_caller]
    pub fn at(&self, role: Role, name: &str) -> Pos2 {
        let node = self.find(role, name);
        let node = node.unwrap_or_else(|| panic!("there is no {role:?} `{name}`"));
        let bounds = node.bounds().unwrap();
        let (x, y) = (bounds.x0 + bounds.x1, bounds.y0 + bounds.y1);
        Pos2::new(x as f32, y as f32) / 2.0
    }

    /// The name of what the keys go to.
    pub fn focused(&self) -> Option<String> {
        let told = self.told.as_ref()?;
        let node = told.nodes.iter().find(|(id, _)| *id == told.focus);
        node.and_then(|(_, node)| node.label().map(str::to_owned))
    }

    /// Clicks what is in the window by that name.
    #[track_caller]
    pub fn press(&mut self, role: Role, name: &str) {
        let at = self.at(role, name);
        self.click(at, Modifiers::NONE);
    }

    pub fn key(&mut self, key: Key, pressed: bool, modifiers: Modifiers) {
        self.step(vec![Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }]);
    }

    /// Presses a key and lets it go.
    pub fn tap(&mut self, key: Key) {
        self.key(key, true, Modifiers::NONE);
        self.key(key, false, Modifiers::NONE);
    }

    pub fn click(&mut self, at: Pos2, modifiers: Modifiers) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        };
        self.step(vec![
            Event::ModifiersChanged(modifiers),
            Event::PointerMoved(at),
        ]);
        self.step(vec![button(true)]);
        self.step(vec![button(false)]);
        self.step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    /// The window's pixels, with all there is to come in them.
    pub fn picture(&mut self) -> Image {
        self.canvas.capture(&mut self.editor).unwrap()
    }

    /// Where the world is in the window, in pixels: left, top, width and height.
    pub fn world(&self) -> [u32; 4] {
        let rect = self.editor.state.shown.unwrap().rect;
        let all = [rect.left(), rect.top(), rect.width(), rect.height()];
        all.map(|side| (side * self.scale).round() as u32)
    }

    /// What was said that is not plain.
    pub fn troubles(&self) -> Vec<String> {
        let lines = self.editor.state.output.lines().iter();
        lines
            .filter(|line| line.level != Level::Plain)
            .map(|line| line.words.clone())
            .collect()
    }
}

/// Writes a picture where a person can look at it.
pub fn keep(picture: &Image, name: &str) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("editor-pictures");
    std::fs::create_dir_all(&folder).unwrap();
    placewright_editor::shell::save(picture, &folder.join(name)).unwrap();
}
