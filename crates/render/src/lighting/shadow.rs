//! Where the sun's shadow maps lie.
//!
//! The sun's shadows come from [`CASCADES`] depth pictures taken from the sun, each
//! covering a slice of what the camera sees: a small sharp one near the eye and wider,
//! coarser ones beyond. Nothing here touches the device.

use crate::lighting::keys::{stir, KEY};
use crate::math::{self, cross, dot, unit, Mat4};
use crate::Camera;

/// How many shadow maps the sun has.
pub const CASCADES: usize = 3;

/// How many shadow maps there are in all: the sun's, then the roofs'.
pub const MAPS: usize = CASCADES + 1;

/// How far to each side of the eye the roofs' map reaches, in studs.
pub const ROOF_REACH: f32 = 160.0;

/// How far towards the sun, beyond what the camera sees, a block still casts a shadow.
pub const BEHIND: f32 = 2048.0;

/// One shadow map: the slice of the view it covers and how the world maps into it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// World space to the map: x and y from -1 to 1 with y up, depth 0 nearest the sun
    /// and 1 farthest.
    pub matrix: Mat4,
    /// The distance from the eye, along its look, where this map ends.
    pub far: f32,
    /// How many studs one texel of the map covers.
    pub texel: f32,
}

/// The sphere round the part of the view between two distances: how far along the look
/// its centre is, and its radius. A sphere, so that turning the camera does not change
/// the map's size.
fn slice_sphere(camera: &Camera, aspect: f32, near: f32, far: f32) -> (f32, f32) {
    let [wide, high] = camera.half_size(aspect);
    // The square of how far a corner is from the look, for each stud ahead, or anywhere
    // for a camera that is parallel.
    let k = wide * wide + high * high;
    if camera.parallel.is_some() {
        return (0.5 * (near + far), (0.25 * (far - near).powi(2) + k).sqrt());
    }
    if k >= (far - near) / (far + near) {
        (far, far * k.sqrt())
    } else {
        let centre = 0.5 * (far + near) * (1.0 + k);
        let radius = 0.5
            * ((far - near).powi(2)
                + 2.0 * (far * far + near * near) * k
                + (far + near).powi(2) * k * k)
                .sqrt();
        (centre, radius)
    }
}

/// The shadow maps for a camera and a light. `towards_light` need not be unit length;
/// `resolution` is the maps' side in texels and `reach` how far from the eye each map
/// reaches, in studs; past the last there are no shadows.
///
/// Each map is square about the sphere round its slice, and moves in whole texels, so
/// a shadow's edge does not crawl as the camera moves.
pub fn cascades(
    camera: &Camera,
    aspect: f32,
    towards_light: [f32; 3],
    resolution: u32,
    reach: [f32; CASCADES],
) -> [Cascade; CASCADES] {
    let aspect = math::shape(aspect);
    // The light's own axes: it looks along its -Z, as a camera does.
    let back = unit(towards_light);
    let hint = if back[1].abs() > 0.99 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let right = unit(cross(hint, back));
    let up = cross(back, right);

    let eye = camera.transform.position;
    let look = camera.transform.look();
    let mut near = math::NEAR;
    reach.map(|far| {
        let (ahead, radius) = slice_sphere(camera, aspect, near, far);
        near = far;
        let centre = [
            eye[0] + look[0] * ahead,
            eye[1] + look[1] * ahead,
            eye[2] + look[2] * ahead,
        ];
        let texel = 2.0 * radius / resolution as f32;
        let snap = |along: f32| (along / texel).round() * texel;
        let (x, y, z) = (
            snap(dot(centre, right)),
            snap(dot(centre, up)),
            dot(centre, back),
        );
        let (nearest, farthest) = (z + radius + BEHIND, z - radius);
        let deep = 1.0 / (nearest - farthest);
        Cascade {
            matrix: [
                [right[0] / radius, up[0] / radius, -back[0] * deep, 0.0],
                [right[1] / radius, up[1] / radius, -back[1] * deep, 0.0],
                [right[2] / radius, up[2] / radius, -back[2] * deep, 0.0],
                [-x / radius, -y / radius, nearest * deep, 1.0],
            ],
            far,
            texel,
        }
    })
}

/// The map of what stands under a roof: the world seen from straight overhead, square
/// about the eye, moving in whole texels as the sun's maps do.
pub fn roofs(camera: &Camera, resolution: u32) -> Cascade {
    let eye = camera.transform.position;
    let texel = 2.0 * ROOF_REACH / resolution as f32;
    let snap = |along: f32| (along / texel).round() * texel;
    let (x, z) = (snap(eye[0]), snap(eye[2]));
    let (nearest, farthest) = (eye[1] + ROOF_REACH + BEHIND, eye[1] - ROOF_REACH);
    let deep = 1.0 / (nearest - farthest);
    Cascade {
        // Right is +X and up the map is -Z.
        matrix: [
            [1.0 / ROOF_REACH, 0.0, 0.0, 0.0],
            [0.0, 0.0, -deep, 0.0],
            [0.0, -1.0 / ROOF_REACH, 0.0, 0.0],
            [-x / ROOF_REACH, z / ROOF_REACH, nearest * deep, 1.0],
        ],
        far: ROOF_REACH,
        texel,
    }
}

/// One block as a shadow map sees it: a key of where it is, its shape and its size,
/// and the texels of the map it can draw into, from `low` up to `high`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cast {
    key: u64,
    low: [f32; 2],
    high: [f32; 2],
}

/// What a shadow map was drawn from: the map's place and the light's way, a number
/// that changes whenever the terrain's ground does, and the blocks that can cast into
/// it, in order of their keys.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Drawn {
    matrix: [[u32; 4]; 4],
    terrain: u64,
    casts: Vec<Cast>,
}

impl Drawn {
    /// What `map` would be drawn from now, with `casts` the blocks that can cast into
    /// it (see [`casts`]) and `terrain` a number that changes whenever the ground drawn
    /// into the maps does.
    pub(crate) fn new(map: &Cascade, terrain: u64, mut casts: Vec<Cast>) -> Drawn {
        casts.sort_by_key(|cast| cast.key);
        Drawn {
            matrix: map.matrix.map(|column| column.map(f32::to_bits)),
            terrain,
            casts,
        }
    }
}

/// How much of a shadow map must be drawn again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Redraw {
    /// None: it would be drawn as it is.
    Nothing,
    /// All of it: it moved, the light turned, the terrain changed, or much moved.
    All,
    /// Only the texels from `x` and `y` across and down, `width` and `height` of them,
    /// where blocks moved, came or went.
    Part {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
}

/// How many texels round what moved are drawn again too: a tap reads a texel past
/// where it falls, and a block's box is turned to the map's texels.
const REDRAW_MARGIN: f32 = 2.0;

/// How much of a map of `side` texels a square must, at the least, be drawn again
/// for the whole map to be: drawing it all costs little more.
const MOST_PART: f32 = 0.25;

/// How much of a shadow map that was drawn from `was`, if anything, must be drawn
/// again for it to show `now`. Only where a block that can cast into it moved, came
/// or went, where it was and where it is, when nothing else changed.
pub(crate) fn redraw(was: Option<&Drawn>, now: &Drawn, side: u32) -> Redraw {
    let Some(was) = was else {
        return Redraw::All;
    };
    if was.matrix != now.matrix || was.terrain != now.terrain {
        return Redraw::All;
    }
    // The blocks in one and not the other, both being in order of their keys.
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    let mut take = |cast: &Cast| {
        for axis in 0..2 {
            low[axis] = low[axis].min(cast.low[axis]);
            high[axis] = high[axis].max(cast.high[axis]);
        }
    };
    let (mut a, mut b) = (was.casts.iter().peekable(), now.casts.iter().peekable());
    loop {
        match (a.peek(), b.peek()) {
            (None, None) => break,
            (Some(old), Some(new)) if old.key == new.key => {
                a.next();
                b.next();
            }
            (Some(old), Some(new)) if old.key < new.key => {
                take(old);
                a.next();
            }
            (Some(old), None) => {
                take(old);
                a.next();
            }
            (_, Some(new)) => {
                take(new);
                b.next();
            }
        }
    }
    if low[0] > high[0] {
        return Redraw::Nothing;
    }
    let side = side as f32;
    let from = low.map(|at| (at - REDRAW_MARGIN).floor().clamp(0.0, side));
    let to = high.map(|at| (at + REDRAW_MARGIN).ceil().clamp(0.0, side));
    let (width, height) = (to[0] - from[0], to[1] - from[1]);
    if width <= 0.0 || height <= 0.0 {
        return Redraw::Nothing;
    }
    if width * height > MOST_PART * side * side {
        return Redraw::All;
    }
    Redraw::Part {
        x: from[0] as u32,
        y: from[1] as u32,
        width: width as u32,
        height: height as u32,
    }
}

/// A matrix that takes what `map` takes to the texels of `part`, of a map of `side`
/// texels, to the whole of clip space, for finding what can draw into that part.
pub(crate) fn part_matrix(map: &Mat4, side: u32, part: [u32; 4]) -> Mat4 {
    let side = side as f32;
    let [x, y, width, height] = part.map(|n| n as f32);
    // The part's middle and half size in the map's clip space, whose y runs up.
    let (cx, hx) = ((x + width / 2.0) / side * 2.0 - 1.0, width / side);
    let (cy, hy) = (1.0 - (y + height / 2.0) / side * 2.0, height / side);
    map.map(|column| {
        [
            (column[0] - cx * column[3]) / hx,
            (column[1] - cy * column[3]) / hy,
            column[2],
            column[3],
        ]
    })
}

/// Floats of an instance that place and shape what it casts: its axes and size, its
/// centre, and the radius its edges are rounded with; see `plan::Plan::push`.
const PLACING: [std::ops::Range<usize>; 2] = [0..15, 32..33];

/// For each map of `side` texels, the blocks that can cast into it: of each draw of
/// the shadow pass, given as its corners of the mesh and its instances, every instance
/// whose box can reach into the map, with a key of where it is, its shape and its size.
pub(crate) fn casts(
    instances: &[f32],
    floats_each: usize,
    draws: &[(std::ops::Range<u32>, std::ops::Range<u32>)],
    maps: &[Cascade],
    side: u32,
) -> Vec<Vec<Cast>> {
    let mut out = vec![Vec::new(); maps.len()];
    for (vertices, range) in draws {
        for instance in range.clone() {
            let Some(floats) = instances
                .get(instance as usize * floats_each..)
                .and_then(|rest| rest.get(..floats_each))
            else {
                continue;
            };
            let mut key = stir(KEY, u64::from(vertices.start));
            key = stir(key, u64::from(vertices.end));
            for range in PLACING {
                for value in &floats[range] {
                    key = stir(key, u64::from(value.to_bits()));
                }
            }
            let centre = [floats[12], floats[13], floats[14]];
            let size = [floats[3], floats[7], floats[11]];
            let radius = 0.5 * math::length(size);
            cast_into(maps, side, key, centre, radius, &mut out);
        }
    }
    out
}

/// Adds what is drawn within `radius` of `centre`, known by `key`, to what casts into
/// each map of `side` texels that it can reach.
pub(crate) fn cast_into(
    maps: &[Cascade],
    side: u32,
    key: u64,
    centre: [f32; 3],
    radius: f32,
    casts: &mut [Vec<Cast>],
) {
    let side = side as f32;
    for (casts, map) in casts.iter_mut().zip(maps) {
        let m = map.matrix;
        // How many of a map's units there are to a stud.
        let scale = math::length([m[0][0], m[1][0], m[2][0]]);
        let at = math::transform_point(&map.matrix, centre);
        // In texels, across and down, as the map is drawn.
        let middle = [(at[0] * 0.5 + 0.5) * side, (0.5 - at[1] * 0.5) * side];
        let half = radius * scale * 0.5 * side;
        let low = middle.map(|m| m - half);
        let high = middle.map(|m| m + half);
        if high[0] >= 0.0 && high[1] >= 0.0 && low[0] <= side && low[1] <= side {
            casts.push(Cast { key, low, high });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REACH: [f32; CASCADES] = crate::Detail::FULL.shadow_reach;
    use crate::math::transform_point;
    use crate::Transform;

    const SUN: [f32; 3] = [-0.558, 0.728, -0.399];

    fn camera() -> Camera {
        Camera {
            // Turned a quarter about Y, off the origin.
            transform: Transform {
                position: [13.0, 9.0, -40.0],
                rotation: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            },
            field_of_view: 70.0,
            ..Camera::default()
        }
    }

    /// The corners of the view at a distance along the look.
    fn corners(camera: &Camera, aspect: f32, distance: f32) -> Vec<[f32; 3]> {
        let tan = (camera.field_of_view.to_radians() / 2.0).tan();
        let mut out = Vec::new();
        for x in [-1.0, 1.0] {
            for y in [-1.0, 1.0] {
                out.push(camera.transform.point_to_world([
                    x * tan * aspect * distance,
                    y * tan * distance,
                    -distance,
                ]));
            }
        }
        out
    }

    #[test]
    fn each_map_holds_its_slice_of_the_view() {
        let (camera, aspect) = (camera(), 16.0 / 9.0);
        let maps = cascades(&camera, aspect, SUN, 2048, REACH);
        let mut near = math::NEAR;
        for map in maps {
            for distance in [near, map.far] {
                for corner in corners(&camera, aspect, distance) {
                    let at = transform_point(&map.matrix, corner);
                    // A texel of slack: the map moves in whole texels.
                    assert!(at[0].abs() <= 1.002 && at[1].abs() <= 1.002, "{at:?}");
                    assert!(at[2] > 0.0 && at[2] < 1.0, "{at:?}");
                    assert_eq!(at[3], 1.0);
                }
            }
            near = map.far;
        }
        assert_eq!(maps.map(|map| map.far), REACH);
    }

    #[test]
    fn a_parallel_view_is_held_by_its_maps_too() {
        let camera = Camera {
            parallel: Some(30.0),
            ..camera()
        };
        let mut near = math::NEAR;
        for map in cascades(&camera, 1.5, SUN, 2048, REACH) {
            for (distance, across, up) in [
                (near, 45.0, 30.0),
                (near, -45.0, 30.0),
                (map.far, 45.0, -30.0),
                (map.far, -45.0, -30.0),
            ] {
                let own = [across, up, -distance];
                let corner = camera.transform.point_to_world(own);
                let at = transform_point(&map.matrix, corner);
                assert!(at[0].abs() <= 1.002 && at[1].abs() <= 1.002, "{at:?}");
            }
            near = map.far;
        }
    }

    #[test]
    fn nearer_the_sun_is_less_deep_and_a_far_caster_is_kept() {
        let camera = camera();
        let map = cascades(&camera, 1.5, SUN, 2048, REACH)[0];
        let ahead = camera.transform.point_to_world([0.0, 0.0, -10.0]);
        let towards = |studs: f32| {
            let sun = unit(SUN);
            [
                ahead[0] + sun[0] * studs,
                ahead[1] + sun[1] * studs,
                ahead[2] + sun[2] * studs,
            ]
        };
        let here = transform_point(&map.matrix, ahead);
        let above = transform_point(&map.matrix, towards(1500.0));
        // Straight towards the sun: the same place in the map, nearer.
        assert!((here[0] - above[0]).abs() < 1e-3 && (here[1] - above[1]).abs() < 1e-3);
        assert!(above[2] < here[2] && above[2] > 0.0);
    }

    #[test]
    fn a_map_moves_in_whole_texels() {
        let mut camera = camera();
        let resolution = 2048;
        for step in 0..5 {
            camera.transform.position[0] += 0.37 * step as f32;
            camera.transform.position[2] -= 0.11 * step as f32;
            for map in cascades(&camera, 1.5, SUN, resolution, REACH) {
                // Where the world's origin falls, in texels from the map's middle.
                let origin = transform_point(&map.matrix, [0.0; 3]);
                for along in [origin[0], origin[1]] {
                    let texels = along * resolution as f32 / 2.0;
                    assert!((texels - texels.round()).abs() < 0.02, "{texels}");
                }
            }
        }
    }

    #[test]
    fn a_texel_is_small_near_the_eye() {
        let maps = cascades(&camera(), 16.0 / 9.0, SUN, 2048, REACH);
        assert!(maps[0].texel < 0.06);
        assert!(maps[0].texel < maps[1].texel && maps[1].texel < maps[2].texel);
    }

    /// One instance of a block of `size` at `centre`, laid out as the plan's.
    fn block(centre: [f32; 3], size: f32) -> Vec<f32> {
        let mut floats = vec![0.0; 36];
        for axis in 0..3 {
            floats[axis * 4 + axis] = 1.0;
            floats[axis * 4 + 3] = size;
        }
        floats[12..15].copy_from_slice(&centre);
        floats
    }

    /// What each map would be drawn from, for blocks in `instances`.
    fn drawn(maps: &[Cascade; CASCADES], instances: &[f32], terrain: u64) -> Vec<Drawn> {
        let draws = [(0..36, 0..(instances.len() / 36) as u32)];
        let casts = casts(instances, 36, &draws, maps, 2048);
        maps.iter()
            .zip(casts)
            .map(|(map, casts)| Drawn::new(map, terrain, casts))
            .collect()
    }

    #[test]
    fn a_map_is_drawn_again_only_where_what_casts_into_it_moved() {
        let camera = camera();
        let maps = cascades(&camera, 1.5, SUN, 2048, REACH);
        // A block just ahead of the eye, in the nearest map, and one far off, in the
        // farthest only.
        let near = camera.transform.point_to_world([0.0, 0.0, -8.0]);
        let far = camera.transform.point_to_world([0.0, 0.0, -400.0]);
        let mut instances = block(near, 2.0);
        instances.extend(block(far, 2.0));
        let before = drawn(&maps, &instances, 7);

        // Nothing changed: no map is drawn.
        let same = drawn(&maps, &instances, 7);
        for (was, now) in before.iter().zip(&same) {
            assert_eq!(redraw(Some(was), now, 2048), Redraw::Nothing);
        }
        // A map never drawn is drawn whole.
        assert_eq!(redraw(None, &same[0], 2048), Redraw::All);

        // The far block moves a little: the nearest map is not drawn, the farthest only
        // round where the block was and is.
        let mut moved = instances.clone();
        moved[36 + 12] += 1.0;
        let after = drawn(&maps, &moved, 7);
        assert_eq!(redraw(Some(&before[0]), &after[0], 2048), Redraw::Nothing);
        let Redraw::Part {
            x,
            y,
            width,
            height,
        } = redraw(Some(&before[2]), &after[2], 2048)
        else {
            panic!("the farthest map should be drawn in part");
        };
        let at = math::transform_point(&maps[2].matrix, far);
        let middle = [(at[0] * 0.5 + 0.5) * 2048.0, (0.5 - at[1] * 0.5) * 2048.0];
        assert!(
            (x as f32) < middle[0] && middle[0] < (x + width) as f32,
            "{x} {width} {middle:?}"
        );
        assert!((y as f32) < middle[1] && middle[1] < (y + height) as f32);
        assert!(width < 32 && height < 32, "{width} {height}");

        // The part's matrix takes the part to the whole of clip space.
        let part = part_matrix(&maps[2].matrix, 2048, [x, y, width, height]);
        let in_part = transform_point(&part, far);
        assert!(
            in_part[0].abs() <= 1.0 && in_part[1].abs() <= 1.0,
            "{in_part:?}"
        );
        let elsewhere = transform_point(&part, near);
        assert!(
            elsewhere[0].abs() > 1.0 || elsewhere[1].abs() > 1.0,
            "{elsewhere:?}"
        );

        // A block comes, or one goes: the same.
        let mut more = instances.clone();
        more.extend(block(far, 1.0));
        assert!(matches!(
            redraw(Some(&before[2]), &drawn(&maps, &more, 7)[2], 2048),
            Redraw::Part { .. }
        ));
        assert!(matches!(
            redraw(
                Some(&before[2]),
                &drawn(&maps, &instances[..36], 7)[2],
                2048
            ),
            Redraw::Part { .. }
        ));

        // The camera moves, or the terrain changes: the whole map is drawn.
        let mut moved = camera;
        moved.transform.position[0] += 3.0;
        let elsewhere = cascades(&moved, 1.5, SUN, 2048, REACH);
        assert_eq!(
            redraw(Some(&before[0]), &drawn(&elsewhere, &instances, 7)[0], 2048),
            Redraw::All
        );
        assert_eq!(
            redraw(Some(&before[0]), &drawn(&maps, &instances, 8)[0], 2048),
            Redraw::All
        );
    }

    #[test]
    fn the_roofs_map_looks_straight_down_about_the_eye() {
        let camera = camera();
        let map = roofs(&camera, 2048);
        let eye = camera.transform.position;
        let at = |off: [f32; 3]| transform_point(&map.matrix, [0, 1, 2].map(|i| eye[i] + off[i]));
        let (here, over) = (at([0.0; 3]), at([0.0, 50.0, 0.0]));
        assert!(here[0].abs() < 1e-3 && here[1].abs() < 1e-3);
        assert!(over[2] < here[2] && over[2] > 0.0 && here[2] < 1.0);
        assert!(at([10.0, 0.0, 0.0])[0] > 0.0 && at([0.0, 0.0, -10.0])[1] > 0.0);
    }

    #[test]
    fn a_sun_straight_overhead_still_gives_maps() {
        for map in cascades(&camera(), 1.0, [0.0, 1.0, 0.0], 1024, REACH) {
            assert!(map.matrix.iter().flatten().all(|value| value.is_finite()));
        }
    }
}
