//! The interface: the GUI objects of the instance tree laid out, what the pointer and
//! the keyboard do to them, and typing in text boxes. See `.claude/docs/design/gui.md`.
//!
//! [`Gui`] keeps a copy of what the tree says of its interfaces, brought up to date from
//! the tree's journal of changes, so that only what changed is laid out again. It draws
//! nothing: whoever does reads it with [`Gui::layers`], [`Gui::steps`] and
//! [`Gui::look`].
//!
//! This crate is client-safe: no files, threads, sockets or clock.

mod answers;
mod arrange;
pub mod bar;
pub mod build;
mod drag;
mod ease;
mod entry;
pub mod gesture;
mod input;
mod navigate;
mod paging;
pub mod path;
mod sheets;
mod solve;
mod style;
mod touch;
mod tree;
mod typing;
mod wardrobe;
mod world;

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_text::{Fonts, TextLayout};

pub use drag::Proposal;
pub use entry::{Clipboard, Edit, Entry, ReturnKey, TextKind, Typed};
pub use input::{Blocked, Carries, Fire, InputPhase, Response};
pub use navigate::Way;
pub use paging::Turn;
pub use sheets::{
    conditions, selector_error, set_condition, set_conditions, set_transition, set_transitions,
    transitions, Surroundings, EVERY,
};
pub use solve::{overlap, turn};
pub use style::{
    Aspect, Colour, Dragging, Flex, Gradient, ImageStyle, Kind, Object, Parts, ScrollStyle, Shadow,
    Sink, Stroke, TextStyle, ThumbImage, Typing,
};
pub use tree::{Canvas, Placed, State, Where};
pub use typing::{word_at, Held};
pub use world::{Camera, View};

use arrange::Pages;
use solve::{Solver, UNCLIPPED};
use tree::{LayerKind, Tree, What};

/// The height of the bar along the top that a `ScreenGui` keeps clear of, in pixels.
pub const INSET: f32 = bar::HEIGHT;

/// How often one refresh lays out again for styles that go by sizes.
const MOST_FITTINGS: usize = 4;

/// The number of the `DisplaySize` of a screen, by its shorter side, as phones have it.
fn display([wide, high]: [f32; 2]) -> u32 {
    match wide.min(high) {
        side if side < 600.0 => 0,
        side if side >= 2000.0 => 2,
        _ => 1,
    }
}

/// One thing to draw, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// An object's own background, picture and words.
    Object(usize),
    /// What follows, up to its [`Close`](Step::Close), is drawn as one picture.
    Open(usize),
    Close(usize),
    /// The scroll bars of a scrolling frame, over what is in it.
    Bars(usize),
}

/// One interface to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerLook {
    pub index: usize,
    pub id: InstanceId,
    pub place: Where,
    pub size: [f32; 2],
    /// Another number says something in it looks different.
    pub version: u64,
    /// How much the light of the world colours it, from 0 to 1.
    pub light_influence: f32,
    pub brightness: f32,
    /// Whether its pixels are the interface's, as on the screen, and not a part's.
    pub on_screen: bool,
}

/// Everything there is to know of an object to draw it.
pub struct Look<'a> {
    pub id: InstanceId,
    pub object: &'a Object,
    pub parts: &'a Parts,
    pub place: Placed,
    pub canvas: Canvas,
    pub words: Option<&'a TextLayout>,
    /// Whether the words are a text box's placeholder.
    pub placeholder: bool,
    /// The box of the words: its corner and its size.
    pub words_box: [f32; 4],
    pub state: State,
    pub caret: Option<CaretLook>,
}

/// The caret and the selection of the text box being typed in, from the corner of its
/// words' box.
#[derive(Clone, Debug, PartialEq)]
pub struct CaretLook {
    /// Left, top, right, bottom of the caret, while it is lit.
    pub bar: Option<[f32; 4]>,
    pub selected: Vec<[f32; 4]>,
    /// The lines under what an input method is composing; the part it is choosing has a
    /// thicker one.
    pub composed: Vec<[f32; 4]>,
}

/// Where a scroll bar and its thumb are: left, top, right, bottom, before the frame is
/// turned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub track: [f32; 4],
    pub thumb: [f32; 4],
}

type Steps = (u64, Rc<[Step]>);

/// Gives the words of an object in the player's language, or `None` if they are in no
/// table: asked of the tree, the object, the table it names for that and its words.
pub type Translate =
    Rc<dyn Fn(&DataModel, InstanceId, Option<InstanceId>, &str) -> Option<Rc<str>>>;

/// How words are shown in the player's language.
pub struct Translation {
    pub of: Translate,
    /// Whether an object that names no table is looked for too.
    pub everywhere: bool,
}

/// Every interface the local player sees.
pub struct Gui {
    pub fonts: Fonts,
    /// How much of the top bar, from its left, the host's own buttons take, in pixels.
    pub taken_of_bar: f32,
    /// How much more of it the list of players' button takes, after those.
    pub taken_by_list: f32,
    /// How many of the window's pixels a pixel of the interface is, across and down: the
    /// display's scale.
    pub scale: f32,
    /// What of the player's device and settings a style may go by.
    pub surroundings: Surroundings,
    /// What the keys for copying, cutting and pasting use. None for a host that hears of
    /// those by itself, as a page does, and tells of them with [`Gui::hand`].
    pub clipboard: Option<Box<dyn Clipboard>>,
    /// Whether the on-screen keyboard is up, whose return key a box tells of.
    pub screen_keyboard: bool,
    /// Where the on-screen keyboard begins, in pixels from the window's top, for a host whose
    /// system does not itself move what is typed in clear of it: the interface is then shown
    /// higher.
    pub clear_of: Option<f32>,
    /// How much higher.
    lift: f32,
    tree: Tree,
    pages: Pages,
    attached: bool,
    player: Option<InstanceId>,
    view: View,
    generation: u64,
    /// The scale its words were last laid out for.
    laid_at: f32,
    steps: HashMap<usize, Steps>,
    input: input::Input,
    typing: Option<typing::Session>,
    translation: Option<Translation>,
    /// The boxes that were left, which are still to be told so.
    left: Vec<typing::Left>,
    /// What the host handed over, until its turn comes.
    edits: VecDeque<Edit>,
    /// How many sessions of typing and composing there were.
    sessions: u64,
    /// Whether a finger pressed last, and not the mouse.
    by_finger: bool,
}

impl Default for Gui {
    fn default() -> Self {
        Gui {
            fonts: Fonts::new(),
            taken_of_bar: 0.0,
            taken_by_list: 0.0,
            scale: 1.0,
            surroundings: Surroundings::default(),
            clipboard: Some(Box::new(entry::Kept::default())),
            screen_keyboard: false,
            clear_of: None,
            lift: 0.0,
            tree: Tree::default(),
            pages: Pages::default(),
            attached: false,
            player: None,
            view: View {
                size: [0.0; 2],
                beyond: [0.0; 4],
                camera: None,
            },
            generation: 0,
            laid_at: 1.0,
            steps: HashMap::new(),
            input: input::Input::default(),
            typing: None,
            translation: None,
            left: Vec::new(),
            edits: VecDeque::new(),
            sessions: 0,
            by_finger: false,
        }
    }
}

impl Gui {
    /// How far the picture goes on beyond the corner pixels are counted from, left and up.
    pub fn corner(&self) -> [f32; 2] {
        [self.view.beyond[0], self.view.beyond[1]]
    }

    /// How far from the left of the top bar what is the game's own begins.
    pub fn start_of_bar(&self) -> f32 {
        self.taken_of_bar + self.taken_by_list
    }

    /// Shows a player's interfaces: those in its `PlayerGui`, those of the `Workspace`,
    /// and the engine's own in `CoreGui`, which is made if it is not there. From then on
    /// this reads the tree's journal, so nothing else may.
    pub fn attach(&mut self, model: &mut DataModel, player: InstanceId) {
        self.player = Some(player);
        let own = model.find_first_child_of_class(player, "PlayerGui");
        let core = model.create_service("CoreGui").ok();
        self.tree.core = core;
        self.take_in(
            model,
            [own.ok().flatten(), model.service("Workspace"), core],
        );
    }

    /// Shows the interfaces a place is saved with, in its `StarterGui` and its `Workspace`,
    /// as an editor does in which nobody plays. From then on this reads the tree's journal,
    /// so nothing else may.
    pub fn attach_saved(&mut self, model: &mut DataModel) {
        let places = ["StarterGui", "Workspace"].map(|class| model.service(class));
        self.take_in(model, places);
    }

    fn take_in(
        &mut self,
        model: &mut DataModel,
        places: impl IntoIterator<Item = Option<InstanceId>>,
    ) {
        model.record_changes();
        model.take_changes();
        self.attached = true;
        self.tree.places = places.into_iter().flatten().collect();
        for place in self.tree.places.clone() {
            self.tree.take_in(model, place);
        }
    }

    /// Whether any interfaces are shown.
    pub fn is_attached(&self) -> bool {
        self.attached
    }

    /// How many instances the interfaces are made of.
    pub fn len(&self) -> usize {
        self.tree.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Takes in what changed in the tree.
    fn follow(&mut self, model: &mut DataModel) {
        self.tell_left(model);
        let changes = model.take_changes();
        if !changes.is_empty() {
            self.tree.follow(model, changes);
        }
    }

    /// Shows words in the player's language from now on, looking for all of them again.
    pub fn translate(&mut self, translation: Translation) {
        self.translation = Some(translation);
        for layer in self.tree.layers.clone() {
            self.tree.translate_again(layer);
        }
    }

    /// The words of an object in the player's language, if they are in a table.
    pub fn translation(&self, id: InstanceId) -> Option<Rc<str>> {
        let node = self.tree.get(self.tree.find(id)?);
        let is_box = matches!(&node.what, What::Object(object) if object.kind == Kind::Box);
        node.translated.clone().filter(|_| !is_box)
    }

    /// Looks for the words that changed in the player's language.
    fn look_for_words(&mut self, model: &DataModel) {
        let ids = std::mem::take(&mut self.tree.untranslated);
        let Some(translation) = &self.translation else {
            return;
        };
        for id in ids {
            let Some(index) = self.tree.find(id) else {
                continue;
            };
            let Some(style) = self.tree.object(index).and_then(|o| o.text.as_deref()) else {
                continue;
            };
            // What a player typed is the player's own.
            let words = match &style.typing {
                Some(typing) => Rc::clone(&typing.placeholder),
                None => Rc::clone(&style.text),
            };
            let table = self.tree.localised(index);
            let table = table.filter(|table| translation.everywhere || table.is_some());
            let found = match table {
                Some(table) if !words.is_empty() => (translation.of)(model, id, table, &words),
                _ => None,
            };
            let node = self.tree.get_mut(index);
            if node.translated != found {
                node.translated = found;
                node.words = None;
                self.tree.disturb(index);
            }
        }
    }

    /// Lays out what changed, and writes what scripts read of it into the tree: where
    /// everything is, the size of its text and of what a layout arranged.
    pub fn refresh(&mut self, model: &mut DataModel, view: &View) {
        if !self.attached {
            return;
        }
        self.follow(model);
        self.follow_nudges(model);
        self.heed_scripts(model);
        self.view = *view;
        // A style may go by how large something is, which may then be another size.
        for _ in 0..MOST_FITTINGS {
            let place = sheets::Place {
                around: self.surroundings,
                display: display(view.size),
            };
            self.tree.dress(model, place);
            self.arrange(model, view);
            if !self.tree.sizes_matter() {
                break;
            }
        }
        self.tell_moods(model);
        // What was just written is this module's own.
        model.take_changes();
    }

    /// Lays out what changed.
    fn arrange(&mut self, model: &mut DataModel, view: &View) {
        self.look_for_words(model);
        let hand = world::held_tool(model, self.player);
        if self.generation != self.fonts.generation() || self.laid_at != self.scale {
            self.generation = self.fonts.generation();
            self.laid_at = self.scale;
            self.tree.fonts_came();
        }
        let start_of_bar = self.start_of_bar();
        let mut solver = Solver {
            fonts: &mut self.fonts,
            pages: &mut self.pages,
            pixels: self.scale,
            focus: self
                .typing
                .as_ref()
                .and_then(|typing| self.tree.find(typing.id)),
            composed: self.typing.as_ref().and_then(typing::Session::whole),
            placed: Vec::new(),
            tree: &mut self.tree,
        };
        for index in solver.tree.layers.clone() {
            let node = solver.tree.get(index);
            let layer = solver.tree.layer(index);
            let (mut size, mut place, distance) =
                world::locate(model, node.id, layer, view, self.scale, self.player);
            if let (LayerKind::Screen { .. }, Where::Screen { offset }) = (&layer.kind, &mut place)
            {
                offset[1] -= self.lift;
            }
            let yields = world::is_past_reach(&layer.kind, &place, size, hand);
            let away = world::told_distance(model, node.id, layer, view);
            let origin = match layer.kind {
                LayerKind::Screen { insets: 2, .. } => [0.0; 2],
                // Beside the bar's own buttons.
                LayerKind::Screen { insets: 3, .. } => {
                    let left = start_of_bar.min(size[0]);
                    size[0] -= left;
                    [left, -INSET]
                }
                LayerKind::Screen { insets: 1, .. } => [0.0, -INSET],
                LayerKind::Screen { .. } => [-view.beyond[0], -INSET - view.beyond[1]],
                _ => [0.0; 2],
            };
            let clips = layer.clips;
            let id = node.id;
            let in_world = !matches!(layer.kind, LayerKind::Screen { .. });
            let resized = layer.size != size;
            let layer = solver.tree.layer_mut(index);
            layer.size = size;
            layer.place = place;
            layer.distance = distance;
            layer.yields = yields;
            world::tell_distance(model, id, away);
            if resized {
                solver.tree.disturb(index);
            }
            if in_world && place == Where::Nowhere {
                continue;
            }
            let node = solver.tree.get(index);
            if !node.stale && !node.below {
                continue;
            }
            let own = [
                origin[0],
                origin[1],
                origin[0] + size[0],
                origin[1] + size[1],
            ];
            let edges = solve::padding(&node.parts, size, 1.0);
            let place = Placed {
                position: origin,
                size,
                back: [false; 2],
                rotation: 0.0,
                scale: node.parts.scale,
                clip: UNCLIPPED,
                inner_clip: if clips { own } else { UNCLIPPED },
            };
            let node = solver.tree.get_mut(index);
            node.stale = false;
            node.below = false;
            node.place = place;
            solver.placed.push(index);
            let at = [origin[0] + edges[0], origin[1] + edges[1]];
            let space = solve::Space::closed(solve::within(size, edges));
            solver.fill(index, at, space, place);
        }
        let placed = solver.placed;
        self.follow_caret();
        self.lift = self.lift_for_keyboard();
        self.tell(model, placed);
    }

    /// What a property of an object is with what its style says of it, as `GetStyled` has
    /// it. None for what is in no interface.
    pub fn styled(&self, model: &DataModel, id: InstanceId, property: &str) -> Option<Value> {
        let node = self.tree.get(self.tree.find(id)?);
        let class = model.class_name(id).ok()?;
        let read = model.read_styled(id, &node.dress.own);
        answers::property_of(read, &class, model, property)
    }

    /// Notes that the image of an object has come: whoever draws it says so. Scripts are
    /// told by its `IsLoaded` from the next [`refresh`](Self::refresh).
    pub fn note_loaded(&mut self, id: InstanceId) {
        let Some(index) = self.tree.find(id) else {
            return;
        };
        if !self.tree.get(index).loaded {
            self.tree.get_mut(index).loaded = true;
            self.tree.moods.push(id);
        }
    }

    /// Writes what the pointer does to each object into the tree: its `GuiState`.
    fn tell_moods(&mut self, model: &mut DataModel) {
        for id in std::mem::take(&mut self.tree.moods) {
            let Some(index) = self.tree.find(id) else {
                continue;
            };
            let able = self.tree.object(index).is_some_and(|o| o.interactable);
            let node = self.tree.get_mut(index);
            if node.loaded != node.told_loaded {
                node.told_loaded = node.loaded;
                let _ = model.set_unchecked(id, "IsLoaded", Value::Bool(node.loaded));
            }
            let mood = match node.state {
                _ if !able => 3,
                State::Idle => 0,
                State::Hover => 1,
                State::Press => 2,
            };
            if node.mood != mood {
                node.mood = mood;
                let _ = model.set_unchecked(id, "GuiState", Value::enum_item("GuiState", mood));
            }
        }
    }

    /// Writes where things are into the tree.
    fn tell(&mut self, model: &mut DataModel, placed: Vec<usize>) {
        if placed.is_empty() {
            return;
        }
        let mut say = |id, name: &str, value| {
            // A class data without the property has nobody to tell.
            let _ = model.set_unchecked(id, name, value);
        };
        for index in placed {
            let node = self.tree.get(index);
            let id = node.id;
            let place = node.place;
            let before = node.told;
            let mut features: Option<Rc<str>> = None;
            if self
                .tree
                .object(index)
                .is_some_and(|o| o.kind == Kind::Path)
            {
                continue;
            }
            if before.map(|b| b.corner()) != Some(place.corner()) {
                say(id, "AbsolutePosition", Value::Vector2(place.corner()));
            }
            if before.map(|b| b.signed_size()) != Some(place.signed_size()) {
                say(id, "AbsoluteSize", Value::Vector2(place.signed_size()));
            }
            if before.map(|b| b.rotation) != Some(place.rotation) {
                let rotation = Value::Number(f64::from(place.rotation));
                say(id, "AbsoluteRotation", rotation);
            }
            if let Some(words) = &node.words {
                say(id, "TextBounds", Value::Vector2(words.layout.size));
                say(id, "TextFits", Value::Bool(words.layout.fits));
                let content = if words.placeholder {
                    Value::string("")
                } else {
                    Value::String(words.layout.content.clone())
                };
                say(id, "ContentText", content);
                if let What::Object(object) = &node.what {
                    let list = object.text.as_ref().map(|text| &text.features);
                    if list.is_some_and(|list| **list != *node.features) {
                        features = list.cloned();
                    }
                }
            }
            if let Some(list) = &features {
                let error = placewright_text::features_error(list);
                say(id, "OpenTypeFeaturesError", Value::string(error));
            }
            if let What::Object(object) = &node.what {
                if let Some(scroll) = &object.scroll {
                    let canvas = node.canvas;
                    say(id, "AbsoluteCanvasSize", Value::Vector2(canvas.canvas));
                    say(id, "AbsoluteWindowSize", Value::Vector2(canvas.window));
                    if scroll.position != canvas.position {
                        say(id, "CanvasPosition", Value::Vector2(canvas.position));
                    }
                }
            }
            let position = node.canvas.position;
            let node = self.tree.get_mut(index);
            node.told = Some(place);
            if let Some(list) = features {
                node.features = list;
            }
            if let What::Object(object) = &mut node.what {
                if let Some(scroll) = &mut object.scroll {
                    scroll.position = position;
                }
            }
        }
        for (id, page) in &self.pages.states {
            say(*id, "CurrentPage", Value::Instance(page.current));
        }
        for (id, size) in self.pages.contents.drain() {
            say(id, "AbsoluteContentSize", Value::Vector2(size));
        }
        for (id, (size, count)) in self.pages.cells.drain() {
            say(id, "AbsoluteCellSize", Value::Vector2(size));
            say(id, "AbsoluteCellCount", Value::Vector2(count));
        }
    }

    /// The interfaces to draw, in order: those in the world from the farthest, then
    /// those over the picture by their `DisplayOrder`, the engine's own in `CoreGui` over
    /// all of the game's.
    pub fn layers(&self) -> Vec<LayerLook> {
        let mut found: Vec<((bool, i64), f32, LayerLook)> = self
            .tree
            .layers
            .iter()
            .filter_map(|&index| {
                let layer = self.tree.layer(index);
                if layer.place == Where::Nowhere {
                    return None;
                }
                let order = match layer.kind {
                    LayerKind::Screen { order, .. } => (layer.core, order.saturating_add(1 << 40)),
                    _ => (false, i64::from(layer.on_top)),
                };
                let look = LayerLook {
                    index,
                    id: self.tree.get(index).id,
                    place: layer.place,
                    size: layer.size,
                    version: layer.version,
                    light_influence: layer.light_influence,
                    brightness: layer.brightness,
                    on_screen: !matches!(layer.kind, LayerKind::Surface { .. }),
                };
                Some((order, -layer.distance, look))
            })
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        found.into_iter().map(|(_, _, look)| look).collect()
    }

    /// What to draw of a layer, in order. Hidden objects are left out.
    pub fn steps(&mut self, layer: usize) -> Rc<[Step]> {
        let version = self.tree.layer(layer).version;
        if let Some((for_version, steps)) = self.steps.get(&layer) {
            if *for_version == version {
                return steps.clone();
            }
        }
        let mut steps = Vec::new();
        self.stack(layer, self.tree.layer(layer).global, &mut steps);
        let steps: Rc<[Step]> = steps.into();
        self.steps.insert(layer, (version, steps.clone()));
        steps
    }

    fn stack(&self, index: usize, global: bool, steps: &mut Vec<Step>) {
        if global {
            let mut all = Vec::new();
            self.flatten(index, &mut all);
            all.sort_by_key(|(z, _)| *z);
            for (_, step) in all {
                match step {
                    Step::Open(group) => {
                        steps.extend([step, Step::Object(group)]);
                        self.stack(group, true, steps);
                        steps.push(Step::Close(group));
                    }
                    _ => steps.push(step),
                }
            }
            return;
        }
        for child in self.showing(index, true) {
            let kind = self.tree.object(child).map(|object| object.kind);
            if kind == Some(Kind::Canvas) {
                steps.push(Step::Open(child));
            }
            steps.push(Step::Object(child));
            self.stack(child, false, steps);
            match kind {
                Some(Kind::Canvas) => steps.push(Step::Close(child)),
                Some(Kind::Scrolling) => steps.push(Step::Bars(child)),
                _ => {}
            }
        }
    }

    /// Everything showing in a node with its `ZIndex`, parents first. What is in a
    /// `CanvasGroup` is that group's own.
    fn flatten(&self, index: usize, all: &mut Vec<(i64, Step)>) {
        for child in self.showing(index, false) {
            let Some(object) = self.tree.object(child) else {
                continue;
            };
            let (z, kind) = (object.z, object.kind);
            if kind == Kind::Canvas {
                all.push((z, Step::Open(child)));
                continue;
            }
            all.push((z, Step::Object(child)));
            self.flatten(child, all);
            if kind == Kind::Scrolling {
                all.push((z, Step::Bars(child)));
            }
        }
    }

    fn showing(&self, index: usize, by_z: bool) -> Vec<usize> {
        let mut found: Vec<(i64, usize)> = self
            .tree
            .objects_in(index)
            .into_iter()
            .filter_map(|(child, _)| {
                let object = self.tree.object(child)?;
                object.visible.then_some((object.z, child))
            })
            .collect();
        if by_z {
            found.sort_by_key(|(z, _)| *z);
        }
        found.into_iter().map(|(_, child)| child).collect()
    }

    /// How an object is to be drawn. `None` if the number names none.
    pub fn look(&self, index: usize) -> Option<Look<'_>> {
        let node = self.tree.get(index);
        let object = self.tree.object(index)?;
        let edges = solve::padding(&node.parts, node.place.size, node.place.scale);
        let inside = solve::within(node.place.size, edges);
        let at = node.place.position;
        Some(Look {
            id: node.id,
            object,
            parts: &node.parts,
            place: node.place,
            canvas: node.canvas,
            words: node.words.as_ref().map(|words| &*words.layout),
            placeholder: node.words.as_ref().is_some_and(|words| words.placeholder),
            words_box: [
                at[0] + edges[0] - node.shift,
                at[1] + edges[1],
                inside[0],
                inside[1],
            ],
            state: node.state,
            caret: self.caret_look(index),
        })
    }

    /// Where the bars of a scrolling frame are: the one across and the one down. One
    /// with nothing to scroll does not show.
    pub fn bars(&self, index: usize) -> [Option<Bar>; 2] {
        let node = self.tree.get(index);
        let Some(scroll) = self.tree.object(index).and_then(|o| o.scroll.as_deref()) else {
            return [None; 2];
        };
        let bar = scroll.bar * node.place.scale;
        let at = node.place.position;
        let size = node.place.size;
        let canvas = node.canvas;
        let reach = canvas.reach();
        let shows = [0, 1]
            .map(|axis| reach[axis] > 0.01 && scroll.ways[axis] && scroll.enabled && bar > 0.0);
        [0, 1].map(|axis| {
            if !shows[axis] {
                return None;
            }
            // The two do not cross: the one across stops short of the one down.
            let other = if shows[1 - axis] { bar } else { 0.0 };
            let length = (size[axis] - other).max(0.0);
            let thumb = (length * canvas.window[axis] / canvas.canvas[axis])
                .max(bar.min(length))
                .min(length);
            let start = (length - thumb) * canvas.position[axis] / reach[axis];
            let mut track = [0.0; 4];
            let left = axis == 0 && scroll.bar_left && shows[1];
            let first = at[axis] + if left { other } else { 0.0 };
            track[axis] = first;
            track[axis + 2] = first + length;
            let side = 1 - axis;
            let edge = if axis == 1 && scroll.bar_left {
                at[0]
            } else {
                at[side] + size[side] - bar
            };
            track[side] = edge;
            track[side + 2] = edge + bar;
            let mut held = track;
            held[axis] = first + start;
            held[axis + 2] = first + start + thumb;
            Some(Bar { track, thumb: held })
        })
    }

    /// Whether a button that asks for the mouse is showing.
    pub fn frees_mouse(&mut self) -> bool {
        self.layers().iter().any(|layer| {
            self.steps(layer.index).iter().any(|step| {
                matches!(step, Step::Object(index)
                    if self.tree.object(*index).is_some_and(|object| object.modal))
            })
        })
    }

    /// The objects under a point of the screen, counted from below the top bar, the
    /// uppermost first: `PlayerGui:GetGuiObjectsAtPosition`.
    pub fn at(&mut self, point: [f32; 2]) -> Vec<InstanceId> {
        let pixel = [point[0], point[1] + INSET];
        let found = self.under(pixel, &|_, _| None);
        found.into_iter().map(|target| target.id).collect()
    }
}
