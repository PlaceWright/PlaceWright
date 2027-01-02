//! A frame drawn: what it needs is sent, then its passes run in order.

use std::ops::Range;

use crate::device::images::sky_names;
use crate::device::make::{bytes, picture_pass};
use crate::device::targets::{drawn_side, is_srgb};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::device::world_pass::World;
use crate::frame::globals::{globals, GLOBALS_FLOATS};
use crate::frame::plan::{self, Plan, INSTANCE_FLOATS};
use crate::gui::gui_painter;
use crate::gui::overlay::Ground;
use crate::lighting::light::Lit;
use crate::lighting::near_lights::NearLights;
use crate::lighting::shadow::{self, CASCADES};
use crate::math;
use crate::models::level::Sight;
use crate::parts::block_pipelines::instance_buffer;
use crate::Frame;

/// What a pass writes for the frame's timer, given its name and whether it is the last.
pub(super) type Timed<'a, 't> =
    dyn FnMut(&'static str, bool) -> Option<wgpu::RenderPassTimestampWrites<'t>> + 'a;
/// Stamps what the time up to now was spent on.
pub(super) type Mark<'a> = dyn FnMut(&mut wgpu::RenderPass<'_>, &'static str) + 'a;

/// The plan of the world's blocks, kept from frame to frame.
#[derive(Default)]
pub(super) struct Planned {
    /// What it was made of: the painter's standing changes, and how many images and meshes had
    /// been given.
    of: Option<(u64, u64)>,
    eye: [u32; 3],
    pub(super) plan: Plan,
    /// The corners and instances of each draw of the blocks that cast shadows.
    pub(super) shadow_draws: Vec<(Range<u32>, Range<u32>)>,
    /// A key of the blocks that cast shadows.
    pub(super) casters_key: u64,
    /// Whether the device has its instances.
    pub(super) sent: bool,
}

impl WgpuRenderer {
    /// Puts the blocks' instances on the device, for the draws after it.
    pub(super) fn send_instances(&mut self, instances: &[f32]) {
        let count = instances.len() / INSTANCE_FLOATS;
        if count > self.instance_room {
            self.instance_room = count.next_power_of_two();
            self.instances = instance_buffer(&self.device, self.instance_room);
        }
        self.queue
            .write_buffer(&self.instances, 0, &bytes(instances));
    }

    /// Plans the blocks of a frame that are drawn as their own shapes, if any of them or what they
    /// are planned by has changed.
    fn plan_blocks(&mut self, frame: &Frame) {
        let eye = frame.camera.seen_from().map(f32::to_bits);
        let of = (self.models.standing_changes(), self.given);
        let was = &self.planned;
        // Only the order of those seen through goes by where they are seen from.
        let ordered = was.plan.clear_from == was.plan.draws.len() || was.eye == eye;
        if was.of == Some(of) && ordered {
            return;
        }
        let has_image = |name: &str| self.images.contains_key(name);
        let plan = plan::plan(frame, &has_image, self.models.standing());
        let shadow_draws: Vec<_> = plan.shadow_draws().collect();
        self.planned = Planned {
            of: Some(of),
            eye,
            casters_key: shadow::casters_key(&plan.instances, INSTANCE_FLOATS, &shadow_draws),
            shadow_draws,
            plan,
            sent: false,
        };
    }

    /// Draws a frame to a texture of the picture's size and format.
    pub(super) fn draw(&mut self, frame: &Frame, picture: &wgpu::Texture) {
        let shown = &picture.create_view(&Default::default());
        self.models.next_frame();
        // The pictures within this one are drawn and sent first: they are drawn from the
        // same buffers.
        let viewports_whole = self.draw_viewports(&frame.viewports);
        self.light(NearLights::of(frame, &self.detail));
        // Drawn smaller only once there is what stretches it.
        let resolution = match self.stretch.get() {
            Some(_) => self.detail.resolution,
            None => 1.0,
        };
        if self.targets.resolution != resolution {
            self.remake_targets(resolution);
        }
        let small = self.targets.small.clone();
        let target = small.as_ref().map_or(shown, |(view, _)| view);
        // The frame's first pass and its last note the time, if the host asks for it.
        let mut timer = self.timer.take();
        let timing = timer.as_ref().filter(|timer| timer.free());
        let mut first_pass = true;
        let mut timed = |name: &'static str, last: bool| {
            let first = std::mem::take(&mut first_pass);
            timing.and_then(|timer| timer.writes(name, first, last))
        };
        let aspect = self.config.width as f32 / self.config.height as f32;
        let view_projection = math::view_projection(&frame.camera, aspect);
        let drawn = [self.config.width, self.config.height]
            .map(|side| drawn_side(side, self.targets.resolution));
        let marks = self.highlights.number(&self.queue, frame, drawn);
        let sight = Sight::new(
            &frame.camera,
            drawn,
            self.detail.mesh_strays,
            self.detail.mesh_least,
        );
        self.models
            .plan(&self.device, &self.queue, &frame.blocks, sight, marks);
        // Whether a highlight is in view, which takes passes of its own.
        let highlit = self.highlights.plan(
            &self.device,
            &self.queue,
            frame,
            &self.models,
            &view_projection,
            drawn,
        );
        self.plan_blocks(frame);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        // Stamps of what each part costs the device, where it was asked to measure.
        let mut stamps = self.stamps.take();
        if let Some(stamps) = &mut stamps {
            stamps.begin();
        }
        let mut mark = |pass: &mut wgpu::RenderPass<'_>, label: &'static str| {
            if let Some(stamps) = &mut stamps {
                stamps.mark(pass, label);
            }
        };
        self.terrain.prepare(
            &self.device,
            &self.queue,
            &mut encoder,
            frame.terrain.as_ref(),
            (&self.images, self.given),
            frame.time,
        );
        // Whether all the frame wants is drawn as it is meant to be.
        let mut whole = viewports_whole;
        whole &= self.terrain.light(self.lights) || frame.terrain.is_none();
        whole &= !highlit || self.highlights.ready();
        let highlit = highlit && self.highlights.ready();

        let lit = Lit::new(&frame.lighting);
        let names = sky_names(frame.lighting.sky.as_ref());
        self.bind_sky(&names, &lit.sky_turn);
        let has: Vec<bool> = names
            .iter()
            .map(|name| matches!(name, Some(name) if self.images.contains_key(&**name)))
            .collect();
        let sky_light = self.sky_group.as_ref().map_or([[0.0; 3]; 6], |sky| sky.2);

        let size = self.shadow_maps_size;
        let maps = shadow::cascades(
            &frame.camera,
            aspect,
            lit.towards_light,
            size,
            self.detail.shadow_reach,
        );
        let maps = shadow::keep(&self.kept_maps, maps, size);
        self.kept_maps = maps.map(Some);
        let shadows = lit.shadow > 0.0
            && (!self.planned.plan.casters.is_empty()
                || self.models.casts_any()
                || self.terrain.has_ground())
            && lit.light.iter().any(|c| *c > 0.0);
        // What stands under a roof is told apart only where it is lit otherwise.
        let roofs = lit
            .indoors
            .map(|_| shadow::keep_roofs(self.kept_roofs.as_ref(), &frame.camera, size));
        self.kept_roofs = roofs;
        whole &= !(shadows || roofs.is_some()) || self.shadow.get().is_some();
        let shadows = shadows && self.shadow.get().is_some();
        let roofs = roofs.filter(|_| self.shadow.get().is_some());
        let encodes = is_srgb(self.config.format);
        let globals = globals(
            frame,
            &self.detail,
            &lit,
            &maps,
            roofs.as_ref(),
            &has,
            &sky_light,
            aspect,
            shadows,
            encodes,
        );
        debug_assert_eq!(globals.len(), GLOBALS_FLOATS);
        self.queue.write_buffer(&self.globals, 0, &bytes(&globals));

        let effects = frame.effects.as_ref();
        let eye = frame.camera.seen_from();
        whole &= self
            .effects
            .prepare(&self.device, &self.queue, effects, eye);
        whole &= self.adorns.prepare(
            &self.device,
            &self.queue,
            &frame.adorns,
            eye,
            self.config.height,
        );
        let light_maps = self.local_lights.send(
            &self.queue,
            effects,
            &frame.camera,
            aspect,
            [self.config.width, self.config.height]
                .map(|side| drawn_side(side, self.targets.resolution) as f32),
            &self.detail,
            self.shadow.get().is_some(),
        );

        // The interfaces are sent, and their groups drawn, before the picture.
        let rows = drawn_side(self.config.height, self.targets.resolution);
        let (images, viewports) = (&self.images, &self.viewports);
        whole &= self.gui.prepare(
            gui_painter::Job {
                device: &self.device,
                queue: &self.queue,
                encoder: &mut encoder,
                image: &|name| {
                    let held = images.get(name).map(|held| &held.view);
                    held.or_else(|| viewports.picture(name)).cloned()
                },
                timed: &mut timed,
                mark: &mut mark,
            },
            &frame.gui,
            &frame.camera,
            [self.config.width, self.config.height],
            rows,
        );
        // Whether an interface is drawn over the finished picture, and the pointer
        // over that.
        let over = self.gui.has_screen(&frame.gui);
        let sky = frame.lighting.sky.as_ref();
        let sun = sky.is_none_or(|sky| sky.celestial_bodies_shown);
        whole &= self.post.prepare(
            &self.device,
            &self.queue,
            &frame.post,
            &self.detail,
            &frame.camera,
            sun.then_some(frame.lighting.sun_direction),
            [self.config.width, self.config.height].map(|side| drawn_side(side, resolution)),
            &self.targets.depth,
        );
        // Where the world is drawn: the picture, or what it is made from.
        let finish = self.post.input().cloned();
        let (finished, target) = (target, finish.as_ref().unwrap_or(target));
        // The pointer is no part of what is changed.
        let pointer_last = (over || finish.is_some()) && frame.pointer.is_some();

        if !self.planned.sent {
            // Taken out while they are sent, and put back.
            let planned = std::mem::take(&mut self.planned);
            self.send_instances(&planned.plan.instances);
            self.planned = Planned {
                sent: true,
                ..planned
            };
        }

        if !self.models_cast && self.models.casts() {
            // The maps drawn until now are without them.
            self.models_cast = true;
            self.drawn_maps = Default::default();
            self.local_lights.forget();
        }
        let first = if shadows { 0 } else { CASCADES };
        let looked_in: Vec<_> = maps.into_iter().filter(|_| shadows).chain(roofs).collect();
        if !looked_in.is_empty() {
            self.draw_sun_shadows(&mut encoder, (first, &looked_in), &mut timed, &mut mark);
        }
        self.draw_light_shadows(&mut encoder, &light_maps, &mut timed, &mut mark);
        let world = World {
            frame,
            view: &view_projection,
            target,
            highlit,
            last: small.is_none() && !over && !pointer_last && finish.is_none(),
            encodes,
            pointer: !pointer_last,
        };
        whole &= self.draw_world(&mut encoder, &world, &mut timed, &mut mark);
        if finish.is_some() {
            let last = small.is_none() && !over && !pointer_last;
            self.post.run(&mut encoder, finished, timed("post", last));
        }
        // The shown picture as the numbers it is stored as, where the device can view it so:
        // it is stretched, and an interface's colours are mixed, as those.
        let flat = picture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("flat shown"),
            format: Some(self.flat),
            ..Default::default()
        });
        // Both in one pass, as each more has a device that draws in tiles read the whole
        // picture back and write it out again.
        let stretched = small.as_ref().zip(self.stretch.get());
        if stretched.is_some() || over {
            let (label, load) = match stretched {
                Some(_) => ("stretch", wgpu::LoadOp::Clear(wgpu::Color::BLACK)),
                None => ("gui", wgpu::LoadOp::Load),
            };
            let mut pass = picture_pass(
                &mut encoder,
                label,
                &flat,
                load,
                timed(label, !pointer_last),
            );
            if let Some(((_, group), stretch)) = stretched {
                pass.set_pipeline(stretch);
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
            }
            if over {
                mark(&mut pass, "between passes");
                self.gui.draw_screen(&mut pass, &frame.gui);
                mark(&mut pass, "gui");
            }
        }
        if pointer_last {
            let mut pass = picture_pass(
                &mut encoder,
                "pointer",
                shown,
                wgpu::LoadOp::Load,
                timed("pointer", true),
            );
            whole &= self.draw_pointer(&mut pass, &self.pointer_last, frame, encodes);
        }
        self.whole = whole;
        // Where the picture is a part of a window, the overlay is that window's.
        if self.around.is_none() {
            self.overlay.draw(
                &self.device,
                &self.queue,
                &mut encoder,
                shown,
                [self.config.width, self.config.height],
                Ground::Picture { encodes },
            );
        }
        if let Some(stamps) = &mut stamps {
            // A pass that draws nothing, to stamp the end of the last pass's resolve
            // and of the overlay.
            let mut pass = picture_pass(&mut encoder, "stamp", shown, wgpu::LoadOp::Load, None);
            stamps.mark(&mut pass, "resolve and overlay");
            drop(pass);
            stamps.end(&mut encoder);
        }
        let timed = timing.is_some();
        if let Some(timer) = timing {
            timer.end(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        if let Some(watch) = &self.watch {
            watch.sent(&self.queue);
        }
        if let Some(stamps) = &mut stamps {
            stamps.sent();
        }
        self.stamps = stamps;
        if let (true, Some(timer)) = (timed, &mut timer) {
            timer.sent();
        }
        self.timer = timer;
    }
}
