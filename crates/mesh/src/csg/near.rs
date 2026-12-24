//! How far a point is from the surface of a solid.

use super::{cross, dot, sub, Face, Point, Solid};

/// The square of how far a point is from a stretch between two others.
fn from_side(at: Point, one: Point, two: Point) -> f64 {
    let (along, to) = (sub(two, one), sub(at, one));
    let long = dot(along, along);
    let share = if long > 0.0 {
        (dot(to, along) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let off = [0, 1, 2].map(|axis| to[axis] - along[axis] * share);
    dot(off, off)
}

impl Face {
    /// The square of how far a point is from the nearest of the face.
    fn from(&self, at: Point) -> f64 {
        let ends = self.corners.iter().zip(self.corners.iter().cycle().skip(1));
        let over = ends.clone().all(|(one, two)| {
            let inward = cross(self.plane.normal, sub(*two, *one));
            dot(inward, sub(at, *one)) >= 0.0
        });
        if over {
            let off = dot(self.plane.normal, at) - self.plane.off;
            return off * off;
        }
        let sides = ends.map(|(one, two)| from_side(at, *one, *two));
        sides.fold(f64::INFINITY, f64::min)
    }
}

impl Solid {
    /// How far a point is from the nearest of the surface, from either side. Without end
    /// for an empty solid.
    pub fn distance(&self, at: [f64; 3]) -> f64 {
        let faces = self.faces.iter().map(|face| face.from(at));
        faces.fold(f64::INFINITY, f64::min).sqrt()
    }
}
