//! What the editor is doing, apart from how it is drawn. What the tools in the
//! [lists](crate::registry) are given, to read and to change.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use egui::{Color32, Pos2};
use placewright_core::InstanceId;
use placewright_render::Camera;
use placewright_view::FlyCamera;

use crate::document::{self, name_of, Document};
use crate::explorer::Explorer;
use crate::output::{Level, Output};
use crate::pick;
use crate::registry::{Action, Panel};
use crate::selection::{Pick, Selection};
use crate::settings::{PanelPrefers, Preferences};
use crate::steady::Steady;
use crate::theme::{Theme, Use};
use crate::themes::Themes;
use crate::view::Shown;

/// Where the camera starts in a place saved with none: above the ground near the middle,
/// looking at it.
const START: [f32; 3] = [0.0, 14.0, 28.0];

/// The nearest the camera comes to what it is brought to look at, in studs across.
const LEAST_BALL: f32 = 1.5;

/// Something only the window can do, which whoever draws the editor is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The system's dialog to choose a place.
    ChoosePlace,
    /// A folder shown in the system's file manager.
    ShowFolder(PathBuf),
    Quit,
}

/// A place on its way to being open.
struct Opening {
    path: PathBuf,
    /// Whether the window has said so: reading a place stops it from being drawn.
    told: bool,
}

/// The part under the pointer, and for where the pointer and the camera were it is that.
struct Over {
    pointer: Pos2,
    camera: Camera,
    place: u64,
    part: Option<InstanceId>,
}

pub struct State {
    pub document: Option<Document>,
    pub selection: Selection,
    pub explorer: Explorer,
    /// The free camera the world is seen from.
    pub camera: FlyCamera,
    /// Whether the camera was ever moved: until then the view says how.
    pub flown: bool,
    /// What the names of the properties listed are to hold.
    pub property_filter: String,
    pub output: Output,
    pub themes: Themes,
    pub preferences: Preferences,
    /// The view's tool in use, by its id.
    pub tool: String,
    /// The tab shown on each side, by the panel's id, where there are several.
    pub tabs: Vec<String>,
    /// Where the world is in the window, as it was last laid out.
    pub shown: Option<Shown>,
    /// Whether the camera is being turned or moved sideways by the mouse, for which the window
    /// holds the cursor where it is.
    pub(crate) looking: bool,
    /// Whether the window does hold it. Then the camera goes by the mouse's own movement.
    pub(crate) cursor_held: bool,
    pub(crate) steady: Steady,
    over: Option<Over>,
    opening: Option<Opening>,
    asks: VecDeque<Ask>,
    actions: VecDeque<String>,
    /// Whether the computer is set to dark.
    dark: bool,
}

impl State {
    pub fn new(preferences: Preferences, themes: Themes) -> State {
        let mut camera = FlyCamera::looking_at(START, [0.0; 3]);
        camera.set_speed(preferences.camera_speed);
        State {
            document: None,
            selection: Selection::default(),
            explorer: Explorer::default(),
            camera,
            flown: false,
            property_filter: String::new(),
            output: Output::default(),
            themes,
            preferences,
            tool: String::new(),
            tabs: Vec::new(),
            shown: None,
            looking: false,
            cursor_held: false,
            steady: Steady::default(),
            over: None,
            opening: None,
            asks: VecDeque::new(),
            actions: VecDeque::new(),
            dark: false,
        }
    }

    /// The theme in use.
    pub fn theme(&self) -> &Theme {
        self.themes.chosen(&self.preferences, self.dark)
    }

    /// A colour of the theme in use.
    pub fn colour(&self, of: Use) -> Color32 {
        self.theme().get(of)
    }

    /// Hears whether the computer is set to dark.
    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    /// Wants a place opened, in place of the one that is. It is read once the window has
    /// said that it is being.
    pub fn open(&mut self, path: impl Into<PathBuf>) {
        self.opening = Some(Opening {
            path: path.into(),
            told: false,
        });
    }

    /// The place being opened, for the window to say. It is read after this.
    pub(crate) fn tell_opening(&mut self) -> Option<String> {
        let opening = self.opening.as_mut()?;
        opening.told = true;
        Some(name_of(&opening.path))
    }

    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// Reads the place that is to be opened, once the window has said so.
    pub(crate) fn finish_opening(&mut self) {
        let Some(opening) = self.opening.take_if(|opening| opening.told) else {
            return;
        };
        let given = opening.path;
        let path = std::path::absolute(&given).unwrap_or_else(|_| given.clone());
        match document::open(&path) {
            Ok((document, warnings)) => {
                if self.document.is_some() {
                    // What was said of the last place is not said of this one.
                    self.output.clear();
                }
                let name = path.display();
                self.output.say(Level::Plain, format!("opened {name}"));
                for warning in warnings {
                    self.output.say(Level::Warning, warning);
                }
                self.preferences.opened(&path);
                self.show(document);
            }
            Err(error) => {
                let recent = &mut self.preferences.recent;
                recent.retain(|other| *other != path && *other != given);
                self.output.say(Level::Error, error);
            }
        }
    }

    /// Shows a place that is open.
    pub fn show(&mut self, document: Document) {
        self.camera = match placewright_scene::camera(&document.model) {
            Some(saved) => FlyCamera::from_camera(&saved),
            None => FlyCamera::looking_at(START, [0.0; 3]),
        };
        self.camera.set_speed(self.preferences.camera_speed);
        self.selection.clear();
        self.explorer.start(&document);
        self.document = Some(document);
    }

    /// Lets go of the place that is open.
    pub fn close(&mut self) {
        self.document = None;
        self.selection.clear();
        self.explorer = Explorer::default();
        self.shown = None;
    }

    /// Selects from the view: what is selected is then to be seen in the explorer.
    pub fn select_in_view(&mut self, id: InstanceId, pick: Pick) {
        self.selection.pick(id, pick);
        self.reveal_selected();
    }

    /// Has the explorer show what was selected last.
    pub fn reveal_selected(&mut self) {
        if let (Some(document), Some(id)) = (&self.document, self.selection.last()) {
            self.explorer.reveal(&document.model, id);
        }
    }

    /// Brings the camera to what is selected, looking the way it does.
    pub fn look_at_selected(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let ids = self.selection.ids().iter();
        let boxes = ids.filter_map(|id| pick::bounds(&document.model, *id));
        let corners: Vec<[f32; 3]> = boxes.flat_map(|b| b.edges()).flatten().collect();
        if corners.is_empty() {
            return;
        }
        let side = |axis: usize| {
            let along = corners.iter().map(|corner| corner[axis]);
            let (least, most) = (
                along.clone().fold(f32::MAX, f32::min),
                along.fold(f32::MIN, f32::max),
            );
            ((least + most) / 2.0, (most - least) / 2.0)
        };
        let sides = [0, 1, 2].map(side);
        let radius = placewright_core::value::vector::length(sides.map(|(_, half)| half));
        self.camera
            .show_ball(sides.map(|(middle, _)| middle), radius.max(LEAST_BALL));
        self.flown = true;
    }

    /// The first part under a point of the window, looked for again only when the point or
    /// the camera is another.
    pub fn part_under(&mut self, shown: &Shown, pointer: Pos2) -> Option<InstanceId> {
        let document = self.document.as_ref()?;
        let place = document.serial();
        if let Some(over) = &self.over {
            if (over.pointer, over.camera, over.place) == (pointer, shown.camera, place) {
                return over.part;
            }
        }
        let part = shown
            .ray(pointer)
            .and_then(|ray| pick::part_at(&document.model, ray))
            .map(|(part, _)| part);
        self.over = Some(Over {
            pointer,
            camera: shown.camera,
            place,
            part,
        });
        part
    }

    /// How a person has a panel, which is as it is registered until they change it.
    pub fn panel(&self, panel: &Panel) -> PanelPrefers {
        let theirs = self.preferences.panels.get(&panel.id).copied();
        theirs.unwrap_or(PanelPrefers {
            shown: true,
            size: panel.size,
        })
    }

    pub fn set_panel(&mut self, panel: &Panel, prefers: PanelPrefers) {
        if self.panel(panel) != prefers {
            self.preferences.panels.insert(panel.id.clone(), prefers);
        }
    }

    /// Asks for what only the window can do.
    pub fn ask(&mut self, ask: Ask) {
        self.asks.push_back(ask);
    }

    pub fn take_ask(&mut self) -> Option<Ask> {
        self.asks.pop_front()
    }

    /// Whether the window is to hold the cursor where it is and hide it: while the mouse
    /// turns the camera, which would else stop where the screen ends.
    pub fn wants_cursor_held(&self) -> bool {
        self.looking
    }

    /// Hears whether the cursor is held. While it is, the mouse is to be told of by
    /// [`egui::Event::MouseMoved`].
    pub fn set_cursor_held(&mut self, held: bool) {
        self.cursor_held = held;
    }

    /// Has an action done once what is being drawn is, by its id.
    pub fn act(&mut self, id: impl Into<String>) {
        self.actions.push_back(id.into());
    }

    pub(crate) fn take_action(&mut self) -> Option<String> {
        self.actions.pop_front()
    }

    /// Whether an action can be done, and says so of none that is not.
    pub fn can(&self, action: &Action) -> bool {
        (action.can)(self)
    }

    /// What the window is called.
    pub fn title(&self) -> String {
        match &self.document {
            Some(document) => format!("{} - PlaceWright", document.name()),
            None => "PlaceWright".to_owned(),
        }
    }

    /// The path of the place that is open.
    pub fn path(&self) -> Option<&Path> {
        self.document.as_ref().map(Document::path)
    }
}
