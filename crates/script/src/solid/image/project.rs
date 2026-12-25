//! An image thrown onto the surface of a mesh, and one taken from it: what a brush that
//! paints on a mesh does.

use placewright_core::picture::{Area, Canvas};
use placewright_core::value::vector::{cross, dot, length, sub};
use placewright_mesh::{Mesh, Transfer, Vertex};

use super::draw::{over, Source};
use super::paint::Paint;

/// Where an image is thrown from, in the mesh's own space: a box about `position` that
/// it fills, the image square to `direction`.
pub(super) struct Projector {
    right: [f32; 3],
    up: [f32; 3],
    direction: [f32; 3],
    position: [f32; 3],
    size: [f32; 3],
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let long = length(v);
    (long.is_finite() && long > 1e-6).then(|| v.map(|n| n / long))
}

impl Projector {
    pub(super) fn new(
        direction: [f32; 3],
        position: [f32; 3],
        size: [f32; 3],
        up: [f32; 3],
    ) -> Result<Projector, String> {
        let direction = unit(direction).ok_or("the Direction has no length")?;
        let right = unit(cross(direction, up)).ok_or("Up is along the Direction or no way")?;
        if !size.iter().all(|side| side.is_finite() && *side > 0.0) {
            return Err("the Size of the projection has to be more than 0".to_owned());
        }
        Ok(Projector {
            right,
            up: cross(right, direction),
            direction,
            position,
            size,
        })
    }

    /// Where a point is in the box: across and down the image, and how far through, each
    /// from 0 to 1.
    fn place(&self, at: [f32; 3]) -> [f32; 3] {
        let from = sub(at, self.position);
        let along = |way, side: f32| dot(from, way) / side;
        [
            0.5 + along(self.right, self.size[0]),
            0.5 - along(self.up, self.size[1]),
            0.5 + along(self.direction, self.size[2]),
        ]
    }

    /// How squarely a surface faces it: the degrees between, 0 for straight at it.
    fn angle(&self, normal: [f32; 3]) -> f32 {
        let toward = -dot(normal, self.direction) / length(normal).max(1e-9);
        toward.clamp(-1.0, 1.0).acos().to_degrees()
    }
}

/// How much is left of what is thrown at a surface at an angle, which fades from
/// `from` degrees and is gone at 90.
fn faded(angle: f32, from: f32) -> f32 {
    if angle >= 90.0 {
        0.0
    } else if angle <= from {
        1.0
    } else {
        (90.0 - angle) / (90.0 - from)
    }
}

/// The share each of three corners has in a point of a plane; `None` outside them.
fn shares(corners: [[f32; 2]; 3], at: [f32; 2]) -> Option<[f32; 3]> {
    let [a, b, c] = corners;
    let turn = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let whole = turn(a, b, c);
    if whole.abs() < 1e-9 {
        return None;
    }
    let shares = [turn(b, c, at), turn(c, a, at), turn(a, b, at)].map(|part| part / whole);
    shares.iter().all(|share| *share >= -1e-4).then_some(shares)
}

fn between<const N: usize>(corners: [[f32; N]; 3], shares: [f32; 3]) -> [f32; N] {
    std::array::from_fn(|n| {
        (0..3)
            .map(|corner| corners[corner][n] * shares[corner])
            .sum()
    })
}

/// What a pixel of the picture is of: how near it is, the point it shows of another
/// image, and how much of that shows. `None` for nothing.
type Hit = Option<(f32, [f32; 2], f32)>;

/// What the pixels of an area show, row by row.
struct Laid {
    area: Area,
    hits: Vec<Hit>,
}

/// The pixels a triangle laid flat over a picture may touch, if any.
fn span(size: [u32; 2], corners: &[[f32; 2]; 3]) -> Option<Area> {
    if !corners.iter().flatten().all(|n| n.is_finite()) {
        return None;
    }
    let mut area = Area {
        at: [0; 2],
        size: [0; 2],
    };
    for axis in 0..2 {
        let along = corners.map(|corner| corner[axis]);
        let low = along.into_iter().fold(f32::INFINITY, f32::min);
        let high = along.into_iter().fold(f32::NEG_INFINITY, f32::max);
        let end = size[axis] as f32;
        let first = low.floor().clamp(0.0, end) as u32;
        area.at[axis] = first;
        area.size[axis] = high.ceil().clamp(0.0, end) as u32 - first;
    }
    (area.pixels() > 0).then_some(area)
}

/// Finds what each pixel shows of triangles laid flat over a picture of `size`, each with
/// its number in the mesh: `of` gives it, for a triangle and the shares its corners have
/// in the pixel's middle. The nearest counts, and of those as near the first.
fn laid(
    size: [u32; 2],
    triangles: impl Iterator<Item = (usize, [[f32; 2]; 3])>,
    of: impl Fn(usize, [f32; 3]) -> Hit,
) -> Option<Laid> {
    let spans = triangles.filter_map(|(index, flat)| Some((index, flat, span(size, &flat)?)));
    let spans: Vec<_> = spans.collect();
    let area = spans.iter().map(|(.., span)| *span);
    let area = area.reduce(|a, b| a.with(&b))?;
    let wide = area.size[0] as usize;
    let mut hits: Vec<Hit> = vec![None; area.pixels() as usize];
    for (index, corners, span) in spans {
        for y in span.at[1]..span.end()[1] {
            for x in span.at[0]..span.end()[0] {
                let Some(shares) = shares(corners, [x as f32 + 0.5, y as f32 + 0.5]) else {
                    continue;
                };
                let Some(hit) = of(index, shares) else {
                    continue;
                };
                let row = (y - area.at[1]) as usize * wide;
                let kept = &mut hits[row + (x - area.at[0]) as usize];
                if kept.is_none_or(|kept| hit.0 < kept.0) {
                    *kept = Some(hit);
                }
            }
        }
    }
    Some(Laid { area, hits })
}

fn corners<const N: usize>(
    mesh: &Mesh,
    index: usize,
    of: impl Fn(&Vertex) -> [f32; N],
) -> [[f32; N]; 3] {
    mesh.triangles[index].map(|vertex| of(&mesh.vertices[vertex as usize]))
}

/// Draws what pixels show over those of a canvas.
fn put(canvas: &Canvas, laid: Option<Laid>, source: &Source, paint: Paint) {
    let Some(Laid { area, hits }) = laid else {
        return;
    };
    let dot = |(n, _): (usize, &Hit)| {
        let n = n as u32;
        Area {
            at: [area.at[0] + n % area.size[0], area.at[1] + n / area.size[0]],
            size: [1, 1],
        }
    };
    let shown = hits.iter().enumerate().filter(|(_, hit)| hit.is_some());
    let Some(shown) = shown.map(dot).reduce(|a, b| a.with(&b)) else {
        return;
    };
    let size = source.size.map(|side| side as f32);
    over(canvas, shown, paint, |x, y| {
        let row = (y - area.at[1]) as usize * area.size[0] as usize;
        let (_, at, cover) = hits[row + (x - area.at[0]) as usize]?;
        // The far edge of an image is still of it.
        let at = [0, 1].map(|n| (at[n] * size[n]).clamp(0.0, size[n] - 1e-3));
        Some((source.at(at, false)?, cover))
    });
}

/// The triangles that may be in a projector's box, each laid flat as `of` lays a corner.
fn near<'a>(
    mesh: &'a Mesh,
    projector: &'a Projector,
    of: impl Fn(&Vertex) -> [f32; 2] + 'a,
) -> impl Iterator<Item = (usize, [[f32; 2]; 3])> + 'a {
    (0..mesh.triangles.len()).filter_map(move |index| {
        let places = corners(mesh, index, |vertex| projector.place(vertex.position));
        let is_past = |axis: usize| {
            places.iter().all(|place| place[axis] < 0.0)
                || places.iter().all(|place| place[axis] > 1.0)
        };
        (!(0..3).any(is_past)).then(|| (index, corners(mesh, index, &of)))
    })
}

/// Throws `decal` onto the surface of a mesh whose image the canvas is.
/// `fade` is the angle it fades from and `strength` how much of it shows.
pub(super) fn draw(
    canvas: &Canvas,
    mesh: &Mesh,
    projector: &Projector,
    decal: &Source,
    (fade, strength): (f32, f32),
    paint: Paint,
) {
    let size = canvas.size().map(|side| side as f32);
    let flat = move |vertex: &Vertex| [vertex.uv[0] * size[0], vertex.uv[1] * size[1]];
    let triangles = near(mesh, projector, flat);
    let hits = laid(canvas.size(), triangles, |index, shares| {
        let at = between(corners(mesh, index, |vertex| vertex.position), shares);
        let [x, y, deep] = projector.place(at);
        if ![x, y, deep].iter().all(|n| (0.0..=1.0).contains(n)) {
            return None;
        }
        let normal = between(corners(mesh, index, |vertex| vertex.normal), shares);
        let cover = faded(projector.angle(normal), fade) * strength;
        (cover > 0.0).then_some((0.0, [x, y], cover))
    });
    put(canvas, hits, decal, paint);
}

/// Takes from `texture`, the image of a mesh, what the projector sees of it.
pub(super) fn sample(
    canvas: &Canvas,
    mesh: &Mesh,
    projector: &Projector,
    texture: &Source,
    fade: f32,
    paint: Paint,
) {
    let size = canvas.size().map(|side| side as f32);
    let triangles = near(mesh, projector, |vertex| {
        let [x, y, _] = projector.place(vertex.position);
        [x * size[0], y * size[1]]
    });
    let hits = laid(canvas.size(), triangles, |index, shares| {
        let place = |vertex: &Vertex| projector.place(vertex.position);
        let [_, _, deep] = between(corners(mesh, index, place), shares);
        if !(0.0..=1.0).contains(&deep) {
            return None;
        }
        let normal = between(corners(mesh, index, |vertex| vertex.normal), shares);
        let cover = faded(projector.angle(normal), fade);
        if cover <= 0.0 {
            return None;
        }
        let uv = between(corners(mesh, index, |vertex| vertex.uv), shares);
        Some((deep, uv, cover))
    });
    put(canvas, hits, texture, paint);
}

/// How far, in pixels, what is carried reaches past the edge of the surface, so that
/// nothing shows between two pieces of it.
const GUTTER: usize = 2;

/// Carries an image from where one set of image coordinates of a mesh has it to where
/// another does, on a clear image as large. Where two surfaces come to one place, that
/// nearer to the cage shows.
pub(super) fn carry(
    source: &Source,
    mesh: &Transfer,
    from: &[[f32; 2]],
    to: &[[f32; 2]],
) -> Vec<u8> {
    let size = source.size.map(|side| side as f32);
    let [wide, high] = source.size.map(|side| side as usize);
    let of = |index: usize| mesh.mesh.triangles[index].map(|corner| corner as usize);
    let flat = |at: [f32; 2]| [at[0] * size[0], at[1] * size[1]];
    let triangles =
        (0..mesh.mesh.triangles.len()).map(|n| (n, of(n).map(|corner| flat(to[corner]))));
    let hits = laid(source.size, triangles, |index, shares| {
        let corners = of(index);
        let [off] = between(corners.map(|corner| [mesh.off[corner]]), shares);
        let at = flat(between(corners.map(|corner| from[corner]), shares));
        Some((off, [0, 1].map(|n| at[n].clamp(0.0, size[n] - 1e-3)), 1.0))
    });
    let mut pixels: Vec<Option<[u8; 4]>> = vec![None; wide * high];
    if let Some(Laid { area, hits }) = hits {
        for (n, hit) in hits.into_iter().enumerate() {
            let Some(color) = hit.and_then(|(_, at, _)| source.at(at, false)) else {
                continue;
            };
            let row = area.at[1] as usize + n / area.size[0] as usize;
            let column = area.at[0] as usize + n % area.size[0] as usize;
            let byte = |n: f32| (n.clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels[row * wide + column] = Some(color.map(byte));
        }
    }
    for _ in 0..GUTTER {
        let before = pixels.clone();
        for (n, pixel) in pixels
            .iter_mut()
            .enumerate()
            .filter(|(_, own)| own.is_none())
        {
            let (x, y) = (n % wide, n / wide);
            let beside = [
                (x > 0).then(|| n - 1),
                (x + 1 < wide).then_some(n + 1),
                (y > 0).then(|| n - wide),
                (y + 1 < high).then_some(n + wide),
            ];
            *pixel = beside.into_iter().flatten().find_map(|n| before[n]);
        }
    }
    pixels
        .into_iter()
        .flat_map(Option::unwrap_or_default)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::paint::{ALPHA_BLEND, DEFAULT};
    use super::*;

    const PAINT: Paint = Paint {
        combine: ALPHA_BLEND,
        alpha: DEFAULT,
    };

    /// Two upright squares of 4 studs that face +Z, one a stud behind the other: the near
    /// one has the left half of the image and the far one the right.
    fn squares() -> Mesh {
        let mut mesh = Mesh::default();
        for (z, left) in [(0.0, 0.0), (-1.0, 0.5)] {
            let first = mesh.vertices.len() as u32;
            for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                mesh.vertices.push(Vertex {
                    position: [x * 4.0 - 2.0, 2.0 - y * 4.0, z],
                    normal: [0.0, 0.0, 1.0],
                    uv: [left + x / 2.0, y],
                    color: [255; 4],
                });
            }
            mesh.triangles.push([first, first + 2, first + 1]);
            mesh.triangles.push([first, first + 3, first + 2]);
        }
        mesh
    }

    fn blank(width: u32, height: u32) -> Canvas {
        Canvas::new([width, height], vec![0; (width * height * 4) as usize]).unwrap()
    }

    fn ahead(position: [f32; 3], side: f32, deep: f32) -> Projector {
        let up = [0.0, 1.0, 0.0];
        Projector::new([0.0, 0.0, -1.0], position, [side, side, deep], up).unwrap()
    }

    fn pixel(canvas: &Canvas, x: usize, y: usize) -> [u8; 4] {
        let at = (y * canvas.size()[0] as usize + x) * 4;
        canvas.rgba()[at..at + 4].try_into().unwrap()
    }

    /// Red on the left and blue on the right.
    fn halves() -> Source {
        Source {
            size: [2, 1],
            rgba: [[255, 0, 0, 255], [0, 0, 255, 255]].concat(),
        }
    }

    #[test]
    fn an_image_is_thrown_onto_the_mesh_where_the_projector_reaches() {
        let texture = blank(16, 8);
        // Two studs wide about the middle, and not as deep as the far square.
        let near = ahead([0.0; 3], 2.0, 1.0);
        draw(&texture, &squares(), &near, &halves(), (90.0, 1.0), PAINT);
        assert_eq!(pixel(&texture, 2, 4), [255, 0, 0, 255], "left stays left");
        assert_eq!(pixel(&texture, 5, 4), [0, 0, 255, 255]);
        assert_eq!(pixel(&texture, 0, 4), [0; 4], "past its side");
        assert_eq!(pixel(&texture, 3, 0), [0; 4], "past its top");
        assert_eq!(pixel(&texture, 11, 4), [0; 4], "past its depth");
        // From behind nothing faces it, and at a half it covers a half.
        let up = [0.0, 1.0, 0.0];
        let behind = Projector::new([0.0, 0.0, 1.0], [0.0; 3], [9.0; 3], up).unwrap();
        let other = blank(16, 8);
        draw(&other, &squares(), &behind, &halves(), (90.0, 1.0), PAINT);
        assert_eq!(pixel(&other, 2, 4), [0; 4]);
        draw(&other, &squares(), &near, &halves(), (90.0, 0.5), PAINT);
        assert_eq!(pixel(&other, 2, 4)[3], 128);
    }

    #[test]
    fn what_is_taken_from_a_mesh_is_the_nearest_surface_s() {
        let mut rgba = Vec::new();
        for _ in 0..8 {
            for x in 0..16 {
                rgba.extend(if x < 8 {
                    [0, 255, 0, 255]
                } else {
                    [9, 9, 9, 255]
                });
            }
        }
        let texture = Source {
            size: [16, 8],
            rgba,
        };
        let brush = blank(4, 4);
        sample(
            &brush,
            &squares(),
            &ahead([0.0; 3], 2.0, 4.0),
            &texture,
            180.0,
            PAINT,
        );
        assert_eq!(pixel(&brush, 1, 2), [0, 255, 0, 255]);
        let deep = blank(4, 4);
        let far = ahead([0.0, 0.0, -1.0], 2.0, 0.5);
        sample(&deep, &squares(), &far, &texture, 180.0, PAINT);
        assert_eq!(pixel(&deep, 1, 2), [9, 9, 9, 255]);
    }

    #[test]
    fn it_fades_with_the_angle() {
        assert_eq!(faded(60.0, 90.0), 1.0);
        assert_eq!(faded(80.0, 70.0), 0.5);
        assert_eq!((faded(90.0, 90.0), faded(45.0, 0.0)), (0.0, 0.5));
        let flat = Projector::new([0.0, 1.0, 0.0], [0.0; 3], [1.0; 3], [0.0, 1.0, 0.0]);
        assert!(flat.is_err());
    }
}
