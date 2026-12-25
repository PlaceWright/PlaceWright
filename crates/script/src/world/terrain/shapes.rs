//! The shapes a script fills with a material, and the crater of an explosion.

use mlua::{Lua, MultiValue};
use placewright_core::value::CFrame;
use placewright_core::InstanceId;
use placewright_terrain::{Grid, Material, Voxel};

use super::amounts::{ceiling_amount, merge, shape_amount};
use super::{live, material, nothing, EXTENT, STUDS};
use crate::runtime::call::{fail, Args};
use crate::runtime::Shared;
use crate::world::cells::expect;

/// How near a turned wedge comes to a voxel's side, in studs, before it counts as
/// touching it: more than a turned frame's rounding.
const TOUCH: f64 = 1e-4;

/// A shape to fill, in studs.
enum Shape {
    Block {
        frame: CFrame,
        half: [f64; 3],
    },
    Ball {
        centre: [f64; 3],
        radius: f64,
    },
    Cylinder {
        frame: CFrame,
        half_height: f64,
        radius: f64,
    },
    Wedge {
        frame: CFrame,
        half: [f64; 3],
    },
}

/// A point in a frame's own space.
fn local(frame: &CFrame, point: [f64; 3]) -> [f64; 3] {
    let d: [f64; 3] = std::array::from_fn(|i| point[i] - f64::from(frame.position[i]));
    std::array::from_fn(|a| (0..3).map(|i| f64::from(frame.rotation[i][a]) * d[i]).sum())
}

/// The voxels within `reach` studs of a box in a frame, of half extents `half`.
fn frame_bounds(frame: &CFrame, half: [f64; 3], reach: f64) -> ([i32; 3], [i32; 3]) {
    let mut low = [0; 3];
    let mut high = [0; 3];
    for i in 0..3 {
        let width: f64 = (0..3)
            .map(|a| f64::from(frame.rotation[i][a]).abs() * half[a])
            .sum();
        let centre = f64::from(frame.position[i]);
        low[i] = cell_at(centre - width - reach);
        high[i] = cell_at(centre + width + reach);
    }
    (low, high)
}

/// The voxel that holds a coordinate, held within the terrain's extents.
fn cell_at(studs: f64) -> i32 {
    (studs / STUDS)
        .floor()
        .clamp(f64::from(-EXTENT), f64::from(EXTENT - 1)) as i32
}

impl Shape {
    /// The box of voxels the shape may touch.
    fn bounds(&self) -> ([i32; 3], [i32; 3]) {
        let reach = STUDS / 2.0;
        match self {
            // A turned block touches only the voxels its box along the world's axes
            // does, so the voxels off its corners stay as they were.
            Shape::Block { frame, half } => frame_bounds(frame, *half, 0.0),
            Shape::Wedge { frame, half } => frame_bounds(frame, *half, reach),
            Shape::Ball { centre, radius } => {
                let r = radius.abs() + reach;
                (
                    centre.map(|c| cell_at(c - r)),
                    centre.map(|c| cell_at(c + r)),
                )
            }
            Shape::Cylinder {
                frame,
                half_height,
                radius,
            } => {
                let r = radius.abs();
                frame_bounds(frame, [r, *half_height, r], reach)
            }
        }
    }

    /// How much of the voxel centred at a point the shape fills, from 0 to 1; 0 or
    /// less leaves the voxel alone.
    fn amount(&self, point: [f64; 3]) -> f64 {
        let half_voxel = STUDS / 2.0;
        let q = match self {
            // Each axis covers what the block and the voxel share along it; the
            // block covers the least of the three. Only voxels within the block's
            // box along the world's axes are touched: see `bounds`.
            Shape::Block { frame, half } => {
                let p = local(frame, point);
                (0..3)
                    .map(|a| {
                        let shared =
                            (p[a] + half_voxel).min(half[a]) - (p[a] - half_voxel).max(-half[a]);
                        shared.max(0.0) / STUDS
                    })
                    .fold(f64::INFINITY, f64::min)
            }
            // Half full where the surface passes through the voxel's centre.
            Shape::Ball { centre, radius } => {
                let distance = (0..3)
                    .map(|a| (point[a] - centre[a]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                (radius - distance) / STUDS + 0.5
            }
            // Only voxels whose centre is within its height; empty where the round
            // side passes through the voxel's centre.
            Shape::Cylinder {
                frame,
                half_height,
                radius,
            } => {
                let p = local(frame, point);
                if p[1].abs() > half_height + 1e-6 {
                    return 0.0;
                }
                (radius - (p[0] * p[0] + p[2] * p[2]).sqrt()) / STUDS
            }
            // Every voxel the wedge's box touches, filled to the slope as it is at the
            // voxel's side nearer the low end, and no more than the wedge covers of it
            // along the wedge's width. The slope rises along the frame's Z.
            Shape::Wedge { frame, half } => {
                let p = local(frame, point);
                if (0..3).any(|a| p[a].abs() >= half[a] + half_voxel - TOUCH) {
                    return 0.0;
                }
                let top = -half[1] + half[1] * (p[2] - half_voxel + half[2]) / half[2];
                let across = (p[0] + half_voxel).min(half[0]) - (p[0] - half_voxel).max(-half[0]);
                let q = ((top - p[1]) / STUDS + 0.5).min(across / STUDS);
                if q < TOUCH {
                    return 0.0;
                }
                q
            }
        };
        q.min(1.0)
    }

    fn quantise(&self, q: f64) -> u8 {
        match self {
            Shape::Cylinder { .. } => ceiling_amount(q),
            _ => shape_amount(q),
        }
    }

    /// The voxels an upright block fills whole, if any.
    fn inside(&self) -> Option<([i32; 3], [i32; 3])> {
        let Shape::Block { frame, half } = self else {
            return None;
        };
        if frame.rotation != CFrame::IDENTITY.rotation {
            return None;
        }
        let mut low = [0; 3];
        let mut high = [0; 3];
        for a in 0..3 {
            let centre = f64::from(frame.position[a]);
            low[a] = ((centre - half[a]) / STUDS).ceil().max(f64::from(-EXTENT)) as i32;
            high[a] =
                (((centre + half[a]) / STUDS).floor() - 1.0).min(f64::from(EXTENT - 1)) as i32;
        }
        (0..3).all(|a| low[a] <= high[a]).then_some((low, high))
    }
}

/// The parts of a box of voxels outside a box within it.
fn shell(
    low: [i32; 3],
    high: [i32; 3],
    inner_low: [i32; 3],
    inner_high: [i32; 3],
) -> Vec<([i32; 3], [i32; 3])> {
    let (l, h, il, ih) = (low, high, inner_low, inner_high);
    let mut parts = Vec::new();
    let mut add = |from: [i32; 3], to: [i32; 3]| {
        if (0..3).all(|a| from[a] <= to[a]) {
            parts.push((from, to));
        }
    };
    add(l, [il[0] - 1, h[1], h[2]]);
    add([ih[0] + 1, l[1], l[2]], h);
    add([il[0], l[1], l[2]], [ih[0], il[1] - 1, h[2]]);
    add([il[0], ih[1] + 1, l[2]], [ih[0], h[1], h[2]]);
    add([il[0], il[1], l[2]], [ih[0], ih[1], il[2] - 1]);
    add([il[0], il[1], ih[2] + 1], [ih[0], ih[1], h[2]]);
    parts
}

pub(super) fn centre_of(at: [i32; 3]) -> [f64; 3] {
    at.map(|v| (f64::from(v) + 0.5) * STUDS)
}

/// Fills a shape with a material.
fn fill_shape(grid: &mut Grid, shape: &Shape, material: Material) {
    let (low, high) = shape.bounds();
    let edit = |grid: &mut Grid, low: [i32; 3], high: [i32; 3]| {
        grid.edit(low, high, |at, old| {
            let q = shape.amount(centre_of(at));
            if q > 0.0 {
                merge(old, material, q, shape.quantise(q))
            } else {
                old
            }
        });
    };
    // A voxel the block fills whole ends full of a solid, or empty, whatever it held.
    if material != Material::WATER {
        if let Some((inner_low, inner_high)) = shape.inside() {
            let voxel = if material == Material::AIR {
                Voxel::EMPTY
            } else {
                Voxel::full(material)
            };
            grid.fill(inner_low, inner_high, voxel);
            for (from, to) in shell(low, high, inner_low, inner_high) {
                edit(grid, from, to);
            }
            return;
        }
    }
    edit(grid, low, high);
}

/// Takes a ball out of the solid ground, as an explosion does. Water stays, and is what
/// is left where it stood among the ground.
pub(crate) fn crater(
    s: &Shared,
    id: InstanceId,
    centre: [f32; 3],
    radius: f32,
) -> mlua::Result<()> {
    if radius.is_nan() || radius <= 0.0 || !centre.iter().all(|n| n.is_finite()) {
        return Ok(());
    }
    let shape = Shape::Ball {
        centre: centre.map(f64::from),
        radius: f64::from(radius),
    };
    let (low, high) = shape.bounds();
    let live = live(s, id)?;
    live.borrow_mut().grid_mut().edit(low, high, |at, old| {
        let q = shape.amount(centre_of(at));
        if q <= 0.0 || old.solid == 0 {
            return old;
        }
        let left = merge(old, Material::AIR, q, shape.quantise(q));
        Voxel {
            liquid: old.liquid,
            ..left
        }
    });
    Ok(())
}

// ----- Methods -----

fn fill(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    shape: Shape,
    material: Material,
) -> mlua::Result<MultiValue> {
    let live = live(s, id)?;
    fill_shape(live.borrow_mut().grid_mut(), &shape, material);
    nothing(lua)
}

pub(super) fn fill_block(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    expect(args, 3)?;
    let frame = args.cast_cframe(1)?;
    let size = args.cast_vector3(2)?;
    let material = material(s, args, 3)?;
    if size.iter().any(|n| n.is_nan() || *n <= 0.0) {
        return fail("Extents cannot be empty");
    }
    let half = size.map(|n| f64::from(n) / 2.0);
    fill(lua, s, id, Shape::Block { frame, half }, material)
}

pub(super) fn fill_ball(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    expect(args, 3)?;
    let centre = args.cast_vector3(1)?.map(f64::from);
    let radius = args.cast_number(2)?;
    let material = material(s, args, 3)?;
    if !radius.is_finite() || centre.iter().any(|n| !n.is_finite()) {
        return nothing(lua);
    }
    fill(lua, s, id, Shape::Ball { centre, radius }, material)
}

pub(super) fn fill_cylinder(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    expect(args, 4)?;
    let frame = args.cast_cframe(1)?;
    let height = args.cast_number(2)?;
    let radius = args.cast_number(3)?;
    let material = material(s, args, 4)?;
    if !height.is_finite() || !radius.is_finite() {
        return nothing(lua);
    }
    let shape = Shape::Cylinder {
        frame,
        half_height: height.abs() / 2.0,
        radius,
    };
    fill(lua, s, id, shape, material)
}

pub(super) fn fill_wedge(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    expect(args, 3)?;
    let frame = args.cast_cframe(1)?;
    let size = args.cast_vector3(2)?;
    let material = material(s, args, 3)?;
    if size.iter().any(|n| n.is_nan() || *n <= 0.0) {
        return fail("Extents cannot be empty");
    }
    let half = size.map(|n| f64::from(n) / 2.0);
    fill(lua, s, id, Shape::Wedge { frame, half }, material)
}
