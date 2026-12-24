//! Draws adornments: shapes, lines and images over the world, such as the box round
//! what is selected and the handles that move it. They cast no shadow, and nothing is
//! lit by them.

use std::ops::Range;
use std::rc::Rc;

use crate::device::faults::{shader, Faults};
use crate::device::later::{Away, Later};
use crate::device::make::{bytes, pipeline_layout, vertex_buffer};
use crate::device::pipeline::{
    depth, each_corner, picture_samples, target, triangles, world_depth, Recipe,
};
use crate::math::away;
use crate::Color;

/// What is drawn over what else, where something solid stands before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdornDepth {
    /// It is hidden, as anything in the world is.
    #[default]
    Hidden,
    /// It shows through faintly.
    Through,
    /// It shows as if nothing stood there, over the adornments of a lower number.
    OnTop(i32),
}

/// One corner of an adornment, in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdornCorner {
    pub at: [f32; 3],
    /// The way the surface points, a unit vector; of a [line](Adorn::line), where its
    /// other end is.
    pub other: [f32; 3],
    /// Where in the image it is, from the top left.
    pub uv: [f32; 2],
    pub color: Color,
    /// 0 shows it, 1 hides it.
    pub transparency: f32,
    /// Of a line, half its width in pixels, below 0 for one side of it; else 0.
    wide: f32,
}

impl AdornCorner {
    /// A corner of a surface.
    pub fn new(at: [f32; 3], normal: [f32; 3], color: Color, transparency: f32) -> AdornCorner {
        AdornCorner {
            at,
            other: normal,
            uv: [0.0; 2],
            color,
            transparency,
            wide: 0.0,
        }
    }
}

/// Something drawn over the world to point something out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Adorn {
    /// Three corners for each triangle, anticlockwise seen from outside: from behind it
    /// is not seen.
    pub corners: Vec<AdornCorner>,
    /// The image on it, by the name it was given to the renderer under.
    pub image: Option<Rc<str>>,
    /// Whether the light of the scene falls on it, or it shows its colour as it is.
    pub lit: bool,
    pub depth: AdornDepth,
}

impl Adorn {
    /// Adds a line of the same width in pixels however far away it is.
    pub fn line(
        &mut self,
        from: [f32; 3],
        to: [f32; 3],
        pixels: f32,
        color: Color,
        transparency: f32,
    ) {
        if pixels.is_nan() || pixels <= 0.0 || from == to {
            return;
        }
        // Across is told from each end towards the other, so the sides swap.
        let corner = |at, other, side: f32| AdornCorner {
            wide: side * pixels / 2.0,
            ..AdornCorner::new(at, other, color, transparency)
        };
        let (a, b) = (corner(from, to, -1.0), corner(to, from, 1.0));
        let (c, d) = (corner(to, from, -1.0), corner(from, to, 1.0));
        self.corners.extend([a, b, c, a, c, d]);
    }

    /// The [lines](Self::line) in it: from where, to where, and how many pixels wide.
    pub fn lines(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3], f32)> + '_ {
        let of_lines = self.corners.iter().filter(|corner| corner.wide != 0.0);
        // Each is six corners, the first at one end and looking to the other.
        let firsts = of_lines.step_by(6);
        firsts.map(|corner| (corner.at, corner.other, corner.wide.abs() * 2.0))
    }

    /// Its triangles, but for those of its lines.
    pub fn triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        let three = self.corners.chunks_exact(3);
        let solid = three.filter(|corners| corners[0].wide == 0.0);
        solid.map(|corners| [corners[0].at, corners[1].at, corners[2].at])
    }

    /// The middle of its corners, for which of two is nearer.
    fn middle(&self) -> [f32; 3] {
        let count = self.corners.len().max(1) as f32;
        let sum = self.corners.iter().fold([0.0; 3], |sum, corner| {
            [0, 1, 2].map(|axis| sum[axis] + corner.at[axis])
        });
        sum.map(|n| n / count)
    }
}

/// How much of what shows through something shows there.
const THROUGH: f32 = 0.35;

/// Floats in one corner.
const CORNER_FLOATS: usize = 15;

const CORNER: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4, 4 => Float32x3
];

struct Pipelines {
    hidden: wgpu::RenderPipeline,
    /// Only where something stands before it.
    behind: wgpu::RenderPipeline,
    on_top: wgpu::RenderPipeline,
}

struct Draw {
    corners: Range<u32>,
    image: Option<Rc<str>>,
    depth: AdornDepth,
}

pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
    pub globals: &'a wgpu::BindGroupLayout,
    pub image: &'a wgpu::BindGroupLayout,
    pub source: String,
    pub faults: &'a Faults,
}

pub(crate) struct AdornPainter {
    pipelines: Later<Pipelines>,
    /// Made when a frame first has one.
    corners: Option<wgpu::Buffer>,
    /// How many corners there is room for.
    room: usize,
    draws: Vec<Draw>,
}

/// The floats of a frame's adornments and what draws them: those that things hide from
/// the farthest to the nearest, then those on top by their number.
fn plan(adorns: &[Adorn], eye: [f32; 3], height: f32) -> (Vec<f32>, Vec<Draw>) {
    let mut order: Vec<(i32, f32, &Adorn)> = adorns
        .iter()
        .filter(|adorn| !adorn.corners.is_empty())
        .map(|adorn| {
            let over = match adorn.depth {
                AdornDepth::OnTop(order) => order.max(0).saturating_add(1),
                _ => 0,
            };
            (over, -away(adorn.middle(), eye), adorn)
        })
        .collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut floats = Vec::new();
    let mut draws: Vec<Draw> = Vec::new();
    for (_, _, adorn) in order {
        let start = (floats.len() / CORNER_FLOATS) as u32;
        for corner in &adorn.corners {
            let Color { r, g, b } = corner.color;
            floats.extend(corner.at.iter().chain(&corner.other).chain(&corner.uv));
            floats.extend([r, g, b].map(|channel| channel.clamp(0.0, 1.0)));
            floats.push(1.0 - corner.transparency.clamp(0.0, 1.0));
            let lit = f32::from(u8::from(adorn.lit));
            floats.extend([corner.wide / height, lit, THROUGH]);
        }
        let end = (floats.len() / CORNER_FLOATS) as u32;
        draws.push(Draw {
            corners: start..end,
            image: adorn.image.clone(),
            depth: adorn.depth,
        });
    }
    (floats, draws)
}

impl AdornPainter {
    pub fn new(device: &wgpu::Device, setup: Setup<'_>) -> AdornPainter {
        let layout = pipeline_layout(device, "adornments", &[setup.globals, setup.image]);
        let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
        let (format, source) = (setup.format, setup.source);
        AdornPainter {
            pipelines: Later::new(Box::new(move || {
                let shader = shader(&device, "adornments", &source, &faults);
                let make = |entry, depth| {
                    Recipe {
                        fragment: Some(entry),
                        buffers: &[each_corner(CORNER_FLOATS * 4, &CORNER)],
                        primitive: triangles(false),
                        depth,
                        multisample: picture_samples(),
                        target: target(format, Some(wgpu::BlendState::ALPHA_BLENDING)),
                        ..Recipe::new("adornments", &layout, &shader)
                    }
                    .make(&device)
                };
                Pipelines {
                    hidden: make("fragment", world_depth(false)),
                    behind: make(
                        "fragment_behind",
                        Some(depth(false, wgpu::CompareFunction::Less)),
                    ),
                    on_top: make(
                        "fragment",
                        Some(depth(false, wgpu::CompareFunction::Always)),
                    ),
                }
            })),
            corners: None,
            room: 0,
            draws: Vec::new(),
        }
    }

    /// Why the pipelines could not be made, if they could not.
    pub fn failed(&self) -> Option<&str> {
        self.pipelines.failed()
    }

    /// Readies the pipelines if there is anything to draw: elsewhere if there is
    /// somewhere, else here if `more` says so. Says how many still wait.
    pub fn ready(
        &mut self,
        adorns: &[Adorn],
        away: Option<&Away>,
        more: &mut dyn FnMut() -> bool,
    ) -> usize {
        if adorns.is_empty() {
            return 0;
        }
        match away {
            Some(away) => self.pipelines.start(away),
            None if self.pipelines.waits() && more() => {
                self.pipelines.now();
            }
            None => {}
        }
        usize::from(!self.pipelines.poll())
    }

    /// As [`ready`](Self::ready), waiting for them.
    pub fn ready_all(&mut self, adorns: &[Adorn]) {
        if !adorns.is_empty() && self.pipelines.waits() {
            self.pipelines.now();
        }
    }

    /// Sends a frame's adornments, for a picture so many pixels high. Says whether what
    /// draws them is there.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        adorns: &[Adorn],
        eye: [f32; 3],
        height: u32,
    ) -> bool {
        self.draws.clear();
        if adorns.is_empty() {
            return true;
        }
        let (floats, draws) = plan(adorns, eye, height.max(1) as f32);
        let count = floats.len() / CORNER_FLOATS;
        if count == 0 {
            return true;
        }
        if count > self.room || self.corners.is_none() {
            self.room = count.next_power_of_two().max(256);
            let size = (self.room * CORNER_FLOATS * 4) as u64;
            self.corners = Some(vertex_buffer(device, "adornments", size));
        }
        if let Some(corners) = &self.corners {
            queue.write_buffer(corners, 0, &bytes(&floats));
        }
        self.draws = draws;
        self.pipelines.get().is_some()
    }

    /// Draws what was sent. The pass has the globals bound at 0; `image` gives what is
    /// bound for an image, or for none.
    pub fn draw<'a>(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        image: &dyn Fn(Option<&str>) -> Option<&'a wgpu::BindGroup>,
    ) {
        let (Some(pipelines), Some(corners)) = (self.pipelines.get(), &self.corners) else {
            return;
        };
        if self.draws.is_empty() {
            return;
        }
        pass.set_vertex_buffer(0, corners.slice(..));
        for draw in &self.draws {
            let Some(group) = image(draw.image.as_deref()) else {
                continue;
            };
            pass.set_bind_group(1, group, &[]);
            let with: &[&wgpu::RenderPipeline] = match draw.depth {
                AdornDepth::Hidden => &[&pipelines.hidden],
                AdornDepth::Through => &[&pipelines.behind, &pipelines.hidden],
                AdornDepth::OnTop(_) => &[&pipelines.on_top],
            };
            for pipeline in with {
                pass.set_pipeline(pipeline);
                pass.draw(draw.corners.clone(), 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(z: f32, depth: AdornDepth) -> Adorn {
        let mut adorn = Adorn {
            depth,
            ..Default::default()
        };
        adorn.line([0.0, 0.0, z], [1.0, 0.0, z], 2.0, Color::WHITE, 0.0);
        adorn
    }

    #[test]
    fn those_on_top_come_last_by_their_number_and_the_rest_farthest_first() {
        let adorns = [
            at(-1.0, AdornDepth::OnTop(3)),
            at(-2.0, AdornDepth::Hidden),
            at(-9.0, AdornDepth::Through),
            at(-5.0, AdornDepth::OnTop(1)),
        ];
        let (floats, draws) = plan(&adorns, [0.0; 3], 100.0);
        assert_eq!(floats.len(), 4 * 6 * CORNER_FLOATS);
        let depths: Vec<AdornDepth> = draws.iter().map(|draw| draw.depth).collect();
        let wanted = [2, 1, 3, 0].map(|i: usize| adorns[i].depth);
        assert_eq!(depths, wanted);
        // Half of two pixels, of a picture of a hundred.
        assert_eq!(floats[12].abs(), 0.01);
    }

    #[test]
    fn a_line_of_no_width_or_length_is_none() {
        let mut adorn = Adorn::default();
        adorn.line([0.0; 3], [1.0; 3], 0.0, Color::WHITE, 0.0);
        adorn.line([1.0; 3], [1.0; 3], 1.0, Color::WHITE, 0.0);
        assert!(adorn.corners.is_empty());
    }
}
