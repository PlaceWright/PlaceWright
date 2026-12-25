//! What every shader of a frame is told, in the order `globals.wgsl` declares it.

use crate::lighting::light::Lit;
use crate::lighting::shadow::{self, CASCADES};
use crate::lighting::shadow_maps::SHADOW_SIZE;
use crate::math;
use crate::{Detail, Frame};

/// How many studs wide a shadow's edge is at a `ShadowSoftness` of 1.
const SHADOW_EDGE_PER_SOFTNESS: f32 = 3.75;

/// The same, for shadows as soft as voxels.
const VOXEL_EDGE: f32 = 6.0;

/// The widest the sun and the moon are drawn, in degrees.
const WIDEST_BODY: f32 = 60.0;

/// How many cells each sky image is cut into each way to place the stars.
const STAR_CELLS: f32 = 64.0;

/// Floats in the shaders' globals: five matrices and thirty-four groups of four.
pub(crate) const GLOBALS_FLOATS: usize = 5 * 16 + 34 * 4;

/// The shaders' globals for a frame, in the order `globals.wgsl` declares them.
/// `has` says which of the sky's images the renderer holds, in the order of
/// `sky_names`; `roofs` is the map of what stands under a roof, if the frame looks in
/// it; `sky_light` is the light those images give by day.
#[allow(clippy::too_many_arguments)]
pub(crate) fn globals(
    frame: &Frame,
    detail: &Detail,
    lit: &Lit,
    maps: &[shadow::Cascade; CASCADES],
    roofs: Option<&shadow::Cascade>,
    has: &[bool],
    sky_light: &[[f32; 3]; 6],
    aspect: f32,
    shadows: bool,
    encodes: bool,
) -> Vec<f32> {
    let flag = |on: bool| if on { 1.0 } else { 0.0 };
    let mut out = Vec::with_capacity(GLOBALS_FLOATS);
    out.extend(
        math::view_projection(&frame.camera, aspect)
            .iter()
            .flatten(),
    );
    let mut four = |xyz: [f32; 3], w: f32| out.extend([xyz[0], xyz[1], xyz[2], w]);

    let eye = &frame.camera.transform;
    let [wide, high] = frame.camera.half_size(aspect);
    let parallel = frame.camera.parallel.is_some();
    let clear = frame.clear.linear();
    let sky = frame.lighting.sky.as_ref();
    // How many image widths one unit off the middle of the sun or moon is, if the
    // image is there to draw.
    let body = |size: f32, image: usize| {
        let shown = sky.is_some_and(|sky| sky.celestial_bodies_shown);
        let half_width = (size.clamp(0.0, WIDEST_BODY).to_radians() / 2.0).tan();
        if shown && has[image] && half_width > 0.0 {
            0.5 / half_width
        } else {
            0.0
        }
    };

    four(eye.position, lit.exposure);
    four(eye.axis(0).map(|c| c * wide), math::NEAR);
    four(eye.axis(1).map(|c| c * high), math::farthest(&frame.camera));
    four(eye.look(), flag(parallel));
    four(lit.towards_light, if shadows { lit.shadow } else { 0.0 });
    four(lit.light, math::shape(aspect));
    four(lit.ambient, flag(!encodes));
    for (face, by_day) in sky_light.iter().enumerate() {
        // A side with no image is lit by what shows there; one with an image by the
        // image by day and the night sky by night.
        let color = if has[face] {
            [0, 1, 2].map(|c| by_day[c] * lit.day + lit.night_sky[c] * (1.0 - lit.day))
        } else {
            clear
        };
        four(color, 0.0);
    }
    four(
        [lit.sky_light, lit.mirror, lit.mirror_at_a_glance],
        lit.roughness,
    );
    four(lit.haze, lit.haze_per_stud);
    four(clear, lit.day);
    four(lit.night_sky, 0.0);
    four(
        math::unit_or_up(frame.lighting.sun_direction),
        body(sky.map_or(0.0, |sky| sky.sun_angular_size), 6),
    );
    four(
        math::unit_or_up(frame.lighting.moon_direction),
        body(sky.map_or(0.0, |sky| sky.moon_angular_size), 7),
    );
    let stars = sky
        .filter(|sky| sky.celestial_bodies_shown)
        .map_or(0.0, |sky| sky.star_count as f32);
    four(
        [
            1.0,
            lit.moon,
            (stars / (6.0 * STAR_CELLS * STAR_CELLS)).min(1.0),
        ],
        lit.stars,
    );
    four([0, 1, 2].map(|face| flag(has[face])), 0.0);
    four([3, 4, 5].map(|face| flag(has[face])), 0.0);
    for map in maps {
        out.extend(map.matrix.iter().flatten());
    }
    let softness = frame.lighting.shadow_softness.clamp(0.0, 1.0);
    out.extend(maps.map(|map| map.far));
    // How many studs wide a shadow's edge is.
    out.push(if frame.lighting.voxel_shadows {
        VOXEL_EDGE
    } else {
        SHADOW_EDGE_PER_SOFTNESS * softness
    });
    out.extend(maps.map(|map| map.texel));
    out.push(SHADOW_SIZE as f32);
    out.extend([
        flag(detail.shadow_edges),
        detail.relief[0],
        detail.relief[1],
        detail.mirror_steps as f32,
        detail.grass_full,
        detail.grass_reach,
        flag(detail.waves),
        frame.lighting.environment_specular_scale.clamp(0.0, 1.0),
    ]);
    let mut four = |xyz: [f32; 3], w: f32| out.extend([xyz[0], xyz[1], xyz[2], w]);
    let air = &lit.air;
    four([air.starts, air.fog_per_stud, air.haze], air.levelled);
    four(air.decay, air.decays);
    four(air.glare, flag(lit.plain));
    four(lit.from_behind, flag(roofs.is_some()));
    four(lit.indoors.unwrap_or(lit.ambient), 0.0);
    for row in lit.sky_turn {
        four(row, 0.0);
    }
    let nowhere = [[0.0; 4]; 4];
    out.extend(roofs.map_or(nowhere, |map| map.matrix).iter().flatten());
    out
}
