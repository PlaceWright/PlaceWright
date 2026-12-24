//! Which highlight is before which, and what of the picture they reach.

use crate::math::{self, Mat4};
use crate::{Block, Highlight};

/// The side of the squares the picture is parted in, in pixels, to lay highlights only
/// where there are any.
const SQUARE: u32 = 32;

/// How far `eye` is from the nearest point of a block, 0 inside it.
fn distance(block: &Block, eye: [f32; 3]) -> f32 {
    let at = &block.transform;
    let off = [0, 1, 2].map(|i| eye[i] - at.position[i]);
    (0..3)
        .map(|axis| {
            let along: f32 = (0..3).map(|row| at.rotation[row][axis] * off[row]).sum();
            let beyond = (along.abs() - block.size[axis] / 2.0).max(0.0);
            beyond * beyond
        })
        .sum::<f32>()
        .sqrt()
}

/// The numbers of a frame's highlights, from the front, 1 the nearest: those that show
/// through everything before those that do not, each before what it is inside, and
/// otherwise by how near the nearest thing it marks is. By the highlight's place in the
/// frame.
pub(super) fn numbers(highlights: &[Highlight], blocks: &[Block], eye: [f32; 3]) -> Vec<u32> {
    let away = |highlight: &Highlight| {
        let of = highlight.blocks.iter().filter_map(|at| blocks.get(*at));
        of.map(|block| distance(block, eye))
            .fold(f32::INFINITY, f32::min)
    };
    let mut keys: Vec<(bool, f32, usize)> =
        highlights.iter().map(|h| (!h.on_top, away(h), 0)).collect();
    // One inside another is no farther than it, and deeper.
    for (at, highlight) in highlights.iter().enumerate() {
        let (mut outer, mut deep) = (highlight.inside, 0);
        while let Some(this) = outer.filter(|_| deep < highlights.len()) {
            deep += 1;
            keys[at].1 = highlights.get(this).map_or(keys[at].1, |h| {
                outer = h.inside;
                keys[at].1.min(away(h))
            });
            if this >= highlights.len() {
                break;
            }
        }
        keys[at].2 = deep;
    }
    let mut order: Vec<usize> = (0..highlights.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (keys[*a], keys[*b]);
        (a.0.cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
            .then(b.2.cmp(&a.2))
    });
    let mut numbers = vec![0; highlights.len()];
    for (number, at) in order.into_iter().enumerate() {
        numbers[at] = number as u32 + 1;
    }
    numbers
}

/// The box round a block in the world.
pub(super) fn bounds(block: &Block) -> ([f32; 3], [f32; 3]) {
    let at = &block.transform;
    let half = [0, 1, 2].map(|row| {
        (0..3)
            .map(|axis| (at.rotation[row][axis] * block.size[axis]).abs() / 2.0)
            .sum::<f32>()
    });
    (
        [0, 1, 2].map(|i| at.position[i] - half[i]),
        [0, 1, 2].map(|i| at.position[i] + half[i]),
    )
}

/// The part of a picture of `size` pixels that a box in the world falls on, as left, top,
/// right and bottom, widened by `margin`. All of it where the box reaches behind the eye.
pub(super) fn covered(
    (low, high): ([f32; 3], [f32; 3]),
    view: &Mat4,
    size: [u32; 2],
    margin: f32,
) -> Option<[u32; 4]> {
    let whole = [0, 0, size[0], size[1]];
    let (width, height) = (size[0] as f32, size[1] as f32);
    let mut part = [f32::INFINITY, f32::INFINITY, 0.0_f32, 0.0_f32];
    for corner in 0..8 {
        let at = [0, 1, 2].map(|i| {
            if corner >> i & 1 == 0 {
                low[i]
            } else {
                high[i]
            }
        });
        let [x, y, _, w] = math::transform_point(view, at);
        if !(w > math::NEAR && x.is_finite() && y.is_finite()) {
            return Some(whole);
        }
        let across = (x / w + 1.0) / 2.0 * width;
        let down = (1.0 - y / w) / 2.0 * height;
        part = [
            part[0].min(across),
            part[1].min(down),
            part[2].max(across),
            part[3].max(down),
        ];
    }
    let left = (part[0] - margin).floor().clamp(0.0, width) as u32;
    let top = (part[1] - margin).floor().clamp(0.0, height) as u32;
    let right = (part[2] + margin).ceil().clamp(0.0, width) as u32;
    let bottom = (part[3] + margin).ceil().clamp(0.0, height) as u32;
    (right > left && bottom > top).then_some([left, top, right, bottom])
}

/// The squares of a picture of `size` pixels that any of `areas` touches, as rectangles
/// that do not overlap: left, top, width and height.
pub(super) fn squares(areas: impl Iterator<Item = [u32; 4]>, size: [u32; 2]) -> Vec<[u32; 4]> {
    let across = size[0].div_ceil(SQUARE) as usize;
    let down = size[1].div_ceil(SQUARE) as usize;
    let mut touched = vec![false; across * down];
    for [left, top, right, bottom] in areas {
        for row in top / SQUARE..bottom.div_ceil(SQUARE) {
            let start = row as usize * across;
            let columns = (left / SQUARE) as usize..right.div_ceil(SQUARE) as usize;
            touched[start..][columns].fill(true);
        }
    }
    // Each run along a row is one, and goes on down while the next row has the same.
    let mut parts: Vec<[u32; 4]> = Vec::new();
    for (row, line) in touched.chunks(across.max(1)).enumerate() {
        let top = row as u32 * SQUARE;
        let height = SQUARE.min(size[1] - top);
        let mut left = 0;
        for run in line.chunk_by(|a, b| a == b) {
            let right = (left + run.len() as u32 * SQUARE).min(size[0]);
            if run[0] {
                let above = parts
                    .iter_mut()
                    .rev()
                    .find(|p| p[0] == left && p[2] == right - left && p[1] + p[3] == top);
                match above {
                    Some(above) => above[3] += height,
                    None => parts.push([left, top, right - left, height]),
                }
            }
            left = right;
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Color, Finish, Material, Shape, Transform};

    fn block(z: f32) -> Block {
        Block {
            transform: Transform::at([0.0, 0.0, z]),
            size: [2.0; 3],
            shape: Shape::Block,
            bevel: 0.0,
            color: Color::WHITE,
            transparency: 0.0,
            cast_shadow: true,
            faded_here: false,
            material: Material::Plastic,
            reflectance: 0.0,
            finish: [Finish::Smooth; 6],
            surfaces: Vec::new(),
            model: None,
        }
    }

    fn highlight(blocks: Vec<usize>, on_top: bool, inside: Option<usize>) -> Highlight {
        Highlight {
            fill: Color::WHITE,
            fill_transparency: 0.5,
            outline: Color::WHITE,
            outline_transparency: 0.0,
            on_top,
            inside,
            blocks,
        }
    }

    #[test]
    fn highlights_are_numbered_from_the_front() {
        let blocks = [block(-10.0), block(-30.0), block(-20.0), block(-40.0)];
        let of = |list: &[Highlight]| numbers(list, &blocks, [0.0; 3]);
        let list = [
            highlight(vec![0], false, None),
            highlight(vec![1], false, None),
            highlight(vec![2], false, None),
        ];
        assert_eq!(of(&list), [1, 3, 2]);
        // One that shows through everything is before the nearest that does not.
        let list = [
            highlight(vec![0], false, None),
            highlight(vec![3], true, None),
            highlight(vec![2], true, None),
        ];
        assert_eq!(of(&list), [3, 2, 1]);
        // One inside another is before it, though what it marks is farther off.
        let list = [
            highlight(vec![0, 1], false, None),
            highlight(vec![3], false, Some(0)),
            highlight(vec![2], false, None),
        ];
        assert_eq!(of(&list), [2, 1, 3]);
        assert_eq!(of(&[]), [0; 0]);
    }

    #[test]
    fn only_the_part_of_the_picture_they_reach_is_covered() {
        let camera = Camera {
            transform: Transform::IDENTITY,
            field_of_view: 90.0,
            ..Camera::default()
        };
        let view = math::view_projection(&camera, 2.0);
        let size = [200, 100];
        // Two studs wide and its face nine away: from 45 to 55 of the 100 rows.
        let part = covered(bounds(&block(-10.0)), &view, size, 2.0).unwrap();
        assert_eq!(part, [92, 42, 108, 58]);
        // One that reaches behind the eye may cover anything.
        let part = covered(bounds(&block(0.0)), &view, size, 2.0);
        assert_eq!(part, Some([0, 0, 200, 100]));
        let mut beside = block(-10.0);
        beside.transform.position[0] = 90.0;
        assert_eq!(covered(bounds(&beside), &view, size, 2.0), None);
    }

    #[test]
    fn the_squares_they_touch_are_each_laid_once() {
        let of = |areas: &[[u32; 4]]| squares(areas.iter().copied(), [100, 90]);
        assert_eq!(of(&[]), [[0; 4]; 0]);
        assert_eq!(of(&[[0, 0, 100, 90]]), [[0, 0, 100, 90]]);
        assert_eq!(of(&[[33, 5, 40, 40]]), [[32, 0, 32, 64]]);
        // Two that overlap, and one in the last corner.
        let parts = of(&[[0, 0, 40, 10], [10, 0, 20, 60], [97, 88, 100, 90]]);
        assert_eq!(parts, [[0, 0, 64, 32], [0, 32, 32, 32], [96, 64, 4, 26]]);
    }
}
