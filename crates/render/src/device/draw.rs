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
use crate::lighting::light::Lit;
use crate::lighting::shadow::{self, CASCADES};
use crate::lighting::shadow_maps::SHADOW_SIZE;
use crate::math;
use crate::parts::block_pipelines::instance_buffer;
use crate::Frame;

/// What a pass writes for the frame's timer, given whether it is the last.
pub(super) type Timed<'a, 't> = dyn FnMut(bool) -> Option<wgpu::RenderPassTimestampWrites<'t>> + 'a;
/// Stamps what the time up to now was spent on.
pub(super) type Mark<'a> = dyn FnMut(&mut wgpu::RenderPass<'_>, &'static str) + 'a;
/// The corners and instances of each draw of the blocks that cast shadows.
pub(super) type ShadowDraws = [(Range<u32>, Range<u32>)];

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

    /// Draws a frame to a texture of the picture's size and format.
    pub(super) fn draw(&mut self, frame: &Frame, picture: &wgpu::Texture) {
        let shown = &picture.create_view(&Default::default());
        self.models.next_frame();
        // The pictures within this one are drawn and sent first: they are drawn from the
        // same buffers.
        let viewports_whole = self.draw_viewports(&frame.viewports);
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
        let mut timed = |last: bool| {
            let first = std::mem::take(&mut first_pass);
            timing.and_then(|timer| timer.writes(first, last))
        };
        let aspect = self.config.width as f32 / self.config.height as f32;
        let view_projection = math::view_projection(&frame.camera, aspect);
        let drawn = [self.config.width, self.config.height]
            .map(|side| drawn_side(side, self.targets.resolution));
        let marks = self.highlights.number(&self.queue, frame, drawn);
        self.models.plan(
            &self.device,
            &self.queue,
            &frame.blocks,
            frame.camera.transform.position,
            marks,
        );
        // Whether a highlight is in view, which takes passes of its own.
        let highlit = self.highlights.plan(
            &self.device,
            &self.queue,
            frame,
            &self.models,
            &view_projection,
            drawn,
        );
        let planned = plan::plan(frame, &|name| self.images.contains_key(name), &|block| {
            self.models.stand(block)
        });
        let shadow_draws: Vec<_> = planned.shadow_draws().collect();
        let Plan {
            instances,
            draws,
            casters,
            clear_from,
            ..
        } = planned;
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
            &self.images,
            frame.time,
        );
        // Whether all the frame wants is drawn as it is meant to be.
        let mut whole = viewports_whole && (frame.terrain.is_none() || !self.terrain.waits());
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

        let maps = shadow::cascades(
            &frame.camera,
            aspect,
            lit.towards_light,
            SHADOW_SIZE,
            self.detail.shadow_reach,
        );
        let shadows = lit.shadow > 0.0
            && (!casters.is_empty() || self.models.casts_any() || self.terrain.has_ground())
            && lit.light.iter().any(|c| *c > 0.0);
        // What stands under a roof is told apart only where it is lit otherwise.
        let roofs = lit
            .indoors
            .map(|_| shadow::roofs(&frame.camera, SHADOW_SIZE));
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

        self.send_instances(&instances);

        let first = if shadows { 0 } else { CASCADES };
        let looked_in: Vec<_> = maps.into_iter().filter(|_| shadows).chain(roofs).collect();
        if !looked_in.is_empty() {
            self.draw_sun_shadows(
                &mut encoder,
                (first, &looked_in),
                &instances,
                &shadow_draws,
                &mut timed,
                &mut mark,
            );
        }
        self.draw_light_shadows(
            &mut encoder,
            &light_maps,
            &instances,
            &shadow_draws,
            &mut timed,
            &mut mark,
        );
        let world = World {
            frame,
            view: &view_projection,
            instances: &instances,
            target,
            highlit,
            last: small.is_none() && !over && !pointer_last && finish.is_none(),
            encodes,
            pointer: !pointer_last,
        };
        whole &= self.draw_world(
            &mut encoder,
            &world,
            draws,
            clear_from,
            &mut timed,
            &mut mark,
        );
        if finish.is_some() {
            let last = small.is_none() && !over && !pointer_last;
            self.post.run(&mut encoder, finished, timed(last));
        }
        if let (Some((_, group)), Some(stretch)) = (&small, self.stretch.get()) {
            let mut pass = picture_pass(
                &mut encoder,
                "stretch",
                shown,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                timed(!over && !pointer_last),
            );
            pass.set_pipeline(stretch);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        if over {
            // Drawn as sRGB numbers, as an interface's colours are mixed, where the
            // device can view the picture so.
            let flat = picture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("gui"),
                format: Some(self.flat),
                ..Default::default()
            });
            let mut pass = picture_pass(
                &mut encoder,
                "gui",
                &flat,
                wgpu::LoadOp::Load,
                timed(!pointer_last),
            );
            mark(&mut pass, "between passes");
            self.gui.draw_screen(&mut pass, &frame.gui);
            mark(&mut pass, "gui");
        }
        if pointer_last {
            let mut pass = picture_pass(
                &mut encoder,
                "pointer",
                shown,
                wgpu::LoadOp::Load,
                timed(true),
            );
            whole &= self.draw_pointer(&mut pass, &self.pointer_last, frame, encodes);
        }
        self.whole = whole;
        self.overlay.draw(
            &self.device,
            &self.queue,
            &mut encoder,
            shown,
            [self.config.width, self.config.height],
            encodes,
        );
        if let Some(stamps) = &mut stamps {
            // A pass that draws nothing, to stamp the end of the last pass's resolve
            // and of the overlay.
            let mut pass = picture_pass(&mut encoder, "stamp", shown, wgpu::LoadOp::Load, None);
            stamps.mark(&mut pass, "resolve and overlay");
            drop(pass);
            stamps.end(&mut encoder);
        }
        self.stamps = stamps;
        let timed = timing.is_some();
        if let Some(timer) = timing {
            timer.end(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        if let (true, Some(timer)) = (timed, &mut timer) {
            timer.sent();
        }
        self.timer = timer;
    }
}
