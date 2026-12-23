//! Beams and trails, as the flat pieces they are drawn in.

use std::rc::Rc;

use placewright_render::{Ribbon, RibbonEnd, Transform};

use super::curve::{packed, Colors, Curve};
use super::math::{add, along, between, cross, dot, length, mix, scale, sub, unit, Vector};

/// The most pieces a beam is drawn in.
const MOST_SEGMENTS: i64 = 1000;
/// The most points a trail keeps.
const MOST_POINTS: usize = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tiling {
    Stretch,
    Wrap,
    Static,
}

/// What a beam and a trail have alike.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub image: Option<Rc<str>>,
    pub enabled: bool,
    pub color: Colors,
    pub transparency: Curve,
    pub hidden: f32,
    pub brightness: f32,
    pub emission: f32,
    pub influence: f32,
    pub nearer: f32,
    pub faces_camera: bool,
    pub tiling: Tiling,
    pub texture_length: f32,
}

impl Look {
    fn color_at(&self, at: f32) -> [u8; 4] {
        let shown = 1.0 - self.transparency.at(at, 0).clamp(0.0, 1.0);
        packed(self.color.at(at), 1.0 - shown * (1.0 - self.hidden))
    }

    /// How many times the image is shown over `long` studs.
    fn repeats(&self, long: f32) -> f32 {
        match self.tiling {
            Tiling::Stretch => self.texture_length,
            Tiling::Wrap | Tiling::Static => long / self.texture_length.max(0.01),
        }
    }

    fn piece(&self, from: RibbonEnd, to: RibbonEnd) -> Ribbon {
        Ribbon {
            from,
            to,
            brightness: self.brightness,
            emission: self.emission.clamp(0.0, 1.0),
            influence: self.influence.clamp(0.0, 1.0),
            nearer: self.nearer,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BeamSettings {
    pub look: Look,
    pub segments: i64,
    pub widths: [f32; 2],
    pub curves: [f32; 2],
    /// Cycles of the image a second, from the first attachment to the second.
    pub speed: f32,
}

/// Adds a beam from one attachment to the other to `out`, with its image `offset` of a
/// cycle along.
///
/// It runs along the first attachment's X as it leaves and the second's as it comes
/// in, a cubic Bézier curve. Unless it faces the camera its width lies along the
/// attachments' Z, turned evenly from one to the other.
pub fn beam(
    settings: &BeamSettings,
    from: &Transform,
    to: &Transform,
    offset: f32,
    eye: Vector,
    out: &mut Vec<Ribbon>,
) {
    let (first, last) = (from.position, to.position);
    let control = [
        first,
        along(first, from.axis(0), settings.curves[0]),
        along(last, to.axis(0), -settings.curves[1]),
        last,
    ];
    let segments = settings.segments.clamp(1, MOST_SEGMENTS) as usize;
    let place = |t: f32| {
        let u = 1.0 - t;
        let share = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        (0..4).fold([0.0; 3], |sum, i| along(sum, control[i], share[i]))
    };
    let straight = sub(last, first);
    let way = |t: f32| {
        let u = 1.0 - t;
        let share = [u * u, 2.0 * u * t, t * t];
        let slope = (0..3).fold([0.0; 3], |sum, i| {
            along(sum, sub(control[i + 1], control[i]), share[i])
        });
        // Where a control point lies on its end the curve still has a way to go.
        if length(slope) > 1e-4 {
            slope
        } else {
            sub(place((t + 0.01).min(1.0)), place((t - 0.01).max(0.0)))
        }
    };
    let long: f32 = (0..segments)
        .map(|i| {
            let at = |i: usize| place(i as f32 / segments as f32);
            length(sub(at(i + 1), at(i)))
        })
        .sum();
    if !(long.is_finite() && long > 0.0) {
        return;
    }
    let repeats = settings.look.repeats(long);
    let mut gone = 0.0;
    let mut before: Option<RibbonEnd> = None;
    let mut last_edge = None;
    for index in 0..=segments {
        let t = index as f32 / segments as f32;
        let position = place(t);
        if let Some(before) = &before {
            gone += length(sub(position, before.position));
        }
        let tangent = unit(way(t), unit(straight, [1.0, 0.0, 0.0]));
        let across = if settings.look.faces_camera {
            cross(sub(eye, position), tangent)
        } else {
            scale(between(from.axis(2), to.axis(2), t), -1.0)
        };
        // Square to the way it runs.
        let square = along(across, tangent, -dot(across, tangent));
        let edge = unit(square, last_edge.unwrap_or([0.0, 1.0, 0.0]));
        last_edge = Some(edge);
        let wide = mix(settings.widths[0], settings.widths[1], t).max(0.0) / 2.0;
        let end = RibbonEnd {
            position,
            edge: scale(edge, wide),
            along: gone / long * repeats + offset,
            color: settings.look.color_at(t),
        };
        if let Some(before) = before.replace(end) {
            out.push(settings.look.piece(before, end));
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrailSettings {
    pub look: Look,
    pub lifetime: f32,
    pub least: f32,
    /// The longest it grows, or 0 for no end.
    pub most: f32,
    pub width: Curve,
}

/// A place the two attachments have been.
#[derive(Clone, Copy, Debug)]
struct Point {
    a: Vector,
    b: Vector,
    age: f32,
    /// How far the trail had come when it was laid, in studs.
    gone: f32,
    /// Whether nothing joins it to the one before.
    starts: bool,
}

impl Point {
    fn middle(&self) -> Vector {
        between(self.a, self.b, 0.5)
    }
}

/// What a trail has left behind it, the oldest first.
#[derive(Clone, Debug, Default)]
pub struct Trail {
    points: Vec<Point>,
    /// Where its two attachments are, while it is being laid.
    head: Option<Point>,
    /// Whether the next point laid starts a new piece.
    broken: bool,
}

impl Trail {
    pub fn clear(&mut self) {
        self.points.clear();
        self.head = None;
        self.broken = true;
    }

    /// Lets `passed` seconds go by, its attachments being at `ends` now, or gone.
    pub fn step(&mut self, settings: &TrailSettings, ends: Option<[Vector; 2]>, passed: f32) {
        let lifetime = settings.lifetime.clamp(0.01, 20.0);
        for point in &mut self.points {
            point.age += passed;
        }
        // One past its life is kept while the next is not, so the end shrinks evenly.
        let over = self
            .points
            .iter()
            .position(|point| point.age < lifetime)
            .unwrap_or(self.points.len());
        let keep = usize::from(over < self.points.len());
        self.points.drain(..over - keep.min(over));
        let Some([a, b]) = ends.filter(|_| settings.look.enabled) else {
            if let Some(mut head) = self.head.take() {
                head.age = passed;
                self.points.push(head);
            }
            self.broken = true;
            return;
        };
        let starts = std::mem::take(&mut self.broken) || self.points.is_empty();
        let mut head = Point {
            a,
            b,
            age: 0.0,
            gone: 0.0,
            starts,
        };
        let Some(last) = self.points.last().copied().filter(|_| !starts) else {
            head.gone = self.points.last().map_or(0.0, |last| last.gone);
            self.points.push(head);
            self.head = Some(Point {
                starts: false,
                ..head
            });
            return;
        };
        head.gone = last.gone + length(sub(head.middle(), last.middle()));
        let moved = length(sub(a, last.a)).max(length(sub(b, last.b)));
        if moved >= settings.least.max(0.001) {
            if self.points.len() >= MOST_POINTS {
                self.points.remove(0);
            }
            self.points.push(head);
        } else if let Some(last) = self.points.last_mut().filter(|last| last.starts) {
            // What stands still is always just starting.
            last.age = 0.0;
        }
        self.head = Some(head);
    }

    /// Adds what is left to `out`, and gives the middle of it if there is any.
    pub fn show(
        &self,
        settings: &TrailSettings,
        eye: Vector,
        out: &mut Vec<Ribbon>,
    ) -> Option<Vector> {
        let newest = self.head.as_ref().or(self.points.last())?;
        let lifetime = settings.lifetime.clamp(0.01, 20.0);
        let most = if settings.most > 0.0 {
            settings.most
        } else {
            f32::INFINITY
        };
        let start = newest.gone;
        // From the newest back: each point, held to the longest it grows and to its
        // life by moving it along to where that ends.
        let oldest = self
            .points
            .iter()
            .find(|point| start - point.gone <= most)
            .map_or(0.0, |point| start - point.gone);
        let long = oldest.max(0.01);
        let repeats = settings.look.repeats(long);
        let end = |point: &Point, tangent: Vector| {
            let (back, middle) = (start - point.gone, point.middle());
            let at = (point.age / lifetime).clamp(0.0, 1.0);
            let across = sub(point.a, point.b);
            let half = length(across) / 2.0 * settings.width.at(at, 0).max(0.0);
            let mut edge = unit(across, [0.0, 1.0, 0.0]);
            if settings.look.faces_camera {
                let facing = unit(cross(sub(eye, middle), tangent), edge);
                // The same side up as the attachments have.
                edge = if dot(facing, edge) < 0.0 {
                    scale(facing, -1.0)
                } else {
                    facing
                };
            }
            RibbonEnd {
                position: middle,
                edge: scale(edge, half),
                along: match settings.look.tiling {
                    // Laid on the ground it stays where it was laid.
                    Tiling::Static => point.gone / settings.look.texture_length.max(0.01),
                    // From the attachments back, however far they go.
                    _ => back / long * repeats,
                },
                color: settings.look.color_at(at),
            }
        };
        let from = out.len();
        let mut newer_end: Option<RibbonEnd> = None;
        let count = self.points.len() + usize::from(self.head.is_some());
        let get = |index: usize| self.points.get(index).or(self.head.as_ref());
        for index in (1..count).rev() {
            let (Some(point), Some(newer)) = (get(index - 1), get(index)) else {
                break;
            };
            let gap = newer.gone - point.gone;
            if newer.starts {
                newer_end = None;
                continue;
            }
            if gap <= 1e-4 {
                continue;
            }
            let mut older = *point;
            // Held to its life, and to the longest it grows.
            let mut share = 1.0_f32;
            if older.age > lifetime && older.age > newer.age {
                share = share.min((lifetime - newer.age) / (older.age - newer.age));
            }
            if start - older.gone > most {
                share = share.min((start - most - newer.gone).abs() / gap);
            }
            if share <= 0.0 {
                break;
            }
            if share < 1.0 {
                older.a = between(newer.a, older.a, share);
                older.b = between(newer.b, older.b, share);
                older.age = mix(newer.age, older.age, share);
                older.gone = newer.gone - gap * share;
            }
            let tangent = unit(sub(older.middle(), newer.middle()), [1.0, 0.0, 0.0]);
            let near = newer_end.unwrap_or_else(|| end(newer, tangent));
            let far = end(&older, tangent);
            out.push(settings.look.piece(near, far));
            newer_end = Some(far);
            if share < 1.0 {
                break;
            }
        }
        let shown = out.get(from..).filter(|shown| !shown.is_empty())?;
        let sum = shown
            .iter()
            .fold([0.0; 3], |sum, piece| add(sum, piece.from.position));
        Some(scale(sum, 1.0 / shown.len() as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(tiling: Tiling, texture_length: f32) -> Look {
        Look {
            image: None,
            enabled: true,
            color: Colors::flat([1.0; 3]),
            transparency: Curve::through(&[(0.0, 0.0), (1.0, 1.0)]),
            hidden: 0.0,
            brightness: 1.0,
            emission: 0.0,
            influence: 0.0,
            nearer: 0.0,
            faces_camera: false,
            tiling,
            texture_length,
        }
    }

    fn close(a: Vector, b: Vector) -> bool {
        length(sub(a, b)) < 0.01
    }

    fn beam_of(settings: &BeamSettings) -> Vec<Ribbon> {
        let mut out = Vec::new();
        let (from, to) = (
            Transform::at([0.0, 0.0, 0.0]),
            Transform::at([10.0, 0.0, 0.0]),
        );
        beam(settings, &from, &to, 0.0, [5.0, 0.0, 20.0], &mut out);
        out
    }

    fn settings() -> BeamSettings {
        BeamSettings {
            look: look(Tiling::Wrap, 2.0),
            segments: 10,
            widths: [1.0, 3.0],
            curves: [0.0, 0.0],
            speed: 1.0,
        }
    }

    #[test]
    fn a_beam_runs_from_one_attachment_to_the_other() {
        let pieces = beam_of(&settings());
        assert_eq!(pieces.len(), 10);
        assert!(close(pieces[0].from.position, [0.0; 3]));
        assert!(close(pieces[9].to.position, [10.0, 0.0, 0.0]));
        for pair in pieces.windows(2) {
            assert_eq!(pair[0].to, pair[1].from);
        }
        // Ten studs of an image two studs long, and its width along Z.
        assert!((pieces[9].to.along - 5.0).abs() < 1e-3);
        assert!(close(pieces[0].from.edge, [0.0, 0.0, -0.5]));
        assert!(close(pieces[9].to.edge, [0.0, 0.0, -1.5]));
        let mut facing = settings();
        facing.look.faces_camera = true;
        assert!(close(
            unit(beam_of(&facing)[4].to.edge, [0.0; 3]),
            [0.0, 1.0, 0.0]
        ));
    }

    #[test]
    fn a_stretched_beam_repeats_its_image_as_told() {
        let mut stretched = settings();
        stretched.look = look(Tiling::Stretch, 3.0);
        assert!((beam_of(&stretched)[9].to.along - 3.0).abs() < 1e-3);
    }

    #[test]
    fn a_curve_leaves_along_the_attachments_x() {
        let mut curved = settings();
        curved.curves = [3.0, 0.0];
        let turned = Transform {
            position: [0.0; 3],
            // Its X is up.
            rotation: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        };
        let mut out = Vec::new();
        let to = Transform::at([10.0, 0.0, 0.0]);
        beam(&curved, &turned, &to, 0.0, [0.0; 3], &mut out);
        let first = sub(out[0].to.position, out[0].from.position);
        assert!(first[1] > first[0].abs());
        assert!(out.iter().any(|piece| piece.to.position[1] > 1.0));
    }

    fn trail(settings: &TrailSettings, seconds: f32, speed: f32) -> (Trail, Vec<Ribbon>) {
        let mut trail = Trail::default();
        for frame in 0..=(seconds * 60.0) as u32 {
            let x = frame as f32 / 60.0 * speed;
            let ends = [[x, 1.0, 0.0], [x, -1.0, 0.0]];
            trail.step(settings, Some(ends), 1.0 / 60.0);
        }
        let mut out = Vec::new();
        trail.show(settings, [0.0, 0.0, 20.0], &mut out);
        (trail, out)
    }

    fn trail_settings() -> TrailSettings {
        TrailSettings {
            look: look(Tiling::Stretch, 1.0),
            lifetime: 1.0,
            least: 0.1,
            most: 0.0,
            width: Curve::through(&[(0.0, 1.0), (1.0, 0.0)]),
        }
    }

    #[test]
    fn a_trail_is_as_long_as_its_life_and_thins_with_age() {
        let settings = trail_settings();
        let (_, pieces) = trail(&settings, 3.0, 6.0);
        let (head, tail) = (pieces[0].from, pieces[pieces.len() - 1].to);
        assert!((head.position[0] - 18.0).abs() < 0.01);
        assert!((tail.position[0] - 12.0).abs() < 0.2, "{tail:?}");
        assert!((length(head.edge) - 1.0).abs() < 0.05 && length(tail.edge) < 0.05);
        assert!(head.color[3] > 250 && tail.color[3] < 6);
        assert!(head.along == 0.0 && (tail.along - 1.0).abs() < 0.05);
    }

    #[test]
    fn a_trail_grows_no_longer_than_it_may() {
        let settings = TrailSettings {
            most: 2.0,
            ..trail_settings()
        };
        let (_, pieces) = trail(&settings, 3.0, 6.0);
        let tail = pieces[pieces.len() - 1].to;
        assert!((tail.position[0] - 16.0).abs() < 0.05, "{tail:?}");
    }

    #[test]
    fn a_trail_laid_on_the_ground_keeps_its_image_there() {
        let mut settings = trail_settings();
        settings.look = look(Tiling::Static, 2.0);
        for seconds in [2.0, 2.5] {
            let (_, pieces) = trail(&settings, seconds, 6.0);
            for piece in pieces {
                assert!((piece.from.along - piece.from.position[0] / 2.0).abs() < 0.01);
            }
        }
    }

    #[test]
    fn a_trail_turned_off_and_on_is_two() {
        let settings = trail_settings();
        let (mut trail, _) = trail(&settings, 0.5, 6.0);
        let off = TrailSettings {
            look: Look {
                enabled: false,
                ..settings.look.clone()
            },
            ..settings.clone()
        };
        trail.step(&off, None, 0.1);
        for x in [20.0, 20.5, 21.0] {
            trail.step(&settings, Some([[x, 1.0, 0.0], [x, -1.0, 0.0]]), 0.1);
        }
        let mut out = Vec::new();
        trail.show(&settings, [0.0, 0.0, 20.0], &mut out);
        assert!(!out.is_empty());
        for piece in &out {
            let gap = (piece.from.position[0] - piece.to.position[0]).abs();
            assert!(gap < 1.0, "nothing joins the two: {piece:?}");
        }
        trail.clear();
        assert_eq!(trail.points.len(), 0);
    }
}
