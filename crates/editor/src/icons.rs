//! The small pictures on buttons and beside names. They are drawn with lines and shapes in
//! the theme's colours, so that they are sharp at any size and change with it.

use egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use placewright_core::ClassDb;

use crate::theme::Use;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    // What is done.
    Open,
    Arrow,
    Focus,
    Interfaces,
    Search,
    Plus,
    Undo,
    Redo,
    Save,
    Move,
    Turn,
    Resize,
    Snap,
    Play,
    Stop,
    // Who owns an instance.
    Code,
    PlaceFile,
    Running,
    // What an instance is.
    Part,
    Mesh,
    Terrain,
    Camera,
    Model,
    Folder,
    Service,
    Script,
    Module,
    Interface,
    Text,
    Picture,
    Light,
    Effect,
    Sound,
    Joint,
    Value,
    Other,
}

/// The picture beside an instance of a class.
pub fn of_class(classes: &ClassDb, class: &str) -> Icon {
    const BY_BASE: &[(&str, Icon)] = &[
        ("Terrain", Icon::Terrain),
        ("MeshPart", Icon::Mesh),
        ("PartOperation", Icon::Mesh),
        ("DataModelMesh", Icon::Mesh),
        ("BasePart", Icon::Part),
        ("Workspace", Icon::Service),
        ("Camera", Icon::Camera),
        ("Model", Icon::Model),
        ("Folder", Icon::Folder),
        ("ModuleScript", Icon::Module),
        ("LuaSourceContainer", Icon::Script),
        ("TextLabel", Icon::Text),
        ("TextButton", Icon::Text),
        ("TextBox", Icon::Text),
        ("ImageLabel", Icon::Picture),
        ("ImageButton", Icon::Picture),
        ("GuiBase", Icon::Interface),
        ("UIBase", Icon::Interface),
        ("FaceInstance", Icon::Picture),
        ("Sky", Icon::Picture),
        ("SurfaceAppearance", Icon::Picture),
        ("MaterialVariant", Icon::Picture),
        ("Light", Icon::Light),
        ("ParticleEmitter", Icon::Effect),
        ("Beam", Icon::Effect),
        ("Trail", Icon::Effect),
        ("Fire", Icon::Effect),
        ("Smoke", Icon::Effect),
        ("Sparkles", Icon::Effect),
        ("Highlight", Icon::Effect),
        ("PostEffect", Icon::Effect),
        ("Atmosphere", Icon::Effect),
        ("Clouds", Icon::Effect),
        ("Sound", Icon::Sound),
        ("SoundGroup", Icon::Sound),
        ("SoundEffect", Icon::Sound),
        ("JointInstance", Icon::Joint),
        ("WeldConstraint", Icon::Joint),
        ("NoCollisionConstraint", Icon::Joint),
        ("Constraint", Icon::Joint),
        ("Attachment", Icon::Joint),
        ("ValueBase", Icon::Value),
    ];
    if classes
        .class(class)
        .is_some_and(|class| class.tags().service)
    {
        return Icon::Service;
    }
    let found = BY_BASE.iter().find(|(base, _)| classes.is_a(class, base));
    found.map_or(Icon::Other, |(_, icon)| *icon)
}

impl Icon {
    /// The colour it has beside a name.
    pub fn colour(self) -> Use {
        match self {
            Icon::Part | Icon::Mesh | Icon::Terrain | Icon::Camera => Use::IconWorld,
            Icon::Model | Icon::Folder => Use::IconContainer,
            Icon::Script | Icon::Module => Use::IconScript,
            Icon::Interface | Icon::Text | Icon::Picture => Use::IconInterface,
            Icon::Light | Icon::Effect | Icon::Sound => Use::IconEffect,
            _ => Use::IconOther,
        }
    }

    /// Draws it in a square, in one colour.
    pub fn paint(self, painter: &Painter, rect: Rect, colour: Color32) {
        let side = rect.width().min(rect.height());
        let corner = rect.center() - vec2(side, side) / 2.0;
        // From a drawing of 16 by 16.
        let unit = side / 16.0;
        let at = |x: f32, y: f32| pos2(corner.x + x * unit, corner.y + y * unit);
        let line = Stroke::new((1.4 * unit).max(1.0), colour);
        let faint = colour.gamma_multiply(0.35);
        let draw = |points: &[(f32, f32)]| {
            let points: Vec<Pos2> = points.iter().map(|(x, y)| at(*x, *y)).collect();
            painter.add(Shape::line(points, line));
        };
        let fill = |points: &[(f32, f32)], colour: Color32| {
            let points: Vec<Pos2> = points.iter().map(|(x, y)| at(*x, *y)).collect();
            painter.add(Shape::convex_polygon(points, colour, Stroke::NONE));
        };
        let square = |x: f32, y: f32, w: f32, h: f32, fill: Color32, line: Stroke| {
            let rect = Rect::from_min_size(at(x, y), vec2(w, h) * unit);
            let round = CornerRadius::same(unit.round() as u8);
            painter.rect(rect, round, fill, line, StrokeKind::Middle);
        };
        let ring = |x: f32, y: f32, r: f32| painter.circle_stroke(at(x, y), r * unit, line);
        let dot = |x: f32, y: f32, r: f32| painter.circle_filled(at(x, y), r * unit, colour);
        let cube = |filled: bool| {
            if filled {
                fill(&[(8.0, 2.0), (13.5, 5.0), (8.0, 8.0), (2.5, 5.0)], faint);
            }
            draw(&[
                (8.0, 2.0),
                (13.5, 5.0),
                (13.5, 11.0),
                (8.0, 14.0),
                (2.5, 11.0),
            ]);
            draw(&[(2.5, 11.0), (2.5, 5.0), (8.0, 2.0)]);
            draw(&[(2.5, 5.0), (8.0, 8.0), (13.5, 5.0)]);
            draw(&[(8.0, 8.0), (8.0, 14.0)]);
        };
        let page = || {
            square(3.5, 2.0, 9.0, 12.0, faint, line);
        };
        match self {
            Icon::Open | Icon::Folder => {
                let body = [(2.0, 13.0), (2.0, 3.5), (6.5, 3.5), (8.0, 5.5), (14.0, 5.5)];
                fill(&[(2.0, 7.5), (14.0, 7.5), (14.0, 13.0), (2.0, 13.0)], faint);
                draw(&body);
                draw(&[(14.0, 5.5), (14.0, 13.0), (2.0, 13.0)]);
            }
            Icon::Arrow => {
                let point = [
                    (4.0, 2.0),
                    (4.0, 12.5),
                    (6.8, 10.0),
                    (8.8, 14.0),
                    (10.6, 13.1),
                    (8.7, 9.3),
                    (12.2, 9.0),
                    (4.0, 2.0),
                ];
                fill(&[(4.0, 2.0), (12.2, 9.0), (4.0, 12.5)], faint);
                draw(&point);
            }
            Icon::Focus => {
                for (x, y, across, down) in [
                    (2.5, 2.5, 1.0, 1.0),
                    (13.5, 2.5, -1.0, 1.0),
                    (13.5, 13.5, -1.0, -1.0),
                    (2.5, 13.5, 1.0, -1.0),
                ] {
                    draw(&[(x + 3.5 * across, y), (x, y), (x, y + 3.5 * down)]);
                }
                dot(8.0, 8.0, 2.2);
            }
            Icon::Interfaces | Icon::Interface => {
                square(2.0, 3.0, 12.0, 10.0, Color32::TRANSPARENT, line);
                fill(&[(2.0, 3.0), (14.0, 3.0), (14.0, 6.0), (2.0, 6.0)], faint);
                draw(&[(2.0, 6.0), (14.0, 6.0)]);
            }
            Icon::Search => {
                ring(6.8, 6.8, 4.3);
                draw(&[(10.0, 10.0), (14.0, 14.0)]);
            }
            Icon::Play => fill(&[(4.5, 2.5), (13.0, 8.0), (4.5, 13.5)], colour),
            Icon::Stop => square(3.5, 3.5, 9.0, 9.0, colour, line),
            Icon::Code => {
                draw(&[(5.5, 4.0), (1.8, 8.0), (5.5, 12.0)]);
                draw(&[(10.5, 4.0), (14.2, 8.0), (10.5, 12.0)]);
            }
            Icon::PlaceFile => {
                draw(&[
                    (9.5, 2.0),
                    (4.0, 2.0),
                    (4.0, 14.0),
                    (12.5, 14.0),
                    (12.5, 5.0),
                ]);
                draw(&[(12.5, 5.0), (9.5, 2.0), (9.5, 5.0), (12.5, 5.0)]);
            }
            Icon::Running => {
                ring(8.0, 8.0, 6.0);
                fill(&[(6.5, 5.0), (11.0, 8.0), (6.5, 11.0)], colour);
            }
            Icon::Plus => {
                draw(&[(8.0, 3.0), (8.0, 13.0)]);
                draw(&[(3.0, 8.0), (13.0, 8.0)]);
            }
            Icon::Undo | Icon::Redo => {
                let side = |x: f32| if self == Icon::Undo { x } else { 16.0 - x };
                draw(&[(side(6.0), 2.5), (side(2.5), 6.0), (side(6.0), 9.5)]);
                let bend: Vec<(f32, f32)> = (0..=8)
                    .map(|n| std::f32::consts::PI * (n as f32 / 8.0 - 0.5))
                    .map(|turn| (side(9.5 + 3.7 * turn.cos()), 9.7 + 3.7 * turn.sin()))
                    .collect();
                draw(&[(side(2.5), 6.0), bend[0]]);
                draw(&bend);
                draw(&[bend[8], (side(5.5), 13.4)]);
            }
            Icon::Save => {
                square(2.5, 2.5, 11.0, 11.0, Color32::TRANSPARENT, line);
                square(5.0, 2.5, 6.0, 3.8, faint, line);
                square(4.8, 9.0, 6.4, 4.5, faint, line);
            }
            Icon::Move => {
                draw(&[(8.0, 2.0), (8.0, 14.0)]);
                draw(&[(2.0, 8.0), (14.0, 8.0)]);
                draw(&[(6.2, 3.8), (8.0, 2.0), (9.8, 3.8)]);
                draw(&[(6.2, 12.2), (8.0, 14.0), (9.8, 12.2)]);
                draw(&[(3.8, 6.2), (2.0, 8.0), (3.8, 9.8)]);
                draw(&[(12.2, 6.2), (14.0, 8.0), (12.2, 9.8)]);
            }
            Icon::Turn => {
                let round: Vec<(f32, f32)> = (0..=14)
                    .map(|n| std::f32::consts::TAU * (n as f32 / 14.0 * 0.8 - 0.05))
                    .map(|turn| (8.0 + 5.3 * turn.cos(), 8.0 + 5.3 * turn.sin()))
                    .collect();
                draw(&round);
                let (x, y) = round[14];
                draw(&[(x - 3.2, y - 0.6), (x, y), (x + 0.9, y - 3.2)]);
            }
            Icon::Resize => {
                square(2.5, 8.0, 5.5, 5.5, faint, line);
                draw(&[(9.5, 6.5), (13.5, 2.5)]);
                draw(&[(9.8, 2.5), (13.5, 2.5), (13.5, 6.2)]);
                draw(&[(2.5, 5.0), (2.5, 2.5), (6.0, 2.5)]);
                draw(&[(11.0, 13.5), (13.5, 13.5), (13.5, 10.0)]);
            }
            Icon::Snap => {
                draw(&[(3.5, 2.5), (3.5, 8.5), (5.0, 11.8), (8.0, 13.2)]);
                draw(&[(8.0, 13.2), (11.0, 11.8), (12.5, 8.5), (12.5, 2.5)]);
                draw(&[(6.5, 2.5), (6.5, 8.0), (8.0, 9.8), (9.5, 8.0), (9.5, 2.5)]);
                draw(&[(3.5, 2.5), (6.5, 2.5)]);
                draw(&[(9.5, 2.5), (12.5, 2.5)]);
            }
            Icon::Part => cube(true),
            Icon::Mesh => {
                fill(&[(8.0, 2.0), (14.0, 13.0), (2.0, 13.0)], faint);
                draw(&[(8.0, 2.0), (14.0, 13.0), (2.0, 13.0), (8.0, 2.0)]);
                draw(&[(5.0, 7.5), (11.0, 7.5), (8.0, 13.0), (5.0, 7.5)]);
            }
            Icon::Terrain => {
                fill(&[(1.5, 13.0), (6.0, 5.0), (10.5, 13.0)], faint);
                draw(&[(1.5, 13.0), (6.0, 5.0), (9.0, 10.3)]);
                draw(&[(7.5, 13.0), (11.0, 7.5), (14.5, 13.0), (1.5, 13.0)]);
            }
            Icon::Camera => {
                square(1.8, 4.5, 8.7, 7.5, faint, line);
                draw(&[(10.5, 7.2), (14.2, 5.0), (14.2, 11.5), (10.5, 9.3)]);
            }
            Icon::Model => {
                square(5.0, 2.0, 6.0, 5.0, faint, line);
                square(1.8, 9.0, 5.4, 5.0, faint, line);
                square(8.8, 9.0, 5.4, 5.0, faint, line);
            }
            Icon::Service => {
                ring(8.0, 8.0, 5.5);
                dot(8.0, 8.0, 2.0);
            }
            Icon::Script => {
                page();
                draw(&[(5.8, 5.5), (10.2, 5.5)]);
                draw(&[(5.8, 8.0), (10.2, 8.0)]);
                draw(&[(5.8, 10.5), (8.5, 10.5)]);
            }
            Icon::Module => {
                page();
                square(6.0, 6.0, 4.0, 4.0, colour, Stroke::NONE);
            }
            Icon::Text => {
                draw(&[(3.0, 5.0), (3.0, 3.0), (13.0, 3.0), (13.0, 5.0)]);
                draw(&[(8.0, 3.0), (8.0, 13.5)]);
                draw(&[(6.0, 13.5), (10.0, 13.5)]);
            }
            Icon::Picture => {
                square(2.0, 2.5, 12.0, 11.0, Color32::TRANSPARENT, line);
                fill(&[(2.5, 13.0), (6.5, 7.0), (11.0, 13.0)], faint);
                draw(&[
                    (2.5, 12.5),
                    (6.5, 7.0),
                    (9.5, 11.0),
                    (11.0, 9.3),
                    (13.5, 12.5),
                ]);
                dot(10.5, 5.8, 1.2);
            }
            Icon::Light => {
                painter.circle(at(8.0, 8.0), 2.8 * unit, faint, line);
                for n in 0..8 {
                    let turn = egui::Vec2::angled(n as f32 * std::f32::consts::FRAC_PI_4);
                    let (from, to) = (turn * 4.6, turn * 6.6);
                    draw(&[(8.0 + from.x, 8.0 + from.y), (8.0 + to.x, 8.0 + to.y)]);
                }
            }
            Icon::Effect => {
                draw(&[(8.0, 1.5), (8.0, 14.5)]);
                draw(&[(1.5, 8.0), (14.5, 8.0)]);
                draw(&[(4.0, 4.0), (12.0, 12.0)]);
                draw(&[(12.0, 4.0), (4.0, 12.0)]);
            }
            Icon::Sound => {
                fill(&[(2.0, 6.0), (5.0, 6.0), (5.0, 10.0), (2.0, 10.0)], colour);
                fill(&[(5.0, 6.0), (8.5, 2.8), (8.5, 13.2), (5.0, 10.0)], colour);
                draw(&[(10.5, 5.5), (11.7, 8.0), (10.5, 10.5)]);
                draw(&[(12.5, 3.8), (14.5, 8.0), (12.5, 12.2)]);
            }
            Icon::Joint => {
                draw(&[(5.0, 11.0), (11.0, 5.0)]);
                ring(3.8, 12.2, 1.9);
                ring(12.2, 3.8, 1.9);
            }
            Icon::Value => {
                draw(&[(5.5, 3.0), (3.5, 3.0), (3.5, 13.0), (5.5, 13.0)]);
                draw(&[(10.5, 3.0), (12.5, 3.0), (12.5, 13.0), (10.5, 13.0)]);
                dot(8.0, 8.0, 1.6);
            }
            Icon::Other => {
                square(4.0, 4.0, 8.0, 8.0, faint, line);
            }
        }
    }
}
