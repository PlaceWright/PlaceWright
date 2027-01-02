//! The part of the instance tree an interface is made of, kept beside the tree and
//! brought up to date from its journal of changes.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use placewright_core::value::UDim2;
use placewright_core::{DataModel, InstanceId, Reader, TreeChange};
use placewright_text::TextLayout;

use crate::ease::Moves;
use crate::sheets::Dress;
use crate::solve::{Measured, Offer};
use crate::style::{kind_of, Kind, Layout, Object, Parts};
use crate::wardrobe::Wardrobe;

/// Where something is, in its layer's pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    /// The top left corner before it is turned about its centre.
    pub position: [f32; 2],
    pub size: [f32; 2],
    /// The sides whose `Size` is negative, so that they go left or up from the corner
    /// scripts are told of.
    pub back: [bool; 2],
    /// Degrees clockwise.
    pub rotation: f32,
    /// How much larger than its pixels say everything in it is, from `UIScale`.
    pub scale: f32,
    /// What of it shows: left, top, right, bottom. Not turned.
    pub clip: [f32; 4],
    /// What of its children shows.
    pub inner_clip: [f32; 4],
}

impl Placed {
    pub fn centre(&self) -> [f32; 2] {
        [
            self.position[0] + self.size[0] / 2.0,
            self.position[1] + self.size[1] / 2.0,
        ]
    }

    /// The corner its size goes from: `AbsolutePosition`.
    pub fn corner(&self) -> [f32; 2] {
        [0, 1].map(|axis| {
            if self.back[axis] {
                self.position[axis] + self.size[axis]
            } else {
                self.position[axis]
            }
        })
    }

    /// Its size with its sign: `AbsoluteSize`.
    pub fn signed_size(&self) -> [f32; 2] {
        [0, 1].map(|axis| {
            if self.back[axis] {
                -self.size[axis]
            } else {
                self.size[axis]
            }
        })
    }
}

/// How a `ScrollingFrame`'s canvas lies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Canvas {
    /// The window the canvas is seen through, from the frame's corner.
    pub window: [f32; 2],
    /// How far from the frame's left the window starts: the width of a bar on the left.
    pub left: f32,
    pub canvas: [f32; 2],
    pub position: [f32; 2],
    /// How far a finger has drawn it past its ends.
    pub stretch: [f32; 2],
}

impl Canvas {
    /// How far the canvas can be scrolled.
    pub fn reach(&self) -> [f32; 2] {
        [0, 1].map(|axis| (self.canvas[axis] - self.window[axis]).max(0.0))
    }
}

/// Which way a layer of the interface faces the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Where {
    /// Over the picture, its pixel (0, 0) at `offset`.
    Screen { offset: [f32; 2] },
    /// In the world: pixel (x, y) is at `origin + x * right + y * down`.
    World {
        origin: [f32; 3],
        right: [f32; 3],
        down: [f32; 3],
        on_top: bool,
    },
    /// Not to be seen now.
    Nowhere,
}

/// What kind of `LayerCollector` one is, with what its kind says.
#[derive(Clone, Debug)]
pub(crate) enum LayerKind {
    Screen {
        insets: u32,
        order: i64,
    },
    Billboard {
        size: UDim2,
        size_offset: [f32; 2],
        studs: [f32; 3],
        studs_world: [f32; 3],
        extents: [f32; 3],
        extents_world: [f32; 3],
        nearest: f32,
        farthest: f32,
        /// The steps `CurrentDistance` goes in.
        step: f32,
        hidden_from: Option<InstanceId>,
    },
    Surface {
        face: u32,
        canvas: [f32; 2],
        pixels_per_stud: Option<f32>,
        z_offset: f32,
        /// How near the character is when a click is the interface's and not the held
        /// tool's.
        punch: f32,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub kind: LayerKind,
    /// Whether it is the engine's own, in `CoreGui`.
    pub core: bool,
    pub enabled: bool,
    pub global: bool,
    pub adornee: Option<InstanceId>,
    pub on_top: bool,
    pub max_distance: f32,
    pub active: bool,
    pub light_influence: f32,
    pub brightness: f32,
    pub clips: bool,
    pub size: [f32; 2],
    pub place: Where,
    /// How far from the camera a layer in the world is, in studs.
    pub distance: f32,
    /// Whether a click on it is the held tool's.
    pub yields: bool,
    /// Rises whenever something in the layer looks different.
    pub version: u64,
}

impl Layer {
    fn read(read: Reader<'_>) -> Layer {
        let kind = if read.is("BillboardGui") {
            LayerKind::Billboard {
                size: read.udim2("Size").unwrap_or_default(),
                size_offset: read.pair("SizeOffset").unwrap_or_default(),
                studs: read.vector("StudsOffset").unwrap_or_default(),
                studs_world: read.vector("StudsOffsetWorldSpace").unwrap_or_default(),
                extents: read.vector("ExtentsOffset").unwrap_or_default(),
                extents_world: read.vector("ExtentsOffsetWorldSpace").unwrap_or_default(),
                nearest: read.number_or_infinite("DistanceLowerLimit", 0.0),
                farthest: read.number_or_infinite("DistanceUpperLimit", -1.0),
                step: read.number_or_infinite("DistanceStep", 0.0),
                hidden_from: read.instance("PlayerToHideFrom"),
            }
        } else if read.is("SurfaceGuiBase") {
            LayerKind::Surface {
                face: read.item("Face", 0),
                canvas: read.pair("CanvasSize").unwrap_or_default(),
                pixels_per_stud: (read.item("SizingMode", 0) == 1)
                    .then(|| read.number("PixelsPerStud", 50.0).max(0.1)),
                z_offset: read.number("ZOffset", 0.0),
                punch: read.number_or_infinite("ToolPunchThroughDistance", 0.0),
            }
        } else {
            LayerKind::Screen {
                insets: read.item("ScreenInsets", 0),
                order: read.whole("DisplayOrder", 0),
            }
        };
        let in_world = !matches!(kind, LayerKind::Screen { .. });
        Layer {
            core: false,
            enabled: read.flag("Enabled", true),
            global: read.item("ZIndexBehavior", 0) == 0,
            adornee: read.instance("Adornee"),
            on_top: in_world && read.flag("AlwaysOnTop", false),
            max_distance: read.number_or_infinite("MaxDistance", f32::INFINITY),
            active: read.flag("Active", true),
            light_influence: if in_world {
                read.number_or_infinite("LightInfluence", 0.0)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            },
            brightness: if in_world {
                read.number_or_infinite("Brightness", 1.0).max(0.0)
            } else {
                1.0
            },
            clips: in_world && read.flag("ClipsDescendants", false),
            kind,
            size: [0.0; 2],
            place: Where::Nowhere,
            distance: 0.0,
            yields: false,
            version: 0,
        }
    }
}

pub(crate) enum What {
    Layer(Box<Layer>),
    Object(Box<Object>),
    /// A `UIStroke`, a `UIListLayout` and the like: it is read as part of its owner.
    Component,
    /// A folder or a script: what is in it lies as if it were not there.
    Passage,
    /// A part or a model that a `ViewportFrame` shows, or its camera: nothing in it is
    /// of the interface.
    World,
}

/// How a button looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Hover,
    Press,
}

/// What the text of an object was last laid out from, and what came of it.
pub(crate) struct Words {
    pub bounds: [f32; 2],
    pub scale: f32,
    pub generation: u64,
    pub placeholder: bool,
    pub layout: Rc<TextLayout>,
}

/// An object, and where its box is in its parent's.
pub(crate) type Item = (usize, [f32; 2], [f32; 2]);

pub(crate) struct Node {
    pub id: InstanceId,
    pub parent: Option<usize>,
    /// The layer it is in; itself for a layer.
    pub layer: usize,
    pub children: Vec<usize>,
    pub what: What,
    pub parts: Parts,
    /// What a style makes of it.
    pub dress: Dress,
    /// Whether a style was asked what it makes of it yet.
    pub dressed: bool,
    /// Whether it must be placed again, and whether something in it must.
    pub stale: bool,
    pub below: bool,
    /// How large it is in what it was offered, at a scale, and the last answer given.
    pub measured: Vec<(Offer, f32, Measured)>,
    pub settled: Measured,
    /// Where it was last put: its box in its parent's space, turned and clipped as its
    /// parent said.
    pub inputs: Option<crate::solve::Inputs>,
    pub place: Placed,
    pub canvas: Canvas,
    /// Where a table put the cells of this row.
    pub cells: Option<Vec<Item>>,
    pub words: Option<Words>,
    /// How far left a text box's words are moved so that its caret shows.
    pub shift: f32,
    pub state: State,
    /// How far a scrolling frame's canvas is drawn past its ends.
    pub stretch: [f32; 2],
    /// The `GuiState` scripts were last told.
    pub mood: u32,
    /// Whether its image has come, and whether scripts were told so.
    pub loaded: bool,
    pub told_loaded: bool,
    /// The list of OpenType features they were last told of.
    pub features: Rc<str>,
    /// Where scripts were last told it is.
    pub told: Option<Placed>,
    /// Whether it and what is in it are translated, and the table it names for that.
    pub localised: (bool, Option<InstanceId>),
    /// Its words in the player's language, if they are in a table.
    pub translated: Option<Rc<str>>,
}

/// Every layer and what is in it.
#[derive(Default)]
pub(crate) struct Tree {
    nodes: Vec<Option<Node>>,
    free: Vec<usize>,
    by_id: HashMap<InstanceId, usize>,
    /// The layers, in the order they came.
    pub layers: Vec<usize>,
    /// What layers may be in: the player's `PlayerGui`, the `Workspace` and `CoreGui`.
    pub places: Vec<InstanceId>,
    /// The last of those, whose layers are over every other of the screen.
    pub core: Option<InstanceId>,
    /// The last version given to a layer. No two are ever given the same.
    versions: u64,
    /// What may have another `GuiState` than scripts were told.
    pub moods: Vec<InstanceId>,
    /// The detectors a script may have moved, and how far each had moved until then.
    pub nudged: Vec<(InstanceId, UDim2, f32)>,
    /// The style sheets, and what is to be dressed by them.
    pub wardrobe: Wardrobe,
    /// What styles are changing over time.
    pub eases: Moves,
    /// The objects a style says something else of, and of which stored properties.
    pub restyled: Vec<(InstanceId, BTreeSet<Rc<str>>)>,
    /// The orders scripts put the objects of layouts in, by layout.
    pub orders: HashMap<InstanceId, Vec<InstanceId>>,
    /// The objects whose words are still to be looked for in the tables.
    pub untranslated: Vec<InstanceId>,
}

/// Whether an object of the interface is translated, and by which table.
fn localised(read: Reader<'_>) -> (bool, Option<InstanceId>) {
    let table = read.instance("RootLocalizationTable");
    (read.flag("AutoLocalize", true), table)
}

/// The properties of an object that change how it looks and not where anything is.
fn only_looks(property: &str) -> bool {
    matches!(
        property,
        "BackgroundColor3"
            | "BackgroundTransparency"
            | "BorderColor3"
            | "BorderMode"
            | "BorderSizePixel"
            | "TextColor3"
            | "TextTransparency"
            | "TextStrokeColor3"
            | "TextStrokeTransparency"
            | "PlaceholderColor3"
            | "ImageContent"
            | "HoverImageContent"
            | "PressedImageContent"
            | "ImageColor3"
            | "ImageTransparency"
            | "ImageRectOffset"
            | "ImageRectSize"
            | "VideoColor3"
            | "VideoTransparency"
            | "VideoRectOffset"
            | "VideoRectSize"
            | "ScaleType"
            | "SliceCenter"
            | "SliceScale"
            | "TileSize"
            | "ResampleMode"
            | "ScrollBarImageColor3"
            | "ScrollBarImageTransparency"
            | "GroupColor3"
            | "GroupTransparency"
            | "Active"
            | "Sink"
            | "InputSink"
            | "Draggable"
            | "ElasticBehavior"
            | "HoverHapticEffect"
            | "PressHapticEffect"
            | "Interactable"
            | "AutoButtonColor"
            | "Modal"
            | "ZIndex"
            | "ClearTextOnFocus"
            | "TextEditable"
            | "TopImageContent"
            | "MidImageContent"
            | "BottomImageContent"
            | "Selected"
            | "Color3"
            | "Thickness"
            | "Transparency"
            | "Closed"
            | "PropertiesSerialize"
    )
}

/// The properties of a `ViewportFrame` that change only the picture in it, which is no
/// part of the interface.
fn only_in_view(property: &str) -> bool {
    matches!(
        property,
        "Ambient"
            | "LightColor"
            | "LightDirection"
            | "CurrentCamera"
            | "CameraCFrame"
            | "CameraFieldOfView"
    )
}

/// The properties of a `VideoFrame` that change only its picture and its sound.
fn only_in_video(property: &str) -> bool {
    matches!(
        property,
        "IsLoaded"
            | "Looped"
            | "Playing"
            | "Resolution"
            | "RollOffMaxDistance"
            | "RollOffMinDistance"
            | "RollOffMode"
            | "TimeLength"
            | "TimePosition"
            | "VideoContent"
            | "Volume"
    )
}

/// The components that change how their owner looks and not where anything is.
fn only_looks_component(class: &str) -> bool {
    matches!(class, "UICorner" | "UIStroke" | "UIGradient" | "UIShadow")
}

impl Tree {
    pub fn get(&self, index: usize) -> &Node {
        match self.nodes.get(index) {
            Some(Some(node)) => node,
            _ => unreachable!("a node is asked for only while it is in the tree"),
        }
    }

    /// The node of a number that may no longer be in the tree.
    pub fn held(&self, index: usize) -> Option<&Node> {
        self.nodes.get(index)?.as_ref()
    }

    pub fn get_mut(&mut self, index: usize) -> &mut Node {
        match self.nodes.get_mut(index) {
            Some(Some(node)) => node,
            _ => unreachable!("a node is asked for only while it is in the tree"),
        }
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Lays out again the text that waited for a font.
    pub fn fonts_came(&mut self) {
        for index in 0..self.nodes.len() {
            let waits = matches!(self.nodes.get(index), Some(Some(node))
                if node.words.as_ref().is_some_and(|words| words.layout.pending));
            if waits {
                self.get_mut(index).words = None;
                self.disturb(index);
            }
        }
    }

    pub fn find(&self, id: InstanceId) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    pub fn object(&self, index: usize) -> Option<&Object> {
        match &self.get(index).what {
            What::Object(object) => Some(object),
            _ => None,
        }
    }

    pub fn layer(&self, index: usize) -> &Layer {
        match &self.get(index).what {
            What::Layer(layer) => layer,
            _ => unreachable!("a layer's number names a layer"),
        }
    }

    pub fn layer_mut(&mut self, index: usize) -> &mut Layer {
        match &mut self.get_mut(index).what {
            What::Layer(layer) => layer,
            _ => unreachable!("a layer's number names a layer"),
        }
    }

    /// The objects right in a node, and whether each is in it without a folder between.
    pub fn objects_in(&self, index: usize) -> Vec<(usize, bool)> {
        let mut found = Vec::new();
        self.gather(index, true, &mut found);
        found
    }

    fn gather(&self, index: usize, direct: bool, found: &mut Vec<(usize, bool)>) {
        for &child in &self.get(index).children {
            match self.get(child).what {
                // A layout has no part in where a path is.
                What::Object(ref object) => {
                    found.push((child, direct && object.kind != Kind::Path));
                }
                What::Passage => self.gather(child, false, found),
                _ => {}
            }
        }
    }

    /// The nearest object or layer a node is in.
    pub fn owner(&self, index: usize) -> Option<usize> {
        let mut at = self.get(index).parent;
        while let Some(up) = at {
            if matches!(self.get(up).what, What::Object(_) | What::Layer(_)) {
                return Some(up);
            }
            at = self.get(up).parent;
        }
        None
    }

    /// Says a node's layer looks different.
    pub fn repaint(&mut self, index: usize) {
        let layer = self.get(index).layer;
        self.versions += 1;
        self.layer_mut(layer).version = self.versions;
    }

    /// Which of two objects of a layout comes first.
    pub fn in_order(&self, layout: InstanceId, rule: &Layout, a: usize, b: usize) -> Ordering {
        let (Some(one), Some(other)) = (self.object(a), self.object(b)) else {
            return Ordering::Equal;
        };
        if rule.by_name {
            return one.name.cmp(&other.name);
        }
        match self.orders.get(&layout).filter(|_| rule.custom) {
            Some(order) => {
                let place = |index: usize| {
                    let id = self.get(index).id;
                    let at = order.iter().position(|own| *own == id);
                    at.unwrap_or(order.len())
                };
                place(a).cmp(&place(b))
            }
            None => one.layout_order.cmp(&other.layout_order),
        }
    }

    /// Says a node must be placed again, and so may everything round it.
    pub fn disturb(&mut self, index: usize) {
        self.repaint(index);
        let node = self.get_mut(index);
        node.stale = true;
        node.measured.clear();
        let mut at = node.parent;
        while let Some(up) = at {
            let node = self.get_mut(up);
            node.below = true;
            node.measured.clear();
            at = node.parent;
        }
    }

    fn add(&mut self, model: &DataModel, id: InstanceId, parent: Option<usize>) -> usize {
        let read = model.read(id);
        let what = if parent.is_none() {
            What::Layer(Box::new(Layer::read(read)))
        } else if let Some(kind) = kind_of(read) {
            What::Object(Box::new(Object::read(read, kind)))
        } else if read.is("UIBase") {
            What::Component
        } else if ["PVInstance", "Camera", "Sky"]
            .iter()
            .any(|class| read.is(class))
        {
            What::World
        } else {
            What::Passage
        };
        let inner = match what {
            What::World => Vec::new(),
            _ => model.children(id).unwrap_or_default(),
        };
        let parts = match what {
            What::Layer(_) | What::Object(_) => {
                Parts::read(model, id, &Dress::default(), &|_| None)
            }
            _ => Parts::default(),
        };
        let index = self.free.pop().unwrap_or(self.nodes.len());
        let layer = parent.map_or(index, |parent| self.get(parent).layer);
        let node = Node {
            id,
            parent,
            layer,
            children: Vec::new(),
            what,
            parts,
            dress: Dress::default(),
            dressed: false,
            stale: true,
            below: true,
            measured: Vec::new(),
            settled: Measured::default(),
            inputs: None,
            place: Placed::default(),
            canvas: Canvas::default(),
            cells: None,
            words: None,
            shift: 0.0,
            state: State::Idle,
            stretch: [0.0; 2],
            mood: 0,
            loaded: false,
            told_loaded: false,
            features: "".into(),
            told: None,
            localised: localised(read),
            translated: None,
        };
        self.untranslated.push(id);
        if index == self.nodes.len() {
            self.nodes.push(Some(node));
        } else if let Some(slot) = self.nodes.get_mut(index) {
            *slot = Some(node);
        }
        self.by_id.insert(id, index);
        if self
            .object(index)
            .is_some_and(|object| !object.interactable)
        {
            self.moods.push(id);
        }
        if parent.is_none() {
            self.repaint(index);
        }
        for child in inner {
            if !self.by_id.contains_key(&child) {
                let child = self.add(model, child, Some(index));
                self.get_mut(index).children.push(child);
            }
        }
        index
    }

    /// Takes a node and all in it out.
    fn remove(&mut self, index: usize) {
        if let Some(parent) = self.get(index).parent {
            self.disturb(parent);
            self.get_mut(parent).children.retain(|c| *c != index);
        }
        self.layers.retain(|layer| *layer != index);
        let mut stack = vec![index];
        while let Some(index) = stack.pop() {
            if let Some(node) = self.nodes.get_mut(index).and_then(Option::take) {
                self.by_id.remove(&node.id);
                self.free.push(index);
                stack.extend(node.children);
            }
        }
    }

    fn is_placed(&self, model: &DataModel, id: InstanceId) -> bool {
        self.place_of(model, id).is_some()
    }

    /// Which of the places of layers a layer is in, if it shows there.
    fn place_of(&self, model: &DataModel, id: InstanceId) -> Option<InstanceId> {
        let mut at = model.parent(id).ok().flatten();
        while let Some(up) = at {
            if self.places.contains(&up) {
                return Some(up);
            }
            // One in another shows nothing, nor does one in what a viewport shows.
            if model.is_a(up, "LayerCollector") == Ok(true) {
                return None;
            }
            at = model.parent(up).ok().flatten();
        }
        None
    }

    /// Takes in every layer at or under an instance that is where layers show.
    pub fn take_in(&mut self, model: &DataModel, id: InstanceId) {
        let collects = |id| model.is_a(id, "LayerCollector").unwrap_or(false);
        let mut stack = vec![id];
        while let Some(id) = stack.pop() {
            if collects(id) {
                let place = self.place_of(model, id);
                if !self.by_id.contains_key(&id) && place.is_some() {
                    let layer = self.add(model, id, None);
                    self.layer_mut(layer).core = place == self.core;
                    self.layers.push(layer);
                }
                continue;
            }
            stack.extend(model.children(id).unwrap_or_default().into_iter().rev());
        }
    }

    /// Brings the nodes up to date with what changed in the tree.
    pub fn follow(&mut self, model: &DataModel, changes: Vec<TreeChange>) {
        let mut moved = false;
        for change in changes {
            match change {
                TreeChange::Property { id, property } => {
                    self.wardrobe.property_changed(model, id, &property);
                    if let Some(index) = self.find(id) {
                        self.changed(model, index, &property);
                    }
                }
                TreeChange::Parent { id, .. } => {
                    moved = true;
                    self.wardrobe.moved(model, id);
                    self.moved(model, id);
                }
            }
        }
        if moved {
            for layer in self.layers.clone() {
                if !self.is_placed(model, self.get(layer).id) {
                    self.remove(layer);
                }
            }
        }
    }

    fn moved(&mut self, model: &DataModel, id: InstanceId) {
        if let Some(index) = self.find(id) {
            self.reread_owner(model, index);
            self.remove(index);
        }
        if !model.contains(id) {
            return;
        }
        let Ok(Some(parent)) = model.parent(id) else {
            return;
        };
        if let Some(parent) = self.find(parent) {
            if matches!(self.get(parent).what, What::World) {
                return;
            }
            let index = self.add(model, id, Some(parent));
            self.get_mut(parent).children.push(index);
            self.disturb(index);
            self.reread_owner(model, index);
        } else {
            self.take_in(model, id);
        }
    }

    /// If the node is a component, reads again what the components of its owner say.
    fn reread_owner(&mut self, model: &DataModel, index: usize) {
        if !matches!(self.get(index).what, What::Component) {
            return;
        }
        if let Some(owner) = self.owner(index) {
            self.reread_parts(model, owner);
            self.disturb(owner);
        }
    }

    pub(crate) fn reread_parts(&mut self, model: &DataModel, index: usize) {
        let node = self.get(index);
        if matches!(node.what, What::Object(_) | What::Layer(_)) {
            let styled = |id| Some(&self.get(self.find(id)?).dress);
            let parts = Parts::read(model, node.id, &node.dress, &styled);
            self.get_mut(index).parts = parts;
        }
    }

    /// The table an object's words are looked for in first, or `None` if they are not to
    /// be translated.
    pub fn localised(&self, index: usize) -> Option<Option<InstanceId>> {
        let mut table = None;
        let mut at = Some(index);
        while let Some(index) = at {
            let node = self.get(index);
            let (is, own) = node.localised;
            if !is {
                return None;
            }
            table = table.or(own);
            at = node.parent;
        }
        Some(table)
    }

    /// Has the words of a node and of all in it looked for again.
    pub fn translate_again(&mut self, index: usize) {
        let mut stack = vec![index];
        while let Some(index) = stack.pop() {
            let node = self.get(index);
            stack.extend(&node.children);
            let id = node.id;
            self.untranslated.push(id);
        }
    }

    pub(crate) fn changed(&mut self, model: &DataModel, index: usize, property: &str) {
        match property {
            "Text" | "PlaceholderText" => {
                let id = self.get(index).id;
                self.untranslated.push(id);
            }
            "AutoLocalize" | "RootLocalizationTable" | "Name" => {
                let read = model.read(self.get(index).id);
                self.get_mut(index).localised = localised(read);
                self.translate_again(index);
            }
            _ => {}
        }
        let node = self.get_mut(index);
        let id = node.id;
        let read = model.read_styled(id, &node.dress.own);
        match &mut node.what {
            What::Layer(layer) => {
                let new = Layer::read(read);
                **layer = Layer {
                    core: layer.core,
                    size: layer.size,
                    place: layer.place,
                    distance: layer.distance,
                    yields: layer.yields,
                    version: layer.version,
                    ..new
                };
                self.disturb(index);
            }
            What::Object(object) => {
                let only_shown = match object.kind {
                    Kind::Viewport => only_in_view(property),
                    Kind::Video => only_in_video(property),
                    _ => false,
                };
                if only_shown {
                    return;
                }
                **object = Object::read(read, object.kind);
                if property == "ImageContent" {
                    node.loaded = false;
                    self.moods.push(id);
                }
                if property == "Interactable" {
                    self.moods.push(id);
                }
                if only_looks(property) {
                    self.repaint(index);
                } else {
                    if property == "Style" {
                        self.reread_parts(model, index);
                    }
                    if !matches!(property, "Position" | "Size" | "AnchorPoint" | "Rotation") {
                        self.get_mut(index).words = None;
                    }
                    self.disturb(index);
                }
            }
            What::Component => {
                let Some(owner) = self.owner(index) else {
                    return;
                };
                let before = self.get(owner).parts.drag.clone();
                self.reread_parts(model, owner);
                let class = model.class_name(id).ok();
                if class.as_deref() == Some("UIDragDetector") {
                    if let Some(before) = before.filter(|before| before.id == id) {
                        if matches!(property, "DragUDim2" | "DragRotation") {
                            self.nudged.push((id, before.moved, before.turned));
                        }
                    }
                    return;
                }
                if class.is_some_and(|class| only_looks_component(&class)) {
                    self.repaint(owner);
                } else {
                    self.get_mut(owner).words = None;
                    self.disturb(owner);
                }
            }
            What::Passage | What::World => {}
        }
    }
}
