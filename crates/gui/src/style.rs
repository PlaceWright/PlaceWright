//! What the tree's instances say of how an interface looks, read once into plain
//! structs and kept until a property changes.

use std::rc::Rc;

use placewright_core::value::{FontStyle, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_text::{Align, Direction, Face, Truncate};

/// A colour as red, green and blue, each from 0 to 1.
pub type Colour = [f32; 3];

/// Reads the properties of one instance, each with what it is when the class data or
/// the file gives none.
#[derive(Clone, Copy)]
pub(crate) struct Read<'a> {
    pub model: &'a DataModel,
    pub id: InstanceId,
}

impl Read<'_> {
    pub fn is(&self, class: &str) -> bool {
        self.model.is_a(self.id, class).unwrap_or(false)
    }

    fn value(&self, name: &str) -> Option<Value> {
        self.model.get(self.id, name).ok()
    }

    pub fn number(&self, name: &str, otherwise: f32) -> f32 {
        match self.value(name) {
            Some(Value::Number(n)) if !n.is_nan() => n as f32,
            Some(Value::Int(n)) => n as f32,
            _ => otherwise,
        }
    }

    pub fn whole(&self, name: &str, otherwise: i64) -> i64 {
        match self.value(name) {
            Some(Value::Int(n)) => n,
            Some(Value::Number(n)) => n as i64,
            _ => otherwise,
        }
    }

    pub fn flag(&self, name: &str, otherwise: bool) -> bool {
        match self.value(name) {
            Some(Value::Bool(b)) => b,
            _ => otherwise,
        }
    }

    pub fn item(&self, name: &str) -> u32 {
        match self.value(name) {
            Some(Value::Enum(item)) => item.value,
            _ => 0,
        }
    }

    pub fn udim(&self, name: &str) -> UDim {
        match self.value(name) {
            Some(Value::UDim(udim)) => udim,
            _ => UDim::default(),
        }
    }

    pub fn udim2(&self, name: &str) -> UDim2 {
        match self.value(name) {
            Some(Value::UDim2(udim)) => udim,
            _ => UDim2::default(),
        }
    }

    pub fn pair(&self, name: &str) -> [f32; 2] {
        match self.value(name) {
            Some(Value::Vector2(pair)) => pair,
            _ => [0.0; 2],
        }
    }

    pub fn triple(&self, name: &str) -> [f32; 3] {
        match self.value(name) {
            Some(Value::Vector3(triple)) => triple,
            _ => [0.0; 3],
        }
    }

    pub fn colour(&self, name: &str) -> Colour {
        match self.value(name) {
            Some(Value::Color3(colour)) => colour,
            _ => [1.0; 3],
        }
    }

    pub fn text(&self, name: &str) -> Rc<str> {
        match self.value(name) {
            Some(Value::String(text)) => text,
            _ => "".into(),
        }
    }

    pub fn content(&self, name: &str) -> Option<Rc<str>> {
        match self.value(name) {
            Some(Value::Content(uri)) => uri.filter(|uri| !uri.is_empty()),
            _ => None,
        }
    }

    pub fn instance(&self, name: &str) -> Option<InstanceId> {
        match self.value(name) {
            Some(Value::Instance(id)) => id,
            _ => None,
        }
    }
}

/// Which class of GUI object one is, as far as drawing and input tell them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Frame,
    Scrolling,
    Canvas,
    Label,
    Button,
    Box,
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
    pub interactable: bool,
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
    pub text: Option<Box<TextStyle>>,
    pub image: Option<Box<ImageStyle>>,
    pub scroll: Option<Box<ScrollStyle>>,
    /// A `CanvasGroup`'s colour and transparency.
    pub group: Option<(Colour, f32)>,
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
}

fn axes(automatic: u32) -> [bool; 2] {
    [
        automatic == 1 || automatic == 3,
        automatic == 2 || automatic == 3,
    ]
}

/// The class an instance's look is of, if it is a GUI object.
pub(crate) fn kind_of(read: Read) -> Option<Kind> {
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
    } else {
        Kind::Frame
    })
}

impl Object {
    pub(crate) fn read(read: Read, kind: Kind) -> Object {
        let takes = matches!(kind, Kind::Button | Kind::Box | Kind::Scrolling);
        Object {
            kind,
            anchor: read.pair("AnchorPoint"),
            automatic: axes(read.item("AutomaticSize")),
            background: read.colour("BackgroundColor3"),
            background_transparency: read.number("BackgroundTransparency", 0.0),
            border: read.colour("BorderColor3"),
            border_mode: read.item("BorderMode"),
            border_pixels: read.number("BorderSizePixel", 0.0).max(0.0),
            clips: kind == Kind::Canvas || read.flag("ClipsDescendants", false),
            active: read.flag("Active", takes),
            interactable: read.flag("Interactable", true),
            layout_order: read.whole("LayoutOrder", 0),
            position: read.udim2("Position"),
            rotation: read.number("Rotation", 0.0),
            size: read.udim2("Size"),
            size_constraint: read.item("SizeConstraint"),
            visible: read.flag("Visible", true),
            z: read.whole("ZIndex", 1),
            name: read.model.name(read.id).unwrap_or_else(|_| "".into()),
            colours_itself: kind == Kind::Button && read.flag("AutoButtonColor", true),
            modal: kind == Kind::Button && read.flag("Modal", false),
            text: (read.is("TextLabel") || read.is("TextButton") || kind == Kind::Box)
                .then(|| Box::new(TextStyle::read(read, kind))),
            image: (read.is("ImageLabel") || read.is("ImageButton"))
                .then(|| Box::new(ImageStyle::read(read, kind))),
            scroll: (kind == Kind::Scrolling).then(|| Box::new(ScrollStyle::read(read))),
            group: (kind == Kind::Canvas).then(|| {
                (
                    read.colour("GroupColor3"),
                    read.number("GroupTransparency", 0.0),
                )
            }),
        }
    }
}

impl TextStyle {
    fn read(read: Read, kind: Kind) -> TextStyle {
        let face = match read.model.get(read.id, "FontFace") {
            Ok(Value::Font(font)) => Face {
                family: font.family,
                weight: font.weight,
                italic: font.style == FontStyle::Italic,
            },
            _ => Face::from_name("LegacyArial"),
        };
        TextStyle {
            text: read.text("Text"),
            face,
            rich: read.flag("RichText", false),
            size: read.number("TextSize", 14.0).clamp(1.0, 100.0),
            scaled: read.flag("TextScaled", false),
            wrapped: read.flag("TextWrapped", false),
            line_height: read.number("LineHeight", 1.0).clamp(0.5, 5.0),
            truncate: match read.item("TextTruncate") {
                1 => Truncate::AtEnd,
                2 => Truncate::SplitWord,
                _ => Truncate::None,
            },
            x_align: match read.item("TextXAlignment") {
                0 => Align::Start,
                1 => Align::End,
                _ => Align::Centre,
            },
            y_align: match read.item("TextYAlignment") {
                0 => Align::Start,
                2 => Align::End,
                _ => Align::Centre,
            },
            direction: match read.item("TextDirection") {
                1 => Direction::LeftToRight,
                2 => Direction::RightToLeft,
                _ => Direction::Auto,
            },
            max_graphemes: usize::try_from(read.whole("MaxVisibleGraphemes", -1)).ok(),
            colour: read.colour("TextColor3"),
            transparency: read.number("TextTransparency", 0.0),
            stroke: read.colour("TextStrokeColor3"),
            stroke_transparency: read.number("TextStrokeTransparency", 1.0),
            typing: (kind == Kind::Box).then(|| Typing {
                placeholder: read.text("PlaceholderText"),
                placeholder_colour: read.colour("PlaceholderColor3"),
                multi_line: read.flag("MultiLine", false),
                clears: read.flag("ClearTextOnFocus", true),
                editable: read.flag("TextEditable", true),
            }),
        }
    }
}

impl ImageStyle {
    fn read(read: Read, kind: Kind) -> ImageStyle {
        let button = kind == Kind::Button;
        let slice = match read.model.get(read.id, "SliceCenter") {
            Ok(Value::Rect(rect)) => [rect.min[0], rect.min[1], rect.max[0], rect.max[1]],
            _ => [0.0; 4],
        };
        let other = |name: &str| button.then(|| read.content(name)).flatten();
        ImageStyle {
            image: read.content("ImageContent"),
            hover: other("HoverImageContent"),
            pressed: other("PressedImageContent"),
            colour: read.colour("ImageColor3"),
            transparency: read.number("ImageTransparency", 0.0),
            rect_offset: read.pair("ImageRectOffset"),
            rect_size: read.pair("ImageRectSize"),
            scale_type: read.item("ScaleType"),
            slice,
            slice_scale: read.number("SliceScale", 1.0),
            tile: read.udim2("TileSize"),
            pixelated: read.item("ResampleMode") == 1,
        }
    }
}

impl ScrollStyle {
    fn read(read: Read) -> ScrollStyle {
        let ways = read.item("ScrollingDirection");
        ScrollStyle {
            canvas: read.udim2("CanvasSize"),
            automatic: axes(read.item("AutomaticCanvasSize")),
            position: read.pair("CanvasPosition"),
            bar: read.number("ScrollBarThickness", 12.0).max(0.0),
            bar_colour: read.colour("ScrollBarImageColor3"),
            bar_transparency: read.number("ScrollBarImageTransparency", 0.0),
            ways: [ways != 2, ways != 1],
            enabled: read.flag("ScrollingEnabled", true),
            insets: [
                read.item("HorizontalScrollBarInset"),
                read.item("VerticalScrollBarInset"),
            ],
            bar_left: read.item("VerticalScrollBarPosition") == 1,
        }
    }
}

/// What the UI components in an object do to it.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    /// Top left, top right, bottom right, bottom left.
    pub corners: Option<[UDim; 4]>,
    pub strokes: Vec<Stroke>,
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
}

#[derive(Clone, Debug)]
pub struct Gradient {
    pub colours: Vec<(f32, Colour)>,
    pub alphas: Vec<(f32, f32)>,
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: f32,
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
    },
}

fn gradient(read: Read) -> Option<Rc<Gradient>> {
    if !read.flag("Enabled", true) {
        return None;
    }
    let colours = match read.model.get(read.id, "Color") {
        Ok(Value::ColorSequence(points)) => points.iter().map(|p| (p.time, p.color)).collect(),
        _ => Vec::new(),
    };
    let alphas = match read.model.get(read.id, "Transparency") {
        Ok(Value::NumberSequence(points)) => {
            points.iter().map(|p| (p.time, 1.0 - p.value)).collect()
        }
        _ => Vec::new(),
    };
    Some(Rc::new(Gradient {
        colours,
        alphas,
        offset: read.pair("Offset"),
        rotation: read.number("Rotation", 0.0),
        scale: read.number("Scale", 1.0),
        tile: read.item("TileMode"),
    }))
}

fn layout(read: Read) -> Layout {
    let across = match read.item("HorizontalAlignment") {
        1 => -1,
        2 => 1,
        _ => 0,
    };
    let down = match read.item("VerticalAlignment") {
        1 => -1,
        2 => 1,
        _ => 0,
    };
    let what = if read.is("UIGridLayout") {
        let corner = read.item("StartCorner");
        LayoutKind::Grid {
            cell: read.udim2("CellSize"),
            padding: read.udim2("CellPadding"),
            most: read.whole("FillDirectionMaxCells", 0),
            from_end: [corner == 1 || corner == 3, corner >= 2],
            aspect: Parts::read(read.model, read.id).aspect,
        }
    } else if read.is("UITableLayout") {
        LayoutKind::Table {
            padding: read.udim2("Padding"),
            fill: [
                read.flag("FillEmptySpaceColumns", false),
                read.flag("FillEmptySpaceRows", false),
            ],
            columns_first: read.item("MajorAxis") == 1,
        }
    } else if read.is("UIPageLayout") {
        LayoutKind::Page {
            padding: read.udim("Padding"),
            circular: read.flag("Circular", false),
            animated: read.flag("Animated", true),
            seconds: read.number("TweenTime", 1.0),
            style: read.item("EasingStyle"),
            direction: read.item("EasingDirection"),
            wheel: read.flag("ScrollWheelInputEnabled", true),
        }
    } else {
        LayoutKind::List {
            padding: read.udim("Padding"),
            flex: [read.item("HorizontalFlex"), read.item("VerticalFlex")],
            line_align: read.item("ItemLineAlignment"),
            wraps: read.flag("Wraps", false),
        }
    };
    Layout {
        what,
        axis: usize::from(read.item("FillDirection") == 1),
        align: [across, down],
        by_name: read.item("SortOrder") == 0,
    }
}

impl Parts {
    /// Reads the components among an instance's children. Of two that do the same, the
    /// first counts, except that every stroke is drawn.
    pub(crate) fn read(model: &DataModel, id: InstanceId) -> Parts {
        let mut parts = Parts {
            scale: 1.0,
            ..Parts::default()
        };
        let mut scaled = false;
        for child in model.children(id).unwrap_or_default() {
            let read = Read { model, id: child };
            let Ok(class) = model.class_name(child) else {
                continue;
            };
            match &*class {
                "UICorner" if parts.corners.is_none() => {
                    parts.corners = Some([
                        read.udim("TopLeftRadius"),
                        read.udim("TopRightRadius"),
                        read.udim("BottomRightRadius"),
                        read.udim("BottomLeftRadius"),
                    ]);
                }
                "UIStroke" if read.flag("Enabled", true) => {
                    let inner = model.children(child).unwrap_or_default();
                    parts.strokes.push(Stroke {
                        border: read.item("ApplyStrokeMode") == 1,
                        colour: read.colour("Color"),
                        transparency: read.number("Transparency", 0.0),
                        thickness: read.number("Thickness", 1.0).max(0.0),
                        scaled: read.item("StrokeSizingMode") == 1,
                        join: read.item("LineJoinMode"),
                        position: read.item("BorderStrokePosition"),
                        offset: read.udim("BorderOffset"),
                        gradient: inner
                            .into_iter()
                            .map(|id| Read { model, id })
                            .find(|inner| inner.is("UIGradient"))
                            .and_then(gradient),
                    });
                }
                "UIGradient" if parts.gradient.is_none() => parts.gradient = gradient(read),
                "UIPadding" if parts.padding.is_none() => {
                    parts.padding = Some([
                        read.udim("PaddingLeft"),
                        read.udim("PaddingTop"),
                        read.udim("PaddingRight"),
                        read.udim("PaddingBottom"),
                    ]);
                }
                "UIScale" if !scaled => {
                    scaled = true;
                    parts.scale = read.number("Scale", 1.0).max(0.0);
                }
                "UIAspectRatioConstraint" if parts.aspect.is_none() => {
                    let ratio = read.number("AspectRatio", 1.0);
                    if ratio > 0.0 {
                        parts.aspect = Some(Aspect {
                            ratio,
                            with_parent: read.item("AspectType") == 1,
                            by_height: read.item("DominantAxis") == 1,
                        });
                    }
                }
                "UISizeConstraint" if parts.limits.is_none() => {
                    parts.limits = Some((read.pair("MinSize"), read.pair("MaxSize")));
                }
                "UITextSizeConstraint" if parts.text_limits.is_none() => {
                    parts.text_limits = Some((
                        read.number("MinTextSize", 1.0),
                        read.number("MaxTextSize", 100.0),
                    ));
                }
                "UIFlexItem" if parts.flex.is_none() => {
                    let (grow, shrink) = match read.item("FlexMode") {
                        1 => (1.0, 0.0),
                        2 => (0.0, 1.0),
                        3 => (1.0, 1.0),
                        4 => (
                            read.number("GrowRatio", 0.0).max(0.0),
                            read.number("ShrinkRatio", 0.0).max(0.0),
                        ),
                        _ => (0.0, 0.0),
                    };
                    parts.flex = Some(Flex {
                        grow,
                        shrink,
                        align: read.item("ItemLineAlignment"),
                    });
                }
                "UIListLayout" | "UIGridLayout" | "UITableLayout" | "UIPageLayout"
                    if parts.layout.is_none() =>
                {
                    parts.layout = Some((child, layout(read)));
                }
                _ => {}
            }
        }
        parts
    }
}
