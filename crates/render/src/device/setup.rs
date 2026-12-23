//! Everything the renderer makes at the start: what the first frame needs at once, and
//! the pipelines that draw the world to be made later.

use std::collections::HashMap;

use wgpu::util::DeviceExt;

use crate::device::faults::{catch_errors, shader};
use crate::device::graphics::Attached;
use crate::device::images::{hold, SKY_IMAGES};
use crate::device::later::Later;
use crate::device::make::{
    bind_whole, bytes, full_screen, image_entry, sampler_entry, shadow_maps_entry, uniform_buffer,
    uniform_entry,
};
use crate::device::over::{over_pipeline, POINTER_FLOATS};
use crate::device::shaders::{
    block_source, clouds_source, effect_source, model_source, post_source, sky_source,
    terrain_source, MODEL_SHADOW_SOURCE, POINTER_SOURCE, STRETCH_SOURCE, TERRAIN_SHADOW_SOURCE,
    VIGNETTE_SOURCE,
};
use crate::device::targets::{self, DEPTH_FORMAT, SAMPLES};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::effects::{self, EffectPainter};
use crate::frame::globals::GLOBALS_FLOATS;
use crate::frame::stamps::Stamps;
use crate::gui::overlay::OverlayPainter;
use crate::gui::{self, GuiPainter};
use crate::highlight::{self, HighlightPainter};
use crate::lighting::local_lights::{self, LocalLights};
use crate::lighting::shadow::CASCADES;
use crate::lighting::shadow_maps::{shadow_maps, shadow_pipeline, SHADOW_SIZE};
use crate::models::model_painter::{self, ModelPainter};
use crate::parts::block_pipelines::{instance_buffer, BlockMaker, Blocks};
use crate::parts::mesh::meshes;
use crate::post::{self, PostPainter};
use crate::terrain::terrain_painter::{self, TerrainPainter};
use crate::{Detail, Image};

impl WgpuRenderer {
    /// Sets up drawing to a window or canvas the device has been attached to. Makes
    /// only what the first frame needs, the overlay among it; what draws the world
    /// is made later, on the host's runner if it gives one (see
    /// [`set_runner`](Self::set_runner)), else where it is first needed.
    pub fn attached(attached: Attached) -> Self {
        let Attached {
            surface,
            device,
            queue,
            config,
            flat,
            description,
        } = attached;
        // From here an error of the device is kept to be told, not a panic of
        // whichever thread made it.
        let faults = catch_errors(&device);
        let targets = targets::targets(&device, &config, flat, 1.0);

        let globals = uniform_buffer(&device, "globals", GLOBALS_FLOATS * 4);
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let mut globals_entries = vec![
            uniform_entry(0, both),
            shadow_maps_entry(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: both,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
        ];
        globals_entries.extend(local_lights::entries());
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &globals_entries,
        });

        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow map"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX)],
        });
        let (all_shadow_maps, shadow_maps) = shadow_maps(
            &device,
            "shadow maps",
            [SHADOW_SIZE, CASCADES as u32],
            &shadow_layout,
        );
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow maps"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            // Lit where the point is no deeper than what the sun saw there.
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let local_lights = LocalLights::new(&device, &shadow_layout);
        let [light_numbers, light_maps] = local_lights.bound();
        let globals_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&all_shadow_maps),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
                light_numbers,
                light_maps,
            ],
        });

        let image_entries = [image_entry(0), sampler_entry(1)];
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image"),
            entries: &image_entries,
        });
        // The six sky images, the sun and the moon, then their sampler.
        let mut sky_entries: Vec<_> = (0..SKY_IMAGES as u32).map(image_entry).collect();
        sky_entries.push(sampler_entry(SKY_IMAGES as u32));
        let sky_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sky"),
            entries: &sky_entries,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("image"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // The ground is seen at a shallow angle, where plain filtering blurs.
            anisotropy_clamp: 16,
            ..Default::default()
        });
        // A sky image stops at its edge, where the next one carries on.
        let sky_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let white = hold(
            &device,
            &queue,
            &image_layout,
            &sampler,
            &Image::from_fn(1, 1, |_, _| [255; 4]),
        );

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("block"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&image_layout),
                Some(&sky_layout),
            ],
            immediate_size: 0,
        });
        // The plain shader first: in a browser it is compiled first, and most places
        // need little else.
        let blocks = |patterned: bool| {
            let code = block_source(patterned);
            let maker = BlockMaker {
                layout: layout.clone(),
                shader: shader(
                    &device,
                    if patterned { "block" } else { "plain block" },
                    &code,
                    &faults,
                ),
                format: config.format,
                patterned,
            };
            // The block layout's bind groups, written out for the browser.
            let groups: [&[wgpu::BindGroupLayoutEntry]; 3] =
                [&globals_entries, &image_entries, &sky_entries];
            Blocks::new(&device, maker, &code, &groups)
        };
        let plain = blocks(false);
        let patterned = blocks(true);

        let pointer_place = uniform_buffer(&device, "pointer", POINTER_FLOATS * 4);
        let pointer_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pointer"),
            entries: &[uniform_entry(0, both)],
        });
        let pointer_group = bind_whole(&device, "pointer", &pointer_layout, &pointer_place);
        // The vignette is told four floats, in a group laid out as the pointer's is.
        let vignette_colour = uniform_buffer(&device, "vignette", 16);
        let vignette_group = bind_whole(&device, "vignette", &pointer_layout, &vignette_colour);

        let format = config.format;
        let pointer = |last: bool| {
            let faults = std::sync::Arc::clone(&faults);
            let (device, groups) = (
                device.clone(),
                [pointer_layout.clone(), image_layout.clone()],
            );
            Later::new(Box::new(move || {
                over_pipeline(
                    &device,
                    "pointer",
                    POINTER_SOURCE,
                    &groups,
                    format,
                    last,
                    &faults,
                )
            }))
        };
        let (pointer, pointer_last) = (pointer(false), pointer(true));
        let vignette = {
            let faults = std::sync::Arc::clone(&faults);
            let (device, groups) = (device.clone(), [pointer_layout.clone()]);
            Later::new(Box::new(move || {
                over_pipeline(
                    &device,
                    "vignette",
                    VIGNETTE_SOURCE,
                    &groups,
                    format,
                    false,
                    &faults,
                )
            }))
        };
        let sky = {
            let faults = std::sync::Arc::clone(&faults);
            let (device, layout) = (device.clone(), layout.clone());
            Later::new(Box::new(move || {
                // Drawn after what is solid and behind everything, with the block layout
                // so the sky's images stay bound.
                let shader = shader(&device, "sky", &sky_source(), &faults);
                let entry = (&shader, "fragment");
                full_screen(&device, "sky", &layout, entry, format, None, true)
            }))
        };
        let stretch = {
            let faults = std::sync::Arc::clone(&faults);
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("stretch"),
                bind_group_layouts: &[Some(&image_layout)],
                immediate_size: 0,
            });
            let device = device.clone();
            Later::new(Box::new(move || {
                let shader = shader(&device, "stretch", STRETCH_SOURCE, &faults);
                let entry = (&shader, "fragment");
                full_screen(&device, "stretch", &layout, entry, format, None, false)
            }))
        };
        let shadow = {
            let faults = std::sync::Arc::clone(&faults);
            let (device, layout) = (device.clone(), shadow_layout.clone());
            Later::new(Box::new(move || shadow_pipeline(&device, &layout, &faults)))
        };

        let mesh = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("block mesh"),
            contents: &bytes(&meshes().vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let instance_room = 256;
        let instances = instance_buffer(&device, instance_room);

        let overlay = OverlayPainter::new(&device, config.format, &faults);
        let gui = GuiPainter::new(
            &device,
            gui::Setup {
                screen: flat,
                world: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
            },
            &faults,
        );
        let terrain = TerrainPainter::new(
            &device,
            terrain_painter::Setup {
                format: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
                globals: &globals_layout,
                shadow: &shadow_layout,
                sky: &sky_layout,
                depth_view: &targets.depth,
                solid_view: &targets.solid,
                sampler: &sampler,
                source: terrain_source(),
                shadow_source: TERRAIN_SHADOW_SOURCE,
                faults: &faults,
            },
        );

        let models = ModelPainter::new(
            &device,
            &queue,
            model_painter::Setup {
                format: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
                globals: (&globals_layout, &globals_entries),
                sky: (&sky_layout, &sky_entries),
                shadow: &shadow_layout,
                sampler: &sampler,
                sources: [false, true].map(model_source),
                shadow_source: MODEL_SHADOW_SOURCE,
                faults: &faults,
            },
        );

        let highlights = HighlightPainter::new(
            &device,
            highlight::Setup {
                flat,
                depth: DEPTH_FORMAT,
                globals: &globals_layout,
                image: &image_layout,
                maps: models.map_layout(),
                faults: &faults,
            },
        );

        let effects = EffectPainter::new(
            &device,
            effects::Setup {
                format: config.format,
                depth: DEPTH_FORMAT,
                samples: SAMPLES,
                globals: &globals_layout,
                image: &image_layout,
                source: effect_source(),
                faults: &faults,
            },
        );

        let post = PostPainter::new(
            &device,
            post::Setup {
                format: config.format,
                globals: &globals_layout,
                source: post_source(),
                clouds: clouds_source(),
                faults: &faults,
            },
        );

        let stamps = Stamps::new(&device, &queue);
        Self {
            surface,
            device,
            queue,
            config,
            description,
            targets,
            plain,
            patterned,
            whole: false,
            sky,
            stretch,
            pointer,
            pointer_last,
            pointer_place,
            pointer_group,
            vignette,
            vignette_colour,
            vignette_group,
            overlay,
            gui,
            flat,
            terrain,
            models,
            highlights,
            effects,
            post,
            local_lights,
            shadow,
            globals,
            globals_group,
            shadow_maps,
            image_layout,
            sky_layout,
            sampler,
            sky_sampler,
            white,
            images: HashMap::new(),
            sky_group: None,
            mesh,
            instances,
            instance_room,
            runner: None,
            host_prepares: false,
            faults,
            stamps,
            timer: None,
            detail: Detail::FULL,
            drawn_maps: Default::default(),
        }
    }
}
