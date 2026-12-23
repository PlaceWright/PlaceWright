//! The lights in the world on the device: what each shader is told of them, which of
//! them can reach each tile of the picture, and their shadow maps.
//!
//! The picture is cut into tiles, and each tile told which lights can reach what it
//! may show, so a pixel works out only those. A light with shadows has one map, or six
//! for a point, drawn again only when the light or what stands in its reach changes.

use std::rc::Rc;

use crate::effects::{away, Effects, LightShape, LocalLight};
use crate::frame::plan::srgb_to_linear;
use crate::math::{self, Mat4};
use crate::{Camera, Detail, Transform};

/// The most lights a frame is lit by, and the most shadow maps they have.
pub(crate) const LIGHTS: usize = 64;
pub(crate) const LAYERS: usize = 24;
/// The side of each shadow map, in texels.
const SIDE: u32 = 512;
/// How many tiles the picture is cut into.
const ACROSS: usize = 32;
const DOWN: usize = 18;
/// The nearest a light's shadow map sees, in studs.
const NEAREST: f32 = 0.1;
/// How bright a light with a `Brightness` of 1 is on a face beside it.
const LIGHT_PER_BRIGHTNESS: f32 = 1.0;

const TILE_VECTORS: usize = ACROSS * DOWN / 2;
/// Bytes the shaders are told.
const BYTES: usize = 16 + LIGHTS * 80 + LAYERS * 64 + TILE_VECTORS * 16;

/// The shader of the lights, with the constants it is written with put first.
pub(crate) fn source() -> String {
    format!(
        "const LIGHTS: u32 = {LIGHTS}u;\nconst LIGHT_LAYERS: u32 = {LAYERS}u;\nconst TILES_ACROSS: u32 = {ACROSS}u;\nconst TILES_DOWN: u32 = {DOWN}u;\nconst TILE_VECTORS: u32 = {TILE_VECTORS}u;\n{}",
        include_str!("local_lights.wgsl")
    )
}

/// The entries of the globals' bind group that tell of the lights.
pub(crate) fn entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    [
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
    ]
}

/// One shadow map to draw: which, how the world maps into it, and the ball round its
/// light in which what stands casts into it.
pub(crate) struct Map {
    pub layer: usize,
    pub matrix: Mat4,
    pub middle: [f32; 3],
    pub range: f32,
}

/// The lights on the device.
pub(crate) struct LocalLights {
    buffer: wgpu::Buffer,
    /// All the maps at once, to be bound, and each to be drawn into.
    pub all: wgpu::TextureView,
    pub layers: Vec<(wgpu::TextureView, wgpu::Buffer, wgpu::BindGroup)>,
    /// What each map was last drawn from.
    drawn: [Option<u64>; LAYERS],
    /// Whether the shaders were last told of no light.
    dark: bool,
    bytes: Vec<u8>,
}

impl LocalLights {
    pub fn new(
        device: &wgpu::Device,
        shadow: &wgpu::BindGroupLayout,
        depth: wgpu::TextureFormat,
    ) -> LocalLights {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("light shadow maps"),
            size: wgpu::Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: LAYERS as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: depth,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let layers = (0..LAYERS as u32)
            .map(|layer| {
                let view = texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("light shadow map"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                });
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("light shadow map"),
                    size: 64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("light shadow map"),
                    layout: shadow,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    }],
                });
                (view, buffer, group)
            })
            .collect();
        LocalLights {
            // Made of zeros, which is no lights.
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lights"),
                size: BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            all: texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("light shadow maps"),
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
            layers,
            drawn: [None; LAYERS],
            dark: true,
            bytes: Vec::new(),
        }
    }

    /// The lights' two entries of the globals' bind group.
    pub fn bound(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        [
            wgpu::BindGroupEntry {
                binding: 3,
                resource: self.buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&self.all),
            },
        ]
    }

    /// Tells the shaders of a frame's lights, as many as `detail` allows, and gives
    /// the shadow maps they look in. With `shadows` false none has any.
    #[allow(clippy::too_many_arguments)] // What a frame is drawn with, each once.
    pub fn send(
        &mut self,
        queue: &wgpu::Queue,
        effects: Option<&Rc<Effects>>,
        camera: &Camera,
        aspect: f32,
        size: [f32; 2],
        detail: &Detail,
        shadows: bool,
    ) -> Vec<Map> {
        let lights = effects.map_or(&[][..], |effects| &effects.lights);
        let most = lights.len().min(detail.lights).min(LIGHTS);
        let lights = &lights[..most];
        if lights.is_empty() {
            if !self.dark {
                queue.write_buffer(&self.buffer, 0, &[0; 16]);
                self.dark = true;
            }
            return Vec::new();
        }
        self.dark = false;
        let layers = if shadows {
            detail.light_shadows.min(LAYERS)
        } else {
            0
        };
        let (told, maps) = told(lights, camera, aspect, size, layers);
        self.bytes.clear();
        for word in &told {
            self.bytes.extend_from_slice(&word.to_le_bytes());
        }
        queue.write_buffer(&self.buffer, 0, &self.bytes);
        maps
    }

    /// Whether a map must be drawn again, being now of what `key` stands for.
    pub fn changed(&mut self, layer: usize, key: u64) -> bool {
        self.drawn
            .get_mut(layer)
            .is_some_and(|drawn| drawn.replace(key) != Some(key))
    }
}

/// How wide each of a point's six maps sees, in degrees: past the quarter turn it is
/// asked about, so a lookup beside its edge is still in it.
const SIDE_ANGLE: f32 = 94.0;

/// Six ways a point's maps look, each with the way that is up in it.
const SIX: [([f32; 3], [f32; 3]); 6] = [
    ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
];

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// A transform at `position` looking along `look`.
fn looking(position: [f32; 3], look: [f32; 3], up: [f32; 3]) -> Transform {
    let back = look.map(|n| -n);
    let right = cross(up, back);
    let up = cross(back, right);
    Transform {
        position,
        rotation: [0, 1, 2].map(|row| [right[row], up[row], back[row]]),
    }
}

/// The world to a light's map: what it sees within `angle` degrees, depth 0 nearest
/// and 1 at its range.
fn map_matrix(from: &Transform, angle: f32, range: f32) -> Mat4 {
    let f = 1.0 / (angle.clamp(2.0, 160.0).to_radians() / 2.0).tan();
    let far = range.max(NEAREST * 2.0);
    let deep = far / (NEAREST - far);
    let projection = [
        [f, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, deep, -1.0],
        [0.0, 0.0, deep * NEAREST, 0.0],
    ];
    math::multiply(&projection, &math::view(from))
}

/// The tiles, as a range across and one down, that what is within `range` of a point
/// can show in, or `None` if it is all behind the eye.
fn tiles(
    place: [f32; 3],
    range: f32,
    camera: &Camera,
    aspect: f32,
) -> Option<[std::ops::Range<usize>; 2]> {
    let seen = math::transform_point(&math::view(&camera.transform), place);
    let ahead = -seen[2];
    if ahead + range <= 0.0 {
        return None;
    }
    if ahead - range <= math::NEAR {
        return Some([0..ACROSS, 0..DOWN]);
    }
    let half = math::half_height(camera.field_of_view);
    let span = |middle: f32, half: f32, count: usize| {
        let (near, far) = (ahead - range, ahead + range);
        let low = middle - range;
        let high = middle + range;
        let low = (low / near).min(low / far) / half;
        let high = (high / near).max(high / far) / half;
        let tile = |at: f32| ((at * 0.5 + 0.5) * count as f32).clamp(0.0, count as f32);
        tile(low).floor() as usize..tile(high).ceil() as usize
    };
    let across = span(seen[0], half * aspect, ACROSS);
    // Down the picture is down in the world.
    let down = span(-seen[1], half, DOWN);
    Some([across, down])
}

/// What the shaders are told of `lights`, in the order `local_lights.wgsl` declares
/// it, and the shadow maps of the first of them that have shadows, `layers` at most.
fn told(
    lights: &[LocalLight],
    camera: &Camera,
    aspect: f32,
    size: [f32; 2],
    layers: usize,
) -> (Vec<u32>, Vec<Map>) {
    let mut out = Vec::with_capacity(BYTES / 4);
    let mut maps: Vec<Map> = Vec::new();
    let mut floats = |floats: [f32; 4]| out.extend(floats.map(f32::to_bits));
    floats([
        lights.len() as f32,
        ACROSS as f32 / size[0].max(1.0),
        DOWN as f32 / size[1].max(1.0),
        SIDE as f32,
    ]);
    for light in lights {
        let place = light.transform.position;
        let range = light.range.max(0.001);
        let look = light.transform.look();
        let first = maps.len();
        let mut shadow = |looks: &[(Transform, f32)]| {
            if !light.shadows || first + looks.len() > layers {
                return -1.0;
            }
            for (from, angle) in looks {
                maps.push(Map {
                    layer: maps.len(),
                    matrix: map_matrix(from, *angle, range),
                    middle: place,
                    range,
                });
            }
            first as f32
        };
        // How far to a side it spreads, in degrees, where it begins to fade, and half
        // its face.
        let (kind, half_angle, fades, half_size, map) = match light.shape {
            LightShape::Point => {
                let six = SIX.map(|(look, up)| (looking(place, look, up), SIDE_ANGLE));
                (0.0, 180.0, 180.0, [0.0; 2], shadow(&six))
            }
            LightShape::Spot { angle } => {
                let half = angle.clamp(0.0, 180.0) / 2.0;
                let map = shadow(&[(light.transform, angle + 4.0)]);
                (1.0, half.max(0.5), half * 0.7, [0.0; 2], map)
            }
            LightShape::Surface { angle, size } => {
                let half = angle.clamp(0.0, 180.0) / 2.0;
                let map = shadow(&[(light.transform, angle.max(90.0) + 4.0)]);
                // Straight out still spreads a little, or its edge would be a knife's.
                (2.0, half.max(3.0), half * 0.6, size.map(|n| n / 2.0), map)
            }
        };
        let bright = light.brightness.max(0.0) * LIGHT_PER_BRIGHTNESS;
        let color = [light.color.r, light.color.g, light.color.b].map(srgb_to_linear);
        let axis = |index: usize| {
            let half = half_size[index].max(0.0);
            light.transform.axis(index).map(|n| n * half)
        };
        let (across, up) = (axis(0), axis(1));
        floats([place[0], place[1], place[2], range]);
        floats([color[0] * bright, color[1] * bright, color[2] * bright, map]);
        floats([look[0], look[1], look[2], half_angle.to_radians().cos()]);
        let fades = fades.min(half_angle - 0.4).max(0.0).to_radians().cos();
        floats([across[0], across[1], across[2], fades]);
        floats([up[0], up[1], up[2], kind]);
    }
    out.resize((16 + LIGHTS * 80) / 4, 0);
    for map in &maps {
        out.extend(map.matrix.iter().flatten().map(|n| n.to_bits()));
    }
    let from = (16 + LIGHTS * 80 + LAYERS * 64) / 4;
    out.resize(from, 0);
    out.resize(BYTES / 4, 0);
    for (index, light) in lights.iter().enumerate() {
        let across = match light.shape {
            LightShape::Surface { size, .. } => {
                (size[0] * size[0] + size[1] * size[1]).sqrt() / 2.0
            }
            _ => 0.0,
        };
        let reach = light.range + across;
        let Some([columns, rows]) = tiles(light.transform.position, reach, camera, aspect) else {
            continue;
        };
        for row in rows {
            for column in columns.clone() {
                let at = from + (row * ACROSS + column) * 2 + index / 32;
                if let Some(word) = out.get_mut(at) {
                    *word |= 1 << (index % 32);
                }
            }
        }
    }
    (out, maps)
}

/// One key of several.
pub(crate) fn key(of: [u64; 3]) -> u64 {
    of.iter().fold(0xcbf2_9ce4_8422_2325, |key, one| {
        (key ^ one)
            .wrapping_mul(0x0000_0100_0000_01b3)
            .rotate_left(29)
    })
}

/// Draws, each the vertices and the instances it is of.
pub(crate) type Runs = Vec<(std::ops::Range<u32>, std::ops::Range<u32>)>;

/// The blocks drawn into a light's map: of each draw of the shadow pass, the runs of
/// instances whose boxes reach within `range` of `middle`, but for any the light is
/// inside of, which it shines through. Gives a key of where they are too.
pub(crate) fn casters(
    instances: &[f32],
    floats_each: usize,
    draws: &[(std::ops::Range<u32>, std::ops::Range<u32>)],
    map: &Map,
) -> (Runs, u64) {
    let mut out: Runs = Vec::new();
    let mut key = 0xcbf2_9ce4_8422_2325_u64;
    let mut stir = |value: u32| {
        key = (key ^ u64::from(value))
            .wrapping_mul(0x0000_0100_0000_01b3)
            .rotate_left(29);
    };
    for value in map.matrix.iter().flatten() {
        stir(value.to_bits());
    }
    for (vertices, range) in draws {
        for instance in range.clone() {
            let Some(floats) = instances
                .get(instance as usize * floats_each..)
                .and_then(|rest| rest.get(..15))
            else {
                continue;
            };
            let middle = [floats[12], floats[13], floats[14]];
            let size = [floats[3], floats[7], floats[11]];
            let radius = 0.5 * size.iter().map(|n| n * n).sum::<f32>().sqrt();
            if away(middle, map.middle) > map.range + radius {
                continue;
            }
            let holds_light = (0..3).all(|axis| {
                let along: f32 = (0..3)
                    .map(|i| (map.middle[i] - middle[i]) * floats[axis * 4 + i])
                    .sum();
                along.abs() <= size[axis] / 2.0 + 0.02
            });
            if holds_light {
                continue;
            }
            stir(vertices.start);
            for value in floats {
                stir(value.to_bits());
            }
            match out.last_mut() {
                Some((v, run)) if v == vertices && run.end == instance => run.end += 1,
                _ => out.push((vertices.clone(), instance..instance + 1)),
            }
        }
    }
    (out, key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    fn light(position: [f32; 3], shape: LightShape) -> LocalLight {
        LocalLight {
            transform: Transform::at(position),
            shape,
            color: Color::WHITE,
            brightness: 1.0,
            range: 5.0,
            shadows: true,
        }
    }

    fn lit(told: &[u32], light: usize) -> Vec<(usize, usize)> {
        let from = (16 + LIGHTS * 80 + LAYERS * 64) / 4;
        (0..ACROSS * DOWN)
            .filter(|tile| told[from + tile * 2 + light / 32] >> (light % 32) & 1 == 1)
            .map(|tile| (tile % ACROSS, tile / ACROSS))
            .collect()
    }

    #[test]
    fn a_light_is_told_to_the_tiles_it_can_reach_and_no_others() {
        let camera = Camera::default();
        let eye = camera.transform.position;
        let at = |x: f32, z: f32| [eye[0] + x, eye[1], eye[2] + z];
        let lights = [
            light(at(0.0, -100.0), LightShape::Point),
            light(at(0.0, 100.0), LightShape::Point),
            light(at(0.0, -2.0), LightShape::Point),
            light(at(-80.0, -100.0), LightShape::Point),
        ];
        let (told, maps) = told(&lights, &camera, 16.0 / 9.0, [1600.0, 900.0], LAYERS);
        assert_eq!(told.len() * 4, BYTES);
        let ahead = lit(&told, 0);
        assert!(ahead.contains(&(16, 9)) && ahead.len() < 40, "{ahead:?}");
        assert!(lit(&told, 1).is_empty(), "behind the eye");
        assert_eq!(lit(&told, 2).len(), ACROSS * DOWN, "round the eye");
        assert!(lit(&told, 3).iter().all(|(x, _)| *x < 8));
        // Four points of six maps each are all the maps there are.
        assert_eq!(maps.len(), 24);
    }

    #[test]
    fn a_light_past_the_maps_there_are_has_no_shadow() {
        let camera = Camera::default();
        let spot = LightShape::Spot { angle: 60.0 };
        let lights = [
            light([0.0; 3], LightShape::Point),
            light([0.0; 3], LightShape::Point),
            light([0.0; 3], spot),
        ];
        let (told, maps) = told(&lights, &camera, 1.0, [100.0, 100.0], 7);
        let map = |light: usize| f32::from_bits(told[4 + light * 20 + 7]);
        assert_eq!([map(0), map(1), map(2)], [0.0, -1.0, 6.0]);
        assert_eq!(maps.len(), 7);
    }

    #[test]
    fn a_map_sees_what_its_light_shines_on() {
        let from = Transform::at([1.0, 2.0, 3.0]);
        let matrix = map_matrix(&from, 90.0, 10.0);
        let see = |point: [f32; 3]| {
            let at = math::transform_point(&matrix, point);
            [at[0] / at[3], at[1] / at[3], at[2] / at[3]]
        };
        let ahead = see([1.0, 2.0, -6.999]);
        assert!(ahead[0].abs() < 1e-4 && (ahead[2] - 1.0).abs() < 1e-3);
        let corner = see([5.0, 6.0, -1.0]);
        assert!((corner[0] - 1.0).abs() < 1e-3 && (corner[1] - 1.0).abs() < 1e-3);
        assert!(corner[2] > 0.0 && corner[2] < ahead[2]);
    }

    #[test]
    fn a_light_shines_through_what_it_is_in() {
        let mut instances = Vec::new();
        for x in [0.0, 3.0, 50.0] {
            instances.extend([1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0]);
            instances.extend([x, 0.0, 0.0, 0.0]);
        }
        let map = Map {
            layer: 0,
            matrix: map_matrix(&Transform::IDENTITY, 90.0, 10.0),
            middle: [0.2, 0.0, 0.0],
            range: 10.0,
        };
        let (draws, key) = casters(&instances, 16, &[(0..36, 0..3)], &map);
        assert_eq!(draws, [(0..36, 1..2)]);
        instances[16 + 12] = 4.0;
        let (_, moved) = casters(&instances, 16, &[(0..36, 0..3)], &map);
        assert_ne!(key, moved);
    }
}
