//! What the interface's shader is told of the plane a layer lies in.

use crate::device::targets::is_srgb;
use crate::gui::quads::Lies;
use crate::math::{self, Mat4};

/// The floats a view's shader is told, and the bytes from one to the next, which the
/// device asks to be a multiple of 256.
pub(super) const VIEW_FLOATS: usize = 24;

pub(super) const VIEW_STRIDE: usize = 256;

/// A view as the shader is told it.
pub(super) struct View {
    matrix: Mat4,
    light: [f32; 3],
    /// What the target takes: 0 sRGB numbers, 1 linear light, 2 sRGB numbers of what
    /// the light leaves.
    takes: f32,
    /// How many pixels wider a quad is drawn for each unit of clip w.
    margin: f32,
}

pub(super) fn push_view(out: &mut Vec<u8>, view: &View) {
    let start = out.len();
    let [r, g, b] = view.light;
    let rest = [r, g, b, 0.0, view.takes, view.margin, 0.0, 0.0];
    let floats = view.matrix.iter().flatten().chain(&rest);
    out.extend(floats.flat_map(|value| value.to_le_bytes()));
    debug_assert_eq!(out.len() - start, VIEW_FLOATS * 4);
    out.resize(start + VIEW_STRIDE, 0);
}

/// The matrix that maps a rectangle of a layer, from `origin` for `size` pixels, over
/// a whole target.
fn flat(origin: [f32; 2], size: [f32; 2]) -> Mat4 {
    let [x, y] = [2.0 / size[0], -2.0 / size[1]];
    [
        [x, 0.0, 0.0, 0.0],
        [0.0, y, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [-origin[0] * x - 1.0, -origin[1] * y + 1.0, 0.0, 1.0],
    ]
}

pub(super) fn screen_view(
    offset: [f32; 2],
    picture: [u32; 2],
    format: wgpu::TextureFormat,
) -> View {
    View {
        matrix: flat(offset.map(|by| -by), picture.map(|side| side as f32)),
        light: [1.0; 3],
        takes: if is_srgb(format) { 1.0 } else { 0.0 },
        margin: 1.0,
    }
}

pub(super) fn group_view(lies: &Lies, canvas: [u32; 2]) -> View {
    View {
        matrix: flat(lies.origin, canvas.map(|side| side as f32 / lies.scale)),
        light: [1.0; 3],
        takes: 0.0,
        margin: 1.0 / lies.scale,
    }
}

/// `pixel` is how many studs a pixel of the picture covers one stud from the eye.
pub(super) fn world_view(
    world: &Mat4,
    pixel: f32,
    [origin, right, down]: [[f32; 3]; 3],
    light: [f32; 3],
    format: wgpu::TextureFormat,
) -> View {
    let four = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let plane = [
        four(right, 0.0),
        four(down, 0.0),
        [0.0; 4],
        four(origin, 1.0),
    ];
    let studs = math::length(right).min(math::length(down));
    View {
        matrix: math::multiply(world, &plane),
        light,
        takes: if is_srgb(format) { 1.0 } else { 2.0 },
        // A little more than a pixel, for a layer seen at a slant.
        margin: if studs > 0.0 {
            1.5 * pixel / studs
        } else {
            0.0
        },
    }
}
