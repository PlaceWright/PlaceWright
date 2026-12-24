//! How a mesh's image, shading and colours lie over one of its triangles, as numbers
//! that hold at every point of it: a piece cut from it needs nothing worked out again.

use std::collections::HashMap;
use std::rc::Rc;

use super::{cross, dot, sub, Point};
use crate::Vertex;

/// Image coordinates, a normal, and a colour with its alpha.
const COUNT: usize = 9;
const NORMAL: usize = 2;
const COLOR: usize = 5;

/// Each number as how fast it grows along each axis, and what it is at the origin.
#[derive(Clone, Debug)]
pub(super) struct Laid([[f64; 4]; COUNT]);

fn numbers(of: &Vertex) -> [f64; COUNT] {
    let ([u, v], [x, y, z]) = (of.uv.map(f64::from), of.normal.map(f64::from));
    let [r, g, b, a] = of.color.map(f64::from);
    [u, v, x, y, z, r, g, b, a]
}

impl Laid {
    /// As a triangle has them at its corners. `None` for one with no area.
    pub(super) fn over(at: [Point; 3], corners: [&Vertex; 3]) -> Option<Laid> {
        let (one, two) = (sub(at[1], at[0]), sub(at[2], at[0]));
        let normal = cross(one, two);
        let area = dot(normal, normal);
        if area <= 0.0 || !area.is_normal() {
            return None;
        }
        let ways = [cross(two, normal), cross(normal, one)].map(|way| way.map(|n| n / area));
        let of = corners.map(numbers);
        Some(Laid(std::array::from_fn(|n| {
            let grown = [of[1][n] - of[0][n], of[2][n] - of[0][n]];
            let [x, y, z] = [0, 1, 2].map(|i| ways[0][i] * grown[0] + ways[1][i] * grown[1]);
            [x, y, z, of[0][n] - dot([x, y, z], at[0])]
        })))
    }

    /// The same over the triangle stretched, turned and moved.
    pub(super) fn placed(&self, size: Point, turn: [[f32; 3]; 3], to: [f32; 3]) -> Laid {
        let part = |n: f64, by: f64| if by == 0.0 { 0.0 } else { n / by };
        let turned = |v: Point| turn.map(|row| dot(row.map(f64::from), v));
        let mut rows = self.0.map(|[x, y, z, off]| {
            let [x, y, z] = turned([part(x, size[0]), part(y, size[1]), part(z, size[2])]);
            [x, y, z, off - dot([x, y, z], to.map(f64::from))]
        });
        // A normal is stretched the other way about, and turned with the rest.
        let own: [[f64; 4]; 3] =
            std::array::from_fn(|axis| rows[NORMAL + axis].map(|n| part(n, size[axis])));
        for (axis, row) in turn.iter().enumerate() {
            let row = row.map(f64::from);
            rows[NORMAL + axis] =
                std::array::from_fn(|n| (0..3).map(|from| row[from] * own[from][n]).sum());
        }
        Laid(rows)
    }

    /// The same over the triangle made larger every way alike.
    pub(super) fn sized(&self, by: f64) -> Laid {
        Laid(self.0.map(|[x, y, z, off]| [x / by, y / by, z / by, off]))
    }

    /// The same with every point at the start of the image.
    pub(super) fn without_image(&self) -> Laid {
        let mut rows = self.0;
        rows[..NORMAL].fill([0.0; 4]);
        Laid(rows)
    }

    /// The same with the triangle facing the other way.
    pub(super) fn turned(&self) -> Laid {
        let mut rows = self.0;
        for row in &mut rows[NORMAL..COLOR] {
            *row = row.map(|n| -n);
        }
        Laid(rows)
    }

    /// The vertex at a point of the triangle, whose own normal is `flat`.
    pub(super) fn at(&self, at: Point, flat: Point) -> Vertex {
        let n = self.0.map(|[x, y, z, off]| dot([x, y, z], at) + off);
        let normal = [n[NORMAL], n[NORMAL + 1], n[NORMAL + 2]];
        let length = dot(normal, normal).sqrt();
        let normal = if length.is_normal() && dot(normal, flat) > 0.0 {
            normal.map(|n| n / length)
        } else {
            flat
        };
        Vertex {
            position: [0.0; 3],
            normal: normal.map(|n| n as f32),
            uv: [n[0] as f32, n[1] as f32],
            color: std::array::from_fn(|c| n[COLOR + c].round().clamp(0.0, 255.0) as u8),
        }
    }
}

/// How each triangle's pieces lie once all are moved: what was one stays one, by which
/// the pieces are known for the same triangle's.
#[derive(Default)]
pub(super) struct Relaid(HashMap<*const Laid, Rc<Laid>>);

impl Relaid {
    pub(super) fn of(
        &mut self,
        laid: &Option<Rc<Laid>>,
        moved: impl Fn(&Laid) -> Laid,
    ) -> Option<Rc<Laid>> {
        let laid = laid.as_ref()?;
        let known = self.0.entry(Rc::as_ptr(laid));
        Some(Rc::clone(known.or_insert_with(|| Rc::new(moved(laid)))))
    }
}
