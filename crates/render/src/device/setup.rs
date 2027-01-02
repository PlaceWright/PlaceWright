//! Everything the renderer makes at the start: what the first frame needs at once, and
//! the pipelines that draw the world to be made later.

use std::collections::HashMap;

use wgpu::util::DeviceExt;

use crate::adorn::{self, AdornPainter};
use crate::device::faults::{catch_errors, catch_loss, shader, Faults, Lost};
use crate::device::graphics::{anisotropy_clamp, Attached};
use crate::device::images::{hold, SKY_IMAGES};
use crate::device::later::Later;
use crate::device::make::{
    bind, bind_whole, bytes, group_layout, image_entry, pipeline_layout, sampler_entry,
    shadow_maps_entry, uniform_buffer, uniform_entry,
};
use crate::device::over::{over_pipeline, POINTER_FLOATS};
use crate::device::pipeline::full_screen;
use crate::device::shaders::{
    adorn_source, block_source, clouds_source, effect_source, model_shadow_source, model_source,
    post_source, sky_source, terrain_source, POINTER_SOURCE, STRETCH_SOURCE, TERRAIN_SHADOW_SOURCE,
    VIGNETTE_SOURCE,
};
use crate::device::targets;
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::effects::{self, EffectPainter};
use crate::frame::globals::GLOBALS_FLOATS;
use crate::frame::stamps::Stamps;
use crate::gui::gui_painter::{self, GuiPainter};
use crate::gui::overlay::OverlayPainter;
use crate::highlight::{self, HighlightPainter};
use crate::lighting::local_lights::{self, LocalLights};
#[cfg(target_arch = "wasm32")]
use crate::lighting::near_lights::NearLights;
use crate::lighting::shadow::MAPS;
use crate::lighting::shadow_maps::{shadow_maps, shadow_pipeline};
use crate::models::model_painter::{self, ModelPainter};
use crate::parts::block_pipelines::{instance_buffer, BlockMaker, Blocks};
use crate::parts::material;
use crate::parts::mesh::meshes;
use crate::post::{self, PostPainter};
use crate::terrain::terrain_painter::{self, TerrainPainter};
use crate::{Detail, Image};

/// What the group every pass binds is made of, beside the numbers, the sun's shadow maps and the
/// lights'.
pub(super) struct GlobalsParts {
    layout: wgpu::BindGroupLayout,
    shadow_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    materials: wgpu::Buffer,
}

impl GlobalsParts {
    fn bind(
        &self,
        device: &wgpu::Device,
        globals: &wgpu::Buffer,
        shadow_maps: &wgpu::TextureView,
        local_lights: &LocalLights,
    ) -> wgpu::BindGroup {
        let [light_numbers, light_maps] = local_lights.bound();
        let resources = [
            globals.as_entire_binding(),
            wgpu::BindingResource::TextureView(shadow_maps),
            wgpu::BindingResource::Sampler(&self.shadow_sampler),
            light_numbers,
            light_maps,
            self.materials.as_entire_binding(),
        ];
        bind(device, "globals", &self.layout, resources)
    }
}

impl WgpuRenderer {
    /// Sets up drawing to a window or canvas the device has been attached to. Makes
    /// only what the first frame needs, the overlay among it; what draws the world
    /// is made later, on the host's runner if it gives one (see
    /// [`set_runner`](Self::set_runner)), else where it is first needed.
    pub fn attached(attached: Attached) -> Self {
        // From here an error of the device is kept to be told, not a panic of
        // whichever thread made it.
        let faults = catch_errors(&attached.device);
        let lost = catch_loss(&attached.device);
        Self::told(attached, faults, lost)
    }

    /// [`attached`](Self::attached), with where the device's errors and its loss are told.
    pub(super) fn told(attached: Attached, faults: Faults, lost: Lost) -> Self {
        let Attached {
            surface,
            device,
            queue,
            config,
            flat,
            description,
            bends,
            llvmpipe,
        } = attached;
        let targets = targets::targets(&device, &config, flat, 1.0);

        let globals = uniform_buffer(&device, "globals", GLOBALS_FLOATS * 4);
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let mut globals_entries = vec![
            uniform_entry(0, both),
            shadow_maps_entry(1),
            wgpu::BindGroupLayoutEntry {
                visibility: both,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ..sampler_entry(2)
            },
        ];
        globals_entries.extend(local_lights::entries());
        globals_entries.push(uniform_entry(5, wgpu::ShaderStages::FRAGMENT));
        let globals_layout = group_layout(&device, "globals", &globals_entries);

        let shadow_layout = group_layout(
            &device,
            "shadow map",
            &[uniform_entry(0, wgpu::ShaderStages::VERTEX)],
        );
        let (all_shadow_maps, shadow_maps) = shadow_maps(
            &device,
            "shadow maps",
            [Detail::FULL.shadow_size, MAPS as u32],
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
        let materials = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("materials"),
            contents: &bytes(&material::told()),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let globals_parts = GlobalsParts {
            layout: globals_layout.clone(),
            shadow_layout: shadow_layout.clone(),
            shadow_sampler,
            materials,
        };
        let globals_group = globals_parts.bind(&device, &globals, &all_shadow_maps, &local_lights);

        let image_entries = [image_entry(0), sampler_entry(1)];
        let image_layout = group_layout(&device, "image", &image_entries);
        // The six sky images, the sun and the moon, then their sampler.
        let mut sky_entries: Vec<_> = (0..SKY_IMAGES as u32).map(image_entry).collect();
        sky_entries.push(sampler_entry(SKY_IMAGES as u32));
        let sky_layout = group_layout(&device, "sky", &sky_entries);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("image"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // The ground is seen at a shallow angle, where plain filtering blurs.
            anisotropy_clamp: anisotropy_clamp(16, llvmpipe),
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

        let layout = pipeline_layout(
            &device,
            "block",
            &[&globals_layout, &image_layout, &sky_layout],
        );
        let blocks = |patterned: bool| {
            let maker = BlockMaker {
                layout: layout.clone(),
                source: block_source,
                faults: std::sync::Arc::clone(&faults),
                format: config.format,
                patterned,
            };
            Blocks::new(&device, maker)
        };
        let plain = blocks(false);
        let patterned = blocks(true);

        let pointer_place = uniform_buffer(&device, "pointer", POINTER_FLOATS * 4);
        let pointer_layout = group_layout(&device, "pointer", &[uniform_entry(0, both)]);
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
                    &groups.each_ref(),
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
                    &groups.each_ref(),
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
            let layout = pipeline_layout(&device, "stretch", &[&image_layout]);
            let device = device.clone();
            Later::new(Box::new(move || {
                let shader = shader(&device, "stretch", STRETCH_SOURCE, &faults);
                let entry = (&shader, "fragment");
                full_screen(&device, "stretch", &layout, entry, flat, None, false)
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

        let overlay = OverlayPainter::new(&device, config.format, flat, &faults);
        let gui = GuiPainter::new(
            &device,
            gui_painter::Setup {
                globals: &globals_layout,
                screen: flat,
                world: config.format,
                llvmpipe,
            },
            &faults,
        );
        let terrain = TerrainPainter::new(
            &device,
            terrain_painter::Setup {
                format: config.format,
                globals: &globals_layout,
                shadow: &shadow_layout,
                sky: &sky_layout,
                depth_view: &targets.depth,
                solid_view: &targets.solid,
                sampler: &sampler,
                source: terrain_source,
                shadow_source: TERRAIN_SHADOW_SOURCE,
                faults: &faults,
            },
        );

        let models = ModelPainter::new(
            &device,
            &queue,
            model_painter::Setup {
                format: config.format,
                globals: &globals_layout,
                sky: &sky_layout,
                shadow: &shadow_layout,
                sampler: &sampler,
                source: model_source,
                shadow_source: model_shadow_source(bends),
                bends,
                faults: &faults,
            },
        );

        let highlights = HighlightPainter::new(
            &device,
            highlight::Setup {
                flat,
                globals: &globals_layout,
                image: &image_layout,
                maps: models.layouts(),
                faults: &faults,
            },
        );

        let effects = EffectPainter::new(
            &device,
            effects::Setup {
                format: config.format,
                globals: &globals_layout,
                image: &image_layout,
                source: effect_source(),
                faults: &faults,
            },
        );

        let adorns = AdornPainter::new(
            &device,
            adorn::Setup {
                format: config.format,
                globals: &globals_layout,
                image: &image_layout,
                source: adorn_source(),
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
        #[allow(unused_mut)] // Nothing is started here natively.
        let mut renderer = Self {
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
            bends,
            llvmpipe,
            terrain,
            models,
            highlights,
            effects,
            adorns,
            post,
            local_lights,
            shadow,
            globals,
            globals_group,
            globals_parts,
            shadow_maps,
            shadow_maps_size: Detail::FULL.shadow_size,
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
            viewports: Default::default(),
            given: 0,
            away: None,
            host_prepares: false,
            faults,
            lost,
            stamps,
            timer: None,
            watch: None,
            detail: Detail::FULL,
            lights: Default::default(),
            drawn_maps: Default::default(),
            models_cast: false,
            stills: Default::default(),
            steady: Default::default(),
            waited: Default::default(),
            blocks_move: Default::default(),
            kept_maps: Default::default(),
            kept_roofs: None,
            planned: Default::default(),
            around: None,
            acquired: None,
        };
        // A browser compiles away from the page from the start.
        #[cfg(target_arch = "wasm32")]
        {
            // Most places have no lamps, and no viewport has.
            renderer.plain.made.want(NearLights::NONE);
            renderer.away = Some(renderer.device.clone());
            renderer.start_pipelines(false);
        }
        renderer
    }

    /// Makes the sun's shadow maps anew, of `size` texels each way. The next frame draws them.
    pub(super) fn size_shadow_maps(&mut self, size: u32) {
        let (parts, device) = (&self.globals_parts, &self.device);
        let sides = [size, MAPS as u32];
        let (all, maps) = shadow_maps(device, "shadow maps", sides, &parts.shadow_layout);
        self.globals_group = parts.bind(device, &self.globals, &all, &self.local_lights);
        self.shadow_maps = maps;
        self.shadow_maps_size = size;
        self.drawn_maps = Default::default();
        self.stills = Default::default();
        self.steady = Default::default();
        self.waited = Default::default();
        self.kept_maps = Default::default();
        self.kept_roofs = None;
    }
}
