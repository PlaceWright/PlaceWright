//! What the tree's instances say of how an interface looks, read once into plain
//! structs and kept until a property changes.

use std::rc::Rc;

use placewright_core::value::{FontStyle, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Reader, Value};
use placewright_text::{Align, Direction, Face, Truncate};

use crate::entry::{ReturnKey, TextKind};
use crate::path::PathStyle;
use crate::sheets::{Dress, Made};

/// A colour as red, green and blue, each from 0 to 1.
pub type Colour = [f32; 3];

/// Which class of GUI object one is, as far as drawing and input tell them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Frame,
    Scrolling,
    Canvas,
    Label,
    Button,
    Box,
    /// It shows a world of its own.
    Viewport,
    /// It shows a video.
    Video,
    /// It shows the video of the player wired to it.
    Display,
    /// A `Path2D`: a line over the whole of what it is in, which the pointer goes
    /// through.
    Path,
}

/// The properties every GUI object has, and those of its own class.
#[derive(Clone, Debug)]
pub struct Object {
    pub kind: Kind,
    pub anchor: [f32; 2],
    pub automatic: [bool; 2],
    pub background: Colour,
    pub background_transparency: f32,
    pub border: Colour,
    pub border_mode: u32,
    pub border_pixels: f32,
    pub clips: bool,
    pub active: bool,
    /// How much of the input over it stops at it, besides what `Active` says.
    pub sink: Sink,
    pub interactable: bool,
    /// The older way to let a pointer drag it: `Draggable`.
    pub draggable: bool,
    pub layout_order: i64,
    pub position: UDim2,
    pub rotation: f32,
    pub size: UDim2,
    pub size_constraint: u32,
    pub visible: bool,
    pub z: i64,
    pub name: Rc<str>,
    /// Whether a button darkens itself under the pointer.
    pub colours_itself: bool,
    /// Whether it is a button that frees the mouse while it shows.
    pub modal: bool,
    /// What a button makes a gamepad play as the pointer comes onto it, and as it is
    /// pressed.
    pub haptics: [Option<InstanceId>; 2],
    pub text: Option<Box<TextStyle>>,
    pub image: Option<Box<ImageStyle>>,
    pub scroll: Option<Box<ScrollStyle>>,
    /// A `CanvasGroup`'s colour and transparency.
    pub group: Option<(Colour, f32)>,
    /// A `ViewportFrame`'s `ImageColor3` and `ImageTransparency`.
    pub view: Option<(Colour, f32)>,
    pub path: Option<Box<PathStyle>>,
    /// The number of a ready-made look in place of its own background and border:
    /// `Frame.Style` or `GuiButton.Style`. 0 is none.
    pub preset: u32,
    /// Whether a button with such a look shows that it is chosen.
    pub selected: bool,
}

/// How much of the input over an object stops at it: `InputSink`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sink {
    #[default]
    None,
    /// The presses of a mouse button or a finger.
    Press,
    All,
}

#[derive(Clone, Debug)]
pub struct TextStyle {
    pub text: Rc<str>,
    pub face: Face,
    pub rich: bool,
    pub size: f32,
    pub scaled: bool,
    pub wrapped: bool,
    pub line_height: f32,
    pub truncate: Truncate,
    pub x_align: Align,
    pub y_align: Align,
    pub direction: Direction,
    pub features: Rc<str>,
    pub max_graphemes: Option<usize>,
    pub colour: Colour,
    pub transparency: f32,
    pub stroke: Colour,
    pub stroke_transparency: f32,
    /// What a `TextBox` has besides.
    pub typing: Option<Typing>,
}

#[derive(Clone, Debug)]
pub struct Typing {
    pub placeholder: Rc<str>,
    pub placeholder_colour: Colour,
    pub multi_line: bool,
    pub clears: bool,
    pub kind: TextKind,
    pub return_key: ReturnKey,
    pub editable: bool,
}

#[derive(Clone, Debug)]
pub struct ImageStyle {
    pub image: Option<Rc<str>>,
    pub hover: Option<Rc<str>>,
    pub pressed: Option<Rc<str>>,
    pub colour: Colour,
    pub transparency: f32,
    pub rect_offset: [f32; 2],
    pub rect_size: [f32; 2],
    pub scale_type: u32,
    pub slice: [f32; 4],
    pub slice_scale: f32,
    pub tile: UDim2,
    pub pixelated: bool,
}

#[derive(Clone, Debug)]
pub struct ScrollStyle {
    pub canvas: UDim2,
    pub automatic: [bool; 2],
    pub position: [f32; 2],
    pub bar: f32,
    pub bar_colour: Colour,
    pub bar_transparency: f32,
    /// Whether it scrolls across, and down.
    pub ways: [bool; 2],
    pub enabled: bool,
    /// How the bar across and the bar down take room: 0 none, 1 when shown, 2 always.
    pub insets: [u32; 2],
    pub bar_left: bool,
    /// When a finger may draw the canvas past its ends: while there is something to
    /// scroll, always or never.
    pub elastic: u32,
    /// The images of a thumb's start, middle and end. None is drawn plain.
    pub images: [ThumbImage; 3],
}

/// What a part of a scroll bar's thumb is drawn with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbImage {
    /// The image Roblox gives every frame, which is not a game's own.
    Usual,
    Empty,
    Own(Rc<str>),
}

fn axes(automatic: u32) -> [bool; 2] {
    [
        automatic == 1 || automatic == 3,
        automatic == 2 || automatic == 3,
    ]
}

/// The class an instance's look is of, if it is a GUI object.
pub(crate) fn kind_of(read: Reader<'_>) -> Option<Kind> {
    if read.is("Path2D") {
        return Some(Kind::Path);
    }
    if !read.is("GuiObject") {
        return None;
    }
    Some(if read.is("ScrollingFrame") {
        Kind::Scrolling
    } else if read.is("CanvasGroup") {
        Kind::Canvas
    } else if read.is("GuiButton") {
        Kind::Button
    } else if read.is("TextBox") {
        Kind::Box
    } else if read.is("GuiLabel") {
        Kind::Label
    } else if read.is("ViewportFrame") {
        Kind::Viewport
    } else if read.is("VideoFrame") {
        Kind::Video
    } else if read.is("VideoDisplay") {
        Kind::Display
    } else {
        Kind::Frame
    })
}

impl Object {
    pub(crate) fn read(read: Reader<'_>, kind: Kind) -> Object {
        let mut object = Object::read_own(read, kind);
        if kind == Kind::Path {
            // It has no box: its points are in that of what it is in.
            let whole = UDim {
                scale: 1.0,
                offset: 0,
            };
            object.size = UDim2 { x: whole, y: whole };
            object.background_transparency = 1.0;
            object.path = Some(Box::new(PathStyle::read(read)));
        }
        object
    }

    fn read_own(read: Reader<'_>, kind: Kind) -> Object {
        let takes = matches!(kind, Kind::Button | Kind::Box | Kind::Scrolling);
        Object {
            kind,
            anchor: read.pair("AnchorPoint").unwrap_or_default(),
            automatic: axes(read.item("AutomaticSize", 0)),
            background: read.color("BackgroundColor3", [1.0; 3]),
            background_transparency: read.number_or_infinite("BackgroundTransparency", 0.0),
            border: read.color("BorderColor3", [1.0; 3]),
            border_mode: read.item("BorderMode", 0),
            border_pixels: read.number_or_infinite("BorderSizePixel", 0.0).max(0.0),
            clips: kind == Kind::Canvas || read.flag("ClipsDescendants", false),
            active: read.flag("Active", takes),
            sink: match read.item("Sink", u32::from(kind == Kind::Button)) {
                0 => Sink::None,
                1 => Sink::Press,
                _ => Sink::All,
            },
            interactable: read.flag("Interactable", true),
            draggable: read.flag("Draggable", false),
            layout_order: read.whole("LayoutOrder", 0),
            position: read.udim2("Position").unwrap_or_default(),
            rotation: read.number("Rotation", 0.0),
            size: read.udim2("Size").unwrap_or_default(),
            size_constraint: read.item("SizeConstraint", 0),
            visible: read.flag("Visible", true),
            z: read.whole("ZIndex", 1),
            name: read.model.name(read.id).unwrap_or_else(|_| "".into()),
            colours_itself: kind == Kind::Button && read.flag("AutoButtonColor", true),
            modal: kind == Kind::Button && read.flag("Modal", false),
            haptics: ["HoverHapticEffect", "PressHapticEffect"]
                .map(|name| read.instance(name).filter(|_| kind == Kind::Button)),
            text: (read.is("TextLabel") || read.is("TextButton") || kind == Kind::Box)
                .then(|| Box::new(TextStyle::read(read, kind))),
            image: if read.is("ImageLabel") || read.is("ImageButton") {
                Some(Box::new(ImageStyle::read(read, kind)))
            } else {
                (kind == Kind::Display).then(|| Box::new(ImageStyle::of_display(read)))
            },
            scroll: (kind == Kind::Scrolling).then(|| Box::new(ScrollStyle::read(read))),
            group: (kind == Kind::Canvas).then(|| {
                (
                    read.color("GroupColor3", [1.0; 3]),
                    read.number_or_infinite("GroupTransparency", 0.0),
                )
            }),
            view: (kind == Kind::Viewport).then(|| {
                (
                    read.color("ImageColor3", [1.0; 3]),
                    read.number_or_infinite("ImageTransparency", 0.0),
                )
            }),
            path: None,
            preset: match kind {
                Kind::Frame | Kind::Button => read.item("Style", 0),
                _ => 0,
            },
            selected: kind == Kind::Button && read.flag("Selected", false),
        }
    }
}

impl TextStyle {
    fn read(read: Reader<'_>, kind: Kind) -> TextStyle {
        let face = match read.value("FontFace") {
            Some(Value::Font(font)) => Face {
                family: font.family,
                weight: font.weight,
                italic: font.style == FontStyle::Italic,
            },
            _ => Face::from_name("LegacyArial"),
        };
        TextStyle {
            text: read.text("Text").unwrap_or_default(),
            face,
            rich: read.flag("RichText", false),
            size: read.number_or_infinite("TextSize", 14.0).clamp(1.0, 100.0),
            scaled: read.flag("TextScaled", false),
            wrapped: read.flag("TextWrapped", false),
            line_height: read.number_or_infinite("LineHeight", 1.0).clamp(0.5, 5.0),
            truncate: match read.item("TextTruncate", 0) {
                1 => Truncate::AtEnd,
                2 => Truncate::SplitWord,
                _ => Truncate::None,
            },
            x_align: match read.item("TextXAlignment", 0) {
                0 => Align::Start,
                1 => Align::End,
                _ => Align::Centre,
            },
            y_align: match read.item("TextYAlignment", 0) {
                0 => Align::Start,
                2 => Align::End,
                _ => Align::Centre,
            },
            direction: match read.item("TextDirection", 0) {
                1 => Direction::LeftToRight,
                2 => Direction::RightToLeft,
                _ => Direction::Auto,
            },
            features: read.text("OpenTypeFeatures").unwrap_or_default(),
            max_graphemes: usize::try_from(read.whole("MaxVisibleGraphemes", -1)).ok(),
            colour: read.color("TextColor3", [1.0; 3]),
            transparency: read.number_or_infinite("TextTransparency", 0.0),
            stroke: read.color("TextStrokeColor3", [1.0; 3]),
            stroke_transparency: read.number_or_infinite("TextStrokeTransparency", 1.0),
            typing: (kind == Kind::Box).then(|| Typing {
                placeholder: read.text("PlaceholderText").unwrap_or_default(),
                placeholder_colour: read.color("PlaceholderColor3", [1.0; 3]),
                multi_line: read.flag("MultiLine", false),
                clears: read.flag("ClearTextOnFocus", true),
                kind: TextKind::from_number(read.item("TextInputType", 0)),
                return_key: ReturnKey::from_number(read.item("ReturnKeyType", 0)),
                editable: read.flag("TextEditable", true),
            }),
        }
    }
}

impl ImageStyle {
    fn read(read: Reader<'_>, kind: Kind) -> ImageStyle {
        let button = kind == Kind::Button;
        let slice = match read.value("SliceCenter") {
            Some(Value::Rect(rect)) => [rect.min[0], rect.min[1], rect.max[0], rect.max[1]],
            _ => [0.0; 4],
        };
        let other = |name: &str| button.then(|| read.content(name)).flatten();
        ImageStyle {
            image: read.content("ImageContent"),
            hover: other("HoverImageContent"),
            pressed: other("PressedImageContent"),
            colour: read.color("ImageColor3", [1.0; 3]),
            transparency: read.number_or_infinite("ImageTransparency", 0.0),
            rect_offset: read.pair("ImageRectOffset").unwrap_or_default(),
            rect_size: read.pair("ImageRectSize").unwrap_or_default(),
            scale_type: read.item("ScaleType", 0),
            slice,
            slice_scale: read.number("SliceScale", 1.0),
            tile: read.udim2("TileSize").unwrap_or_default(),
            pixelated: read.item("ResampleMode", 0) == 1,
        }
    }
}

impl ImageStyle {
    /// How a `VideoDisplay` shows its video. As in Studio, one that is to be tiled or cut
    /// in nine is stretched.
    fn of_display(read: Reader<'_>) -> ImageStyle {
        ImageStyle {
            image: None,
            hover: None,
            pressed: None,
            colour: read.color("VideoColor3", [1.0; 3]),
            transparency: read.number_or_infinite("VideoTransparency", 0.0),
            rect_offset: read.pair("VideoRectOffset").unwrap_or_default(),
            rect_size: read.pair("VideoRectSize").unwrap_or_default(),
            scale_type: match read.item("ScaleType", 0) {
                fits @ (3 | 4) => fits,
                _ => 0,
            },
            slice: [0.0; 4],
            slice_scale: 1.0,
            tile: UDim2::default(),
            pixelated: read.item("ResampleMode", 0) == 1,
        }
    }
}

impl ScrollStyle {
    fn read(read: Reader<'_>) -> ScrollStyle {
        let ways = read.item("ScrollingDirection", 0);
        ScrollStyle {
            canvas: read.udim2("CanvasSize").unwrap_or_default(),
            automatic: axes(read.item("AutomaticCanvasSize", 0)),
            position: read.pair("CanvasPosition").unwrap_or_default(),
            bar: read.number_or_infinite("ScrollBarThickness", 12.0).max(0.0),
            bar_colour: read.color("ScrollBarImageColor3", [1.0; 3]),
            bar_transparency: read.number_or_infinite("ScrollBarImageTransparency", 0.0),
            ways: [ways != 2, ways != 1],
            enabled: read.flag("ScrollingEnabled", true),
            insets: [
                read.item("HorizontalScrollBarInset", 0),
                read.item("VerticalScrollBarInset", 0),
            ],
            bar_left: read.item("VerticalScrollBarPosition", 0) == 1,
            elastic: read.item("ElasticBehavior", 0),
            images: ["TopImageContent", "MidImageContent", "BottomImageContent"].map(|name| {
                match read.content(name) {
                    Some(image)
                        if ["rbxasset://", "placewright://"]
                            .iter()
                            .any(|usual| image.starts_with(usual)) =>
                    {
                        ThumbImage::Usual
                    }
                    Some(image) => ThumbImage::Own(image),
                    None => ThumbImage::Empty,
                }
            }),
        }
    }
}

/// What the UI components in an object do to it.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    /// Top left, top right, bottom right, bottom left.
    pub corners: Option<[UDim; 4]>,
    pub strokes: Vec<Stroke>,
    /// The one drawn first comes first.
    pub shadows: Vec<Shadow>,
    /// How far what is in a frame with a ready-made look keeps from its edges, in
    /// pixels.
    pub inset: f32,
    pub gradient: Option<Rc<Gradient>>,
    /// Left, top, right, bottom.
    pub padding: Option<[UDim; 4]>,
    pub scale: f32,
    pub aspect: Option<Aspect>,
    /// The least and the most size, in pixels.
    pub limits: Option<([f32; 2], [f32; 2])>,
    pub text_limits: Option<(f32, f32)>,
    pub layout: Option<(InstanceId, Layout)>,
    pub flex: Option<Flex>,
    /// The `UIDragDetector` that lets it be dragged.
    pub drag: Option<Rc<Dragging>>,
}

/// What a `UIDragDetector` says.
#[derive(Clone, Debug, PartialEq)]
pub struct Dragging {
    pub id: InstanceId,
    pub enabled: bool,
    /// In the plane, along a line, round its middle, or as a script says.
    pub style: u32,
    pub axis: [f32; 2],
    /// Whether it moves by offset or by scale, or, two more, only tells what it would.
    pub response: u32,
    /// Whether scripts are told of motion since the last moment, and not of all of it.
    pub relative: bool,
    /// The space scripts are told of motion in: the parent's, the layer's or the
    /// reference's.
    pub space: u32,
    pub reference: Option<InstanceId>,
    pub bounds: Option<InstanceId>,
    /// What is kept within the bounds: as is fit, all of it, or where it is held.
    pub bounding: u32,
    /// The least and the most it may be moved and turned, where the most is more.
    pub reach: [UDim2; 2],
    pub angles: [f32; 2],
    /// How far it has been moved and turned.
    pub moved: UDim2,
    pub turned: f32,
    /// How fast something that is no pointer moves it, by share and pixels of the layer
    /// a second, and turns it, in degrees.
    pub speed: UDim2,
    pub turn_speed: f32,
    /// Whose share of the layer that is: each its own, both its width, both its height.
    pub speed_by: u32,
    /// The cursor while the pointer is on it, and while it is dragged.
    pub cursors: [Option<Rc<str>>; 2],
}

impl Dragging {
    fn read(read: Reader<'_>) -> Dragging {
        let area = |name: &str| read.udim2(name).unwrap_or_default();
        Dragging {
            id: read.id,
            enabled: read.flag("Enabled", true),
            style: read.item("DragStyle", 0),
            axis: read.pair("DragAxis").unwrap_or([1.0, 0.0]),
            response: read.item("ResponseStyle", 0),
            relative: read.item("DragRelativity", 0) == 1,
            space: read.item("DragSpace", 0),
            reference: read.instance("ReferenceUIInstance"),
            bounds: read.instance("BoundingUI"),
            bounding: read.item("BoundingBehavior", 0),
            reach: [area("MinDragTranslation"), area("MaxDragTranslation")],
            angles: [
                read.number("MinDragAngle", 0.0),
                read.number("MaxDragAngle", 0.0),
            ],
            moved: area("DragUDim2"),
            turned: read.number("DragRotation", 0.0),
            speed: area("SelectionModeDragSpeed"),
            turn_speed: read.number("SelectionModeRotateSpeed", 90.0).max(0.0),
            speed_by: read.item("UIDragSpeedAxisMapping", 0),
            cursors: ["CursorIconContent", "ActivatedCursorIconContent"]
                .map(|name| read.content(name)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Stroke {
    /// Whether it is always round the border, and never round text.
    pub border: bool,
    pub colour: Colour,
    pub transparency: f32,
    pub thickness: f32,
    /// Whether `thickness` is a share of the object's shorter side.
    pub scaled: bool,
    pub join: u32,
    /// Outer, centre or inner.
    pub position: u32,
    pub offset: UDim,
    pub gradient: Option<Rc<Gradient>>,
    z: i64,
}

/// What a `UIShadow` says.
#[derive(Clone, Debug)]
pub struct Shadow {
    /// Whether it is that of the words and not of the box.
    pub text: bool,
    /// Whether it falls into the box and not behind it.
    pub into: bool,
    /// Whether the part behind the box shows too.
    pub behind: bool,
    pub colour: Colour,
    pub transparency: f32,
    pub blur: UDim,
    pub offset: UDim2,
    pub spread: UDim2,
    pub gradient: Option<Rc<Gradient>>,
    z: i64,
}

#[derive(Clone, Debug)]
pub struct Gradient {
    pub colours: Vec<(f32, Colour)>,
    pub alphas: Vec<(f32, f32)>,
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: f32,
    /// Linear, radial, conical or elliptical.
    pub shape: u32,
    /// Clamp, repeat or mirror.
    pub tile: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Aspect {
    pub ratio: f32,
    pub with_parent: bool,
    pub by_height: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Flex {
    pub grow: f32,
    pub shrink: f32,
    pub align: u32,
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub what: LayoutKind,
    /// 0 across, 1 down.
    pub axis: usize,
    /// -1 start, 0 centre, 1 end, across and down.
    pub align: [i8; 2],
    pub by_name: bool,
    /// Whether a script puts them in order.
    pub custom: bool,
}

#[derive(Clone, Debug)]
pub enum LayoutKind {
    List {
        padding: UDim,
        flex: [u32; 2],
        line_align: u32,
        wraps: bool,
    },
    Grid {
        cell: UDim2,
        padding: UDim2,
        most: i64,
        /// Whether cells start at the right, and at the bottom.
        from_end: [bool; 2],
        /// From a constraint in the layout itself.
        aspect: Option<Aspect>,
    },
    Table {
        padding: UDim2,
        fill: [bool; 2],
        columns_first: bool,
    },
    Page {
        padding: UDim,
        circular: bool,
        animated: bool,
        seconds: f32,
        style: u32,
        direction: u32,
        wheel: bool,
        touch: bool,
        pad: bool,
    },
}

fn aspect(read: Reader<'_>) -> Option<Aspect> {
    let ratio = read.number_or_infinite("AspectRatio", 1.0);
    (ratio > 0.0).then(|| Aspect {
        ratio,
        with_parent: read.item("AspectType", 0) == 1,
        by_height: read.item("DominantAxis", 0) == 1,
    })
}

fn gradient(read: Reader<'_>) -> Option<Rc<Gradient>> {
    if !read.flag("Enabled", true) {
        return None;
    }
    let colours = match read.value("Color") {
        Some(Value::ColorSequence(points)) => points.iter().map(|p| (p.time, p.color)).collect(),
        _ => Vec::new(),
    };
    let alphas = match read.value("Transparency") {
        Some(Value::NumberSequence(points)) => {
            points.iter().map(|p| (p.time, 1.0 - p.value)).collect()
        }
        _ => Vec::new(),
    };
    Some(Rc::new(Gradient {
        colours,
        alphas,
        offset: read.pair("Offset").unwrap_or_default(),
        rotation: read.number("Rotation", 0.0),
        scale: read.number("Scale", 1.0),
        shape: read.item("Type", 0),
        tile: read.item("TileMode", 0),
    }))
}

fn layout(read: Reader<'_>, aspect: Option<Aspect>) -> Layout {
    let across = match read.item("HorizontalAlignment", 0) {
        1 => -1,
        2 => 1,
        _ => 0,
    };
    let down = match read.item("VerticalAlignment", 0) {
        1 => -1,
        2 => 1,
        _ => 0,
    };
    let what = if read.is("UIGridLayout") {
        let corner = read.item("StartCorner", 0);
        LayoutKind::Grid {
            cell: read.udim2("CellSize").unwrap_or_default(),
            padding: read.udim2("CellPadding").unwrap_or_default(),
            most: read.whole("FillDirectionMaxCells", 0),
            from_end: [corner == 1 || corner == 3, corner >= 2],
            aspect,
        }
    } else if read.is("UITableLayout") {
        LayoutKind::Table {
            padding: read.udim2("Padding").unwrap_or_default(),
            fill: [
                read.flag("FillEmptySpaceColumns", false),
                read.flag("FillEmptySpaceRows", false),
            ],
            columns_first: read.item("MajorAxis", 0) == 1,
        }
    } else if read.is("UIPageLayout") {
        LayoutKind::Page {
            padding: read.udim("Padding").unwrap_or_default(),
            circular: read.flag("Circular", false),
            animated: read.flag("Animated", true),
            seconds: read.number_or_infinite("TweenTime", 1.0),
            style: read.item("EasingStyle", 0),
            direction: read.item("EasingDirection", 0),
            wheel: read.flag("ScrollWheelInputEnabled", true),
            touch: read.flag("TouchInputEnabled", true),
            pad: read.flag("GamepadInputEnabled", true),
        }
    } else {
        LayoutKind::List {
            padding: read.udim("Padding").unwrap_or_default(),
            flex: [read.item("HorizontalFlex", 0), read.item("VerticalFlex", 0)],
            line_align: read.item("ItemLineAlignment", 0),
            wraps: read.flag("Wraps", false),
        }
    };
    Layout {
        what,
        axis: usize::from(read.item("FillDirection", 0) == 1),
        align: [across, down],
        by_name: read.item("SortOrder", 0) == 0,
        custom: read.item("SortOrder", 0) == 1,
    }
}

impl Parts {
    /// Reads the components among an instance's children. Of two that do the same, the
    /// first counts, except that every stroke is drawn. Those a style gives it come after
    /// those in the tree. `styled` is what a style says of a component in the tree.
    pub(crate) fn read<'a>(
        model: &'a DataModel,
        id: InstanceId,
        dress: &'a Dress,
        styled: &dyn Fn(InstanceId) -> Option<&'a Dress>,
    ) -> Parts {
        let own = model.read_styled(id, &dress.own);
        let mut parts = Parts {
            scale: 1.0,
            inset: match own.item("Style", 0) {
                _ if !own.is("Frame") => 0.0,
                1 | 4 | 5 => 15.0,
                2 | 3 => 5.0,
                6 => 8.0,
                _ => 0.0,
            },
            ..Parts::default()
        };
        // Each component, with what is in it.
        let made = |made: &'a [Made]| {
            let read = move |made: &'a Made| model.read_styled(id, &made.own);
            made.iter().map(read)
        };
        let of = |child: InstanceId| match styled(child) {
            Some(dress) => model.read_styled(child, &dress.own),
            None => model.read(child),
        };
        let mut all: Vec<(Reader<'a>, Vec<Reader<'a>>)> = Vec::new();
        for child in model.children(id).unwrap_or_default() {
            let read = of(child);
            if !read.is("UIBase") {
                continue;
            }
            let inner = model.children(child).unwrap_or_default().into_iter();
            let mut inner: Vec<Reader<'a>> = inner.map(of).collect();
            inner.extend(styled(child).into_iter().flat_map(|own| made(&own.made)));
            all.push((read, inner));
        }
        for one in &dress.made {
            // One that is only in a style has nowhere to keep how far it was dragged.
            if one.own.class.as_deref() != Some("UIDragDetector") {
                let read = model.read_styled(id, &one.own);
                all.push((read, made(&one.inner).collect()));
            }
        }
        let mut scaled = false;
        for (read, inner) in all {
            let child = read.id;
            let inner = |class: &str| inner.iter().find(|inner| inner.is(class)).copied();
            let Some(class) = read.class() else {
                continue;
            };
            match &*class {
                "UICorner" if parts.corners.is_none() => {
                    parts.corners = Some([
                        read.udim("TopLeftRadius").unwrap_or_default(),
                        read.udim("TopRightRadius").unwrap_or_default(),
                        read.udim("BottomRightRadius").unwrap_or_default(),
                        read.udim("BottomLeftRadius").unwrap_or_default(),
                    ]);
                }
                "UIStroke" if read.flag("Enabled", true) => {
                    parts.strokes.push(Stroke {
                        border: read.item("ApplyStrokeMode", 0) == 1,
                        colour: read.color("Color", [1.0; 3]),
                        transparency: read.number_or_infinite("Transparency", 0.0),
                        thickness: read.number_or_infinite("Thickness", 1.0).max(0.0),
                        scaled: read.item("StrokeSizingMode", 0) == 1,
                        join: read.item("LineJoinMode", 0),
                        position: read.item("BorderStrokePosition", 0),
                        offset: read.udim("BorderOffset").unwrap_or_default(),
                        gradient: inner("UIGradient").and_then(gradient),
                        z: read.whole("ZIndex", 1),
                    });
                }
                "UIShadow" if read.flag("Enabled", true) => {
                    parts.shadows.push(Shadow {
                        text: read.item("Mode", 0) == 1,
                        into: read.flag("Inset", false),
                        behind: read.flag("ShowBehindParent", true),
                        colour: read.color("Color", [0.0; 3]),
                        transparency: read.number_or_infinite("Transparency", 0.0),
                        blur: read.udim("BlurRadius").unwrap_or_default(),
                        offset: read.udim2("Offset").unwrap_or_default(),
                        spread: read.udim2("Spread").unwrap_or_default(),
                        gradient: inner("UIGradient").and_then(gradient),
                        z: read.whole("ZIndex", -1),
                    });
                }
                "UIGradient" if parts.gradient.is_none() => parts.gradient = gradient(read),
                "UIPadding" if parts.padding.is_none() => {
                    parts.padding = Some([
                        read.udim("PaddingLeft").unwrap_or_default(),
                        read.udim("PaddingTop").unwrap_or_default(),
                        read.udim("PaddingRight").unwrap_or_default(),
                        read.udim("PaddingBottom").unwrap_or_default(),
                    ]);
                }
                "UIScale" if !scaled => {
                    scaled = true;
                    parts.scale = read.number("Scale", 1.0).max(0.0);
                }
                "UIAspectRatioConstraint" if parts.aspect.is_none() => {
                    parts.aspect = aspect(read);
                }
                "UISizeConstraint" if parts.limits.is_none() => {
                    parts.limits = Some((
                        read.pair("MinSize").unwrap_or_default(),
                        read.pair("MaxSize").unwrap_or_default(),
                    ));
                }
                "UITextSizeConstraint" if parts.text_limits.is_none() => {
                    parts.text_limits = Some((
                        read.number_or_infinite("MinTextSize", 1.0),
                        read.number_or_infinite("MaxTextSize", 100.0),
                    ));
                }
                "UIFlexItem" if parts.flex.is_none() => {
                    let (grow, shrink) = match read.item("FlexMode", 0) {
                        1 => (1.0, 0.0),
                        2 => (0.0, 1.0),
                        3 => (1.0, 1.0),
                        4 => (
                            read.number_or_infinite("GrowRatio", 0.0).max(0.0),
                            read.number_or_infinite("ShrinkRatio", 0.0).max(0.0),
                        ),
                        _ => (0.0, 0.0),
                    };
                    parts.flex = Some(Flex {
                        grow,
                        shrink,
                        align: read.item("ItemLineAlignment", 0),
                    });
                }
                "UIDragDetector" if parts.drag.is_none() => {
                    parts.drag = Some(Rc::new(Dragging::read(read)));
                }
                "UIListLayout" | "UIGridLayout" | "UITableLayout" | "UIPageLayout"
                    if parts.layout.is_none() =>
                {
                    let square = inner("UIAspectRatioConstraint").and_then(aspect);
                    parts.layout = Some((child, layout(read, square)));
                }
                _ => {}
            }
        }
        parts.strokes.sort_by_key(|stroke| stroke.z);
        parts.shadows.sort_by_key(|shadow| shadow.z);
        parts
    }
}
