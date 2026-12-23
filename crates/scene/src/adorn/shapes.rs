//! The shapes adornments are made of, in a space of their own, before they are put in
//! the world.

use std::f32::consts::TAU;

use placewright_core::value::vector::{cross, direction, sub};

/// How many flat sides stand for a whole circle.
const ROUND: usize = 32;

/// A corner: where it is, the way its surface points, and where in an image it is.
pub(super) type Corner = ([f32; 3], [f32; 3], [f32; 2]);

/// Triangles, three corners each, anticlockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Solid(pub Vec<Corner>);

impl Solid {
    /// Adds a flat four-sided face, its corners anticlockwise seen from outside.
    pub fn quad(&mut self, at: [[f32; 3]; 4]) {
        // Two of the corners may be one, so one pair of sides is not enough to go by.
        let normal = direction(cross(sub(at[2], at[0]), sub(at[3], at[1])));
        self.smooth(at, [normal.unwrap_or([0.0, 1.0, 0.0]); 4]);
    }

    /// As [`quad`](Self::quad), with the way the surface points at each corner.
    fn smooth(&mut self, at: [[f32; 3]; 4], normals: [[f32; 3]; 4]) {
        const UV: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        for corners in [[0, 1, 2], [0, 2, 3]] {
            let [a, b, c] = corners.map(|n: usize| at[n]);
            if a != b && b != c && c != a {
                self.0.extend(corners.map(|n| (at[n], normals[n], UV[n])));
            }
        }
    }

    /// A box round a middle.
    pub fn cuboid(&mut self, middle: [f32; 3], size: [f32; 3]) {
        for axis in 0..3 {
            for side in [-1.0, 1.0] {
                self.0.extend(face(middle, size, axis, side).0);
            }
        }
    }

    /// A ball of rings of flat sides.
    pub fn ball(&mut self, middle: [f32; 3], radius: f32) {
        let rings = ROUND / 2;
        let way = |ring: usize, step: usize| {
            let down = TAU / 2.0 * ring as f32 / rings as f32;
            let round = TAU * (step % ROUND) as f32 / ROUND as f32;
            // Sines of half a turn are not quite 0, and the poles must be one point.
            let wide = if ring.is_multiple_of(rings) {
                0.0
            } else {
                down.sin()
            };
            [wide * round.cos(), down.cos(), -wide * round.sin()]
        };
        for ring in 0..rings {
            for step in 0..ROUND {
                let ways = [
                    way(ring + 1, step),
                    way(ring + 1, step + 1),
                    way(ring, step + 1),
                    way(ring, step),
                ];
                let at = ways.map(|way| [0, 1, 2].map(|n| middle[n] + way[n] * radius));
                self.smooth(at, ways);
            }
        }
    }

    /// A tube about Z from `near` to `far`, `angle` degrees round from +X towards +Y,
    /// hollow within `inner`.
    pub fn tube(&mut self, [near, far]: [f32; 2], inner: f32, outer: f32, angle: f32) {
        let angle = angle.clamp(0.0, 360.0);
        let steps = (ROUND as f32 * angle / 360.0).ceil() as usize;
        let way = |step: usize| {
            let round = (angle * step as f32 / steps as f32).to_radians();
            [round.cos(), round.sin(), 0.0]
        };
        let at = |way: [f32; 3], radius: f32, z: f32| [way[0] * radius, way[1] * radius, z];
        for step in 0..steps {
            let (a, b) = (way(step), way(step + 1));
            self.smooth(
                [
                    at(a, outer, near),
                    at(b, outer, near),
                    at(b, outer, far),
                    at(a, outer, far),
                ],
                [a, b, b, a],
            );
            if inner > 0.0 {
                let within = |way: [f32; 3]| way.map(|n| -n);
                self.smooth(
                    [
                        at(a, inner, far),
                        at(b, inner, far),
                        at(b, inner, near),
                        at(a, inner, near),
                    ],
                    [within(a), within(b), within(b), within(a)],
                );
            }
            self.quad([
                at(a, inner, far),
                at(a, outer, far),
                at(b, outer, far),
                at(b, inner, far),
            ]);
            self.quad([
                at(a, inner, near),
                at(b, inner, near),
                at(b, outer, near),
                at(a, outer, near),
            ]);
        }
        if angle < 360.0 && steps > 0 {
            for (way, turned) in [(way(0), false), (way(steps), true)] {
                let mut cut = [
                    at(way, inner, near),
                    at(way, outer, near),
                    at(way, outer, far),
                    at(way, inner, far),
                ];
                if turned {
                    cut.reverse();
                }
                self.quad(cut);
            }
        }
    }

    /// A pointed shape of so many sides on a base at Z = `base`, its point `height`
    /// towards -Z. `open` leaves the base out. A round one's sides shade as one.
    pub fn spike(&mut self, base: f32, radius: f32, height: f32, sides: usize, open: bool) {
        let round = sides >= ROUND;
        // A side of a few-sided one, and not a corner, faces +X.
        let shift = if round { 0.0 } else { 0.5 };
        let way = |step: usize| {
            let round = TAU * (step as f32 + shift) / sides as f32;
            [round.cos(), round.sin(), 0.0]
        };
        let tip = [0.0, 0.0, base - height];
        let slope = |way: [f32; 3]| {
            let out = [way[0] * height, way[1] * height, -radius];
            direction(out).unwrap_or(way)
        };
        for step in 0..sides {
            let ways = [way(step), way(step + 1)];
            let [a, b] = ways.map(|way| [way[0] * radius, way[1] * radius, base]);
            let [first, second] = ways.map(slope);
            if round {
                self.smooth([b, a, tip, tip], [second, first, first, second]);
            } else {
                self.quad([b, a, tip, tip]);
            }
            if !open {
                let middle = [0.0, 0.0, base];
                self.quad([middle, middle, a, b]);
            }
        }
    }

    /// Adds the inside of every surface.
    pub fn with_insides(mut self) -> Solid {
        let inside: Vec<Corner> = self
            .0
            .chunks_exact(3)
            .flat_map(|triangle| [triangle[0], triangle[2], triangle[1]])
            .map(|(at, normal, uv)| (at, normal.map(|n| -n), uv))
            .collect();
        self.0.extend(inside);
        self
    }
}

/// One face of a box round a middle: the one along `axis` on the `side` of -1 or 1.
pub(super) fn face(middle: [f32; 3], size: [f32; 3], axis: usize, side: f32) -> Solid {
    // Counted on from the face's axis the other two go round it anticlockwise.
    let (across, up) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |a: f32, b: f32| {
        let mut at = middle;
        at[axis] += side * size[axis] / 2.0;
        at[across] += a * side * size[across] / 2.0;
        at[up] += b * size[up] / 2.0;
        at
    };
    let mut solid = Solid::default();
    solid.quad([
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(1.0, 1.0),
        corner(-1.0, 1.0),
    ]);
    solid
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_core::value::vector::dot;

    fn made(make: impl FnOnce(&mut Solid)) -> Solid {
        let mut solid = Solid::default();
        make(&mut solid);
        solid
    }

    /// The space a closed shape takes, below 0 if it is inside out.
    fn volume(solid: &Solid) -> f32 {
        let sixths = solid
            .0
            .chunks_exact(3)
            .map(|t| dot(t[0].0, cross(t[1].0, t[2].0)));
        sixths.sum::<f32>() / 6.0
    }

    #[test]
    fn shapes_are_closed_and_face_outwards() {
        let near = |solid: Solid, wanted: f32| {
            let found = volume(&solid);
            assert!((found / wanted - 1.0).abs() < 0.03, "{found} for {wanted}");
            for t in solid.0.chunks_exact(3) {
                let flat = cross(sub(t[1].0, t[0].0), sub(t[2].0, t[0].0));
                assert!(t.iter().all(|corner| dot(corner.1, flat) > 0.0));
            }
        };
        let pi = TAU / 2.0;
        near(made(|s| s.cuboid([5.0, 1.0, 2.0], [1.0, 2.0, 3.0])), 6.0);
        near(made(|s| s.ball([1.0, 2.0, 3.0], 2.0)), pi * 32.0 / 3.0);
        near(made(|s| s.tube([-1.0, 1.0], 0.0, 2.0, 360.0)), pi * 8.0);
        near(made(|s| s.tube([-1.0, 1.0], 1.0, 2.0, 90.0)), pi * 1.5);
        near(made(|s| s.spike(1.0, 1.0, 3.0, ROUND, false)), pi);
        near(made(|s| s.spike(0.0, 1.0, 3.0, 4, false)), 2.0);
    }

    #[test]
    fn a_shape_with_insides_is_seen_from_both_sides() {
        let face = face([0.0; 3], [2.0; 3], 1, 1.0);
        assert_eq!(face.0.len(), 6);
        let both = face.with_insides();
        assert_eq!(both.0.len(), 12);
        assert_eq!(both.0[0].1, [0.0, 1.0, 0.0]);
        assert_eq!(both.0[6].1, [0.0, -1.0, 0.0]);
    }
}
