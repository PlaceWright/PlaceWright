//! What is done to the whole picture once the world is drawn: blur, depth of field,
//! bloom, the sun's rays and the correction of its colours; and the clouds, which are
//! drawn as the last of the sky.
//!
//! A frame that asks for none of it is drawn straight into its picture and costs
//! nothing here. One that does is drawn into a picture of the painter's own, and the
//! last pass here gives the frame's. Each part has its passes only when asked for.

use crate::device::later::{Later, Runner};
use crate::device::wgpu_renderer::{is_srgb, shader, Faults};
use crate::math;
use crate::{Camera, Color, Detail};

/// What is done to a picture, and the clouds in its sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Post {
    /// How far everything is blurred, in pixels of a picture 1080 high.
    pub blur: f32,
    pub bloom: Option<Bloom>,
    pub focus: Option<Focus>,
    pub sun_rays: Option<SunRays>,
    /// Red, green and blue out of red, green, blue and 1, as sRGB numbers.
    pub grade: [[f32; 4]; 3],
    /// Whether bright light is cut off at white rather than eased towards it.
    pub plain_tones: bool,
    pub clouds: Option<Clouds>,
}

/// A glow round what is bright.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    pub intensity: f32,
    /// How far it reaches, in pixels of a picture 1080 high.
    pub size: f32,
    /// How bright a thing must be to have one.
    pub threshold: f32,
}

/// Depth of field: what is before or behind where the eye is set is blurred.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Focus {
    /// How far off what is sharp is, in studs.
    pub distance: f32,
    /// How far before and behind that is as sharp, in studs.
    pub radius: f32,
    /// How blurred what is nearer gets, 0 to 1.
    pub near: f32,
    /// How blurred what is farther gets, 0 to 1.
    pub far: f32,
}

/// Rays drawn out from the sun, past what hides it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunRays {
    pub intensity: f32,
    /// How far they reach, 0 to 1.
    pub spread: f32,
}

/// A layer of cloud over the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clouds {
    pub color: Color,
    /// How much of the sky they cover, 0 to 1.
    pub cover: f32,
    /// How thick they are, 0 to 1.
    pub density: f32,
    /// How far the wind has carried them, in studs along X and Z.
    pub carried: [f32; 2],
}

/// The grade that leaves a picture as it is.
pub const NO_GRADE: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

impl Default for Post {
    fn default() -> Self {
        Post {
            blur: 0.0,
            bloom: None,
            focus: None,
            sun_rays: None,
            grade: NO_GRADE,
            plain_tones: false,
            clouds: None,
        }
    }
}

impl Post {
    /// What of it is drawn with this much detail, less what would not show.
    fn at(&self, detail: &Detail) -> Post {
        let full = detail.post;
        Post {
            blur: self.blur.clamp(0.0, 56.0),
            bloom: self
                .bloom
                .filter(|bloom| full && bloom.intensity > 0.0 && bloom.size > 0.0),
            focus: self
                .focus
                .filter(|focus| full && (focus.near > 0.0 || focus.far > 0.0)),
            sun_rays: self
                .sun_rays
                .filter(|rays| full && rays.intensity > 0.0 && rays.spread > 0.0),
            clouds: self.clouds.filter(|clouds| clouds.cover > 0.0),
            ..*self
        }
    }

    /// Whether the picture is changed once it is drawn.
    fn changes(&self) -> bool {
        self.blur > 0.0
            || self.bloom.is_some()
            || self.focus.is_some()
            || self.sun_rays.is_some()
            || self.grade != NO_GRADE
            || self.plain_tones
    }
}

/// What the smaller pictures hold, which are read smoothly and hold light above white.
const WORK: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// How far out of focus things are blurred, in pixels of a picture 1080 high.
const FOCUS_BLUR: f32 = 9.0;
/// Floats in the shader's `Post`: six groups of four and the grade's three.
const POST_FLOATS: usize = 9 * 4;
/// Where the shader's bindings begin.
const FIRST: u32 = 10;

struct Pipelines {
    halved: wgpu::RenderPipeline,
    blur: [wgpu::RenderPipeline; 2],
    bright: wgpu::RenderPipeline,
    glow: [wgpu::RenderPipeline; 2],
    rays: wgpu::RenderPipeline,
    finished: wgpu::RenderPipeline,
}

/// A picture to draw into, and that ready to be read by the next pass.
struct Step {
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

/// The pictures between, for a picture of one size.
struct Between {
    input: Step,
    soft: [Step; 2],
    glow: [Step; 2],
    rays: Step,
    all: wgpu::BindGroup,
}

/// What the painter is made from.
pub(crate) struct Setup<'a> {
    pub format: wgpu::TextureFormat,
    pub depth: wgpu::TextureFormat,
    pub samples: u32,
    pub globals: &'a wgpu::BindGroupLayout,
    pub source: String,
    pub clouds: String,
    pub faults: &'a Faults,
}

/// Changes the finished picture, and draws the clouds.
pub(crate) struct PostPainter {
    format: wgpu::TextureFormat,
    pipelines: Later<Pipelines>,
    clouds: Later<wgpu::RenderPipeline>,
    /// Whether any frame has changed its picture, or had clouds.
    wanted: [bool; 2],
    one: wgpu::BindGroupLayout,
    all: wgpu::BindGroupLayout,
    told: wgpu::Buffer,
    sampler: wgpu::Sampler,
    between: Option<Between>,
    clouds_told: wgpu::Buffer,
    clouds_group: wgpu::BindGroup,
    /// What this frame's picture has done to it.
    now: Post,
    changes: bool,
}

impl PostPainter {
    pub fn new(device: &wgpu::Device, setup: Setup<'_>) -> PostPainter {
        let picture = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding: FIRST + binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let uniform = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let mut entries = vec![
            uniform(FIRST),
            wgpu::BindGroupLayoutEntry {
                binding: FIRST + 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            picture(2),
            wgpu::BindGroupLayoutEntry {
                binding: FIRST + 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: true,
                },
                count: None,
            },
        ];
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let one = layout("post", &entries);
        entries.extend((4..7).map(picture));
        let all = layout("post: all", &entries);
        let clouds_layout = layout("clouds", &[uniform(0)]);
        let buffer = |label, floats: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (floats * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let clouds_told = buffer("clouds", 8);
        let clouds_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("clouds"),
            layout: &clouds_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: clouds_told.as_entire_binding(),
            }],
        });
        let lay = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let pipelines = {
            let (one, all) = (lay("post", &[Some(&one)]), lay("post", &[Some(&all)]));
            let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
            let (format, source) = (setup.format, setup.source);
            Later::new(Box::new(move || {
                let module = shader(&device, "post", &source, &faults);
                let work = |entry| full_screen(&device, &one, &module, entry, WORK, None, None);
                Pipelines {
                    halved: work("halved"),
                    blur: ["blur_across", "blur_down"].map(work),
                    bright: work("bright"),
                    glow: ["glow_across", "glow_down"].map(work),
                    rays: work("sun_rays"),
                    finished: full_screen(&device, &all, &module, "finished", format, None, None),
                }
            }))
        };
        let clouds = {
            let layout = lay("clouds", &[Some(setup.globals), Some(&clouds_layout)]);
            let (device, faults) = (device.clone(), std::sync::Arc::clone(setup.faults));
            let (format, source) = (setup.format, setup.clouds);
            let over = (setup.depth, setup.samples);
            Later::new(Box::new(move || {
                let module = shader(&device, "clouds", &source, &faults);
                let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
                full_screen(
                    &device,
                    &layout,
                    &module,
                    "fragment",
                    format,
                    blend,
                    Some(over),
                )
            }))
        };
        PostPainter {
            format: setup.format,
            pipelines,
            clouds,
            wanted: [false; 2],
            one,
            all,
            told: buffer("post", POST_FLOATS),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("post"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            between: None,
            clouds_told,
            clouds_group,
            now: Post::default(),
            changes: false,
        }
    }

    pub fn failed(&self) -> Option<&str> {
        self.pipelines.failed().or_else(|| self.clouds.failed())
    }

    pub fn start(&mut self, run: &Runner) {
        self.pipelines.start(run);
        self.clouds.start(run);
    }

    /// Whether what frames need has been made, taking in what the runner has finished.
    pub fn poll(&mut self) -> bool {
        let post = self.pipelines.poll() || !self.wanted[0];
        let clouds = self.clouds.poll() || !self.wanted[1];
        post && clouds
    }

    /// Whether there is something to make for frames there have been.
    pub fn waits(&self) -> bool {
        (self.wanted[0] && self.pipelines.waits()) || (self.wanted[1] && self.clouds.waits())
    }

    pub fn now(&mut self) {
        if self.wanted[0] && self.pipelines.waits() {
            self.pipelines.now();
        } else {
            self.clouds.now();
        }
    }

    /// Says what a frame asks for, so its pipelines are wanted.
    pub fn want(&mut self, post: &Post, detail: &Detail) {
        let post = post.at(detail);
        self.wanted[0] |= post.changes();
        self.wanted[1] |= post.clouds.is_some();
    }

    /// Lets go of the pictures between, whose size or depth is another now.
    pub fn forget(&mut self) {
        self.between = None;
    }

    /// Readies a frame drawn at `size` with this depth. Says whether all it asks for
    /// can be drawn.
    #[allow(clippy::too_many_arguments)] // What a frame is drawn with, each once.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        post: &Post,
        detail: &Detail,
        camera: &Camera,
        sun: Option<[f32; 3]>,
        size: [u32; 2],
        depth: &wgpu::TextureView,
    ) -> bool {
        self.want(post, detail);
        self.now = post.at(detail);
        self.changes = self.now.changes() && self.pipelines.get().is_some();
        if let Some(clouds) = &self.now.clouds {
            let Color { r, g, b } = clouds.color;
            let [r, g, b] = [r, g, b].map(crate::frame::plan::srgb_to_linear);
            let floats = [
                r,
                g,
                b,
                clouds.cover.clamp(0.0, 1.0),
                clouds.carried[0],
                clouds.carried[1],
                clouds.density.clamp(0.0, 1.0),
                detail.cloud_steps as f32,
            ];
            queue.write_buffer(&self.clouds_told, 0, &bytes(&floats));
        }
        if self.changes {
            if self.between.is_none() {
                self.between = Some(self.between(device, size, depth));
            }
            let floats = told(&self.now, camera, sun, size, !is_srgb(self.format));
            queue.write_buffer(&self.told, 0, &bytes(&floats));
        }
        let clouds = self.now.clouds.is_none() || self.clouds.get().is_some();
        (self.changes || !self.now.changes()) && clouds
    }

    /// Where the frame is to be drawn, if its picture is to be changed.
    pub fn input(&self) -> Option<&wgpu::TextureView> {
        let between = self.between.as_ref().filter(|_| self.changes)?;
        Some(&between.input.view)
    }

    /// Whether the depth of the picture is read once it is drawn.
    pub fn reads_depth(&self) -> bool {
        self.changes && (self.now.focus.is_some() || self.now.sun_rays.is_some())
    }

    /// Draws the clouds where nothing is nearer. The pass has the globals bound at 0.
    pub fn draw_clouds(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let (Some(_), Some(pipeline)) = (&self.now.clouds, self.clouds.get()) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, &self.clouds_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Changes the picture drawn into [`input`](Self::input) and puts it in `target`.
    pub fn run(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let (Some(between), Some(pipelines)) = (&self.between, self.pipelines.get()) else {
            return;
        };
        let mut pass = |label, pipeline: &wgpu::RenderPipeline, group, target, stamps| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: stamps,
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        let input = &between.input.group;
        if self.now.blur > 0.0 || self.now.focus.is_some() {
            let [a, b] = &between.soft;
            pass("halved", &pipelines.halved, input, &a.view, None);
            pass("blur", &pipelines.blur[0], &a.group, &b.view, None);
            pass("blur", &pipelines.blur[1], &b.group, &a.view, None);
        }
        if self.now.bloom.is_some() {
            let [a, b] = &between.glow;
            pass("bright", &pipelines.bright, input, &a.view, None);
            pass("bloom", &pipelines.glow[0], &a.group, &b.view, None);
            pass("bloom", &pipelines.glow[1], &b.group, &a.view, None);
        }
        if self.now.sun_rays.is_some() {
            pass("sun rays", &pipelines.rays, input, &between.rays.view, None);
        }
        pass(
            "finished",
            &pipelines.finished,
            &between.all,
            target,
            timestamp_writes,
        );
    }

    fn between(&self, device: &wgpu::Device, size: [u32; 2], depth: &wgpu::TextureView) -> Between {
        let picture = |label, share: u32, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0].div_ceil(share).max(1),
                        height: size[1].div_ceil(share).max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let group = |layout, pictures: &[&wgpu::TextureView]| {
            let view = wgpu::BindingResource::TextureView;
            let mut resources = vec![
                self.told.as_entire_binding(),
                wgpu::BindingResource::Sampler(&self.sampler),
                view(pictures[0]),
                view(depth),
            ];
            resources.extend(pictures[1..].iter().map(|picture| view(picture)));
            let entries: Vec<_> = (FIRST..)
                .zip(resources)
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("post"),
                layout,
                entries: &entries,
            })
        };
        let step = |label, share, format| {
            let view = picture(label, share, format);
            let group = group(&self.one, &[&view]);
            Step { view, group }
        };
        let input = step("before post", 1, self.format);
        let soft = [0, 1].map(|_| step("soft", 2, WORK));
        let glow = [0, 1].map(|_| step("glow", 4, WORK));
        let rays = step("sun rays", 4, WORK);
        let all = group(
            &self.all,
            &[&input.view, &soft[0].view, &glow[0].view, &rays.view],
        );
        Between {
            input,
            soft,
            glow,
            rays,
            all,
        }
    }
}

/// What the shader is told, in the order `post.wgsl` declares it.
fn told(
    post: &Post,
    camera: &Camera,
    sun: Option<[f32; 3]>,
    size: [u32; 2],
    encoded: bool,
) -> [f32; POST_FLOATS] {
    let [width, height] = size.map(|n| n.max(1) as f32);
    let aspect = width / height;
    // Pixels of the picture for each of one 1080 high.
    let pixels = height / 1080.0;
    let blur = if post.blur > 0.0 {
        post.blur
    } else {
        FOCUS_BLUR
    } * pixels;
    let on = |yes: bool| f32::from(u8::from(yes));
    let bloom = post.bloom.unwrap_or(Bloom {
        intensity: 0.0,
        size: 0.0,
        threshold: 0.0,
    });
    let focus = post.focus.unwrap_or(Focus {
        distance: 0.0,
        radius: 0.0,
        near: 0.0,
        far: 0.0,
    });
    let rays = post.sun_rays.unwrap_or(SunRays {
        intensity: 0.0,
        spread: 0.0,
    });
    let high = math::half_height(camera.field_of_view);
    // Where the sun is in the picture, and how squarely the eye looks at it.
    let place = sun.map_or([0.0; 3], |sun| {
        let mut turned = camera.transform;
        turned.position = [0.0; 3];
        let [x, y, z, _] = math::transform_point(&math::view(&turned), sun);
        if z >= -0.01 {
            return [0.0; 3];
        }
        let up = ((sun[1] + 0.05) / 0.1).clamp(0.0, 1.0);
        [
            0.5 + 0.5 * x / (-z * high * aspect),
            0.5 - 0.5 * y / (-z * high),
            (-z * 1.4).clamp(0.0, 1.0) * up,
        ]
    });
    let mut out = [0.0; POST_FLOATS];
    let groups = [
        [1.0 / width, 1.0 / height, aspect, on(encoded)],
        [
            on(post.blur > 0.0) * (post.blur * pixels / 2.0).min(1.0),
            blur / 2.0,
            on(post.plain_tones),
            bloom.size * pixels / 2.0,
        ],
        [focus.distance, focus.radius, focus.near, focus.far],
        [
            bloom.intensity,
            bloom.threshold,
            rays.intensity,
            0.25 + 0.75 * rays.spread.clamp(0.0, 1.0),
        ],
        [place[0], place[1], place[2], math::NEAR],
        [high * aspect, high, on(post.focus.is_some()), 0.0],
        post.grade[0],
        post.grade[1],
        post.grade[2],
    ];
    for (to, from) in out.iter_mut().zip(groups.iter().flatten()) {
        *to = *from;
    }
    out
}

fn bytes(floats: &[f32]) -> Vec<u8> {
    floats.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// A pipeline that draws one triangle over the whole of its target. One `over` the
/// world's picture is drawn only where nothing in it is nearer than the far plane.
fn full_screen(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &'static str,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
    over: Option<(wgpu::TextureFormat, u32)>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(entry),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: over.map(|(format, _)| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Equal),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: over.map_or(1, |(_, samples)| samples),
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_that_asks_for_nothing_changes_nothing() {
        assert!(!Post::default().changes());
        let off = Post {
            bloom: Some(Bloom {
                intensity: 0.0,
                size: 24.0,
                threshold: 0.9,
            }),
            ..Post::default()
        };
        assert!(!off.at(&Detail::FULL).changes());
    }

    #[test]
    fn low_detail_keeps_the_blur_and_the_colours_alone() {
        let all = Post {
            blur: 10.0,
            sun_rays: Some(SunRays {
                intensity: 0.2,
                spread: 1.0,
            }),
            plain_tones: true,
            ..Post::default()
        };
        let low = Detail {
            post: false,
            ..Detail::FULL
        };
        let drawn = all.at(&low);
        assert_eq!(drawn.sun_rays, None);
        assert!(drawn.blur > 0.0 && drawn.plain_tones);
    }

    #[test]
    fn the_sun_is_told_where_it_is_in_the_picture() {
        let told_of = |sun| told(&Post::default(), &Camera::default(), sun, [160, 90], false);
        // Straight ahead and a little up, it is over the middle.
        let ahead = told_of(Some([0.0, 0.1, -0.995]));
        assert!((ahead[16] - 0.5).abs() < 1e-3 && ahead[17] < 0.5 && ahead[18] > 0.9);
        assert_eq!(told_of(Some([0.0, 0.1, 0.995]))[18], 0.0);
        assert_eq!(told_of(None)[18], 0.0);
    }
}
