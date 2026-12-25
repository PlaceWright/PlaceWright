//! The passes that draw the world: what is solid, the water, and what can be seen
//! through.

use crate::device::draw::{Mark, Timed};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::frame::plan::{self, INSTANCE_FLOATS};
use crate::math::{self, Mat4};
use crate::Frame;

/// What the world of a frame is drawn from, and into.
pub(super) struct World<'a> {
    pub frame: &'a Frame,
    pub view: &'a Mat4,
    pub instances: &'a [f32],
    pub target: &'a wgpu::TextureView,
    /// Whether a highlight is in view.
    pub highlit: bool,
    /// Whether no pass of the frame comes after the world's.
    pub last: bool,
    /// Whether the target encodes sRGB itself.
    pub encodes: bool,
    /// Whether the pointer is drawn with the world, and not over the finished picture.
    pub pointer: bool,
}

impl WgpuRenderer {
    /// Draws the world, and says whether all of it was drawn as it is meant to be.
    /// `draws` are the blocks', those from `clear_from` on of what can be seen through.
    pub(super) fn draw_world(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        world: &World<'_>,
        mut draws: Vec<plan::Draw>,
        clear_from: usize,
        timed: &mut Timed<'_, '_>,
        mark: &mut Mark<'_>,
    ) -> bool {
        let World {
            frame,
            view,
            instances,
            target,
            highlit,
            ..
        } = *world;
        // With water in view, the picture is drawn in three passes: what is solid, then
        // the water, which reads the depth and the picture the first left, then what can
        // be seen through. Without, in one, which keeps nothing and copies nothing.
        // Highlights go over all of that, in passes of their own, and what is over them
        // then in one more.
        let water = self.terrain.sees_water(view);
        let mut whole = true;
        let mut clear = draws.split_off(clear_from.min(draws.len()));
        {
            let mut pass = self.main_pass(
                encoder,
                match (water, highlit) {
                    (true, _) => Some(&self.targets.solid),
                    (false, true) => None,
                    (false, false) => Some(target),
                },
                true,
                !water && !highlit,
                timed(!water && !highlit && world.last),
            );
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_bind_group(1, &self.white.group, &[]);
            if let Some((_, sky, ..)) = &self.sky_group {
                pass.set_bind_group(2, sky, &[]);
            }
            self.terrain.draw_land(&mut pass, view);
            mark(&mut pass, "terrain ground");
            self.terrain.draw_grass(
                &mut pass,
                view,
                frame.camera.transform.position,
                self.grass_reach(),
            );
            mark(&mut pass, "grass");
            whole &= self.draw_blocks(&mut pass, draws);
            mark(&mut pass, "blocks");
            whole &= self.models.draw_solid(&mut pass, view);
            mark(&mut pass, "models");
            // The sky last of what is solid, where nothing is in front of it: only where
            // the depth is still as cleared, at the far plane, so a pixel that something
            // solid covers costs nothing.
            pass.set_bind_group(1, &self.white.group, &[]);
            whole &= self.sky.get().is_some();
            if let Some(sky) = self.sky.get() {
                pass.set_pipeline(sky);
                pass.draw(0..3, 0..1);
            }
            self.post.draw_clouds(&mut pass);
            mark(&mut pass, "sky");
            if !water {
                let clear = std::mem::take(&mut clear);
                whole &= self.draw_clear(&mut pass, clear, frame, instances);
                mark(&mut pass, "see-through blocks and effects");
                if !highlit {
                    whole &= self.draw_last(&mut pass, world, mark);
                }
            }
        }
        if water {
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("water"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.targets.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    // Read only, so the shader can read it too.
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.targets.depth,
                        depth_ops: None,
                        stencil_ops: None,
                    }),
                    ..Default::default()
                });
                mark(&mut pass, "solid: store and resolve");
                pass.set_bind_group(0, &self.globals_group, &[]);
                if let Some((_, sky, ..)) = &self.sky_group {
                    pass.set_bind_group(2, sky, &[]);
                }
                self.terrain.draw_water(&mut pass, view);
                mark(&mut pass, "water");
            }
            let mut pass = self.main_pass(
                encoder,
                (!highlit).then_some(target),
                false,
                !highlit,
                timed(!highlit && world.last),
            );
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &self.globals_group, &[]);
            pass.set_bind_group(1, &self.white.group, &[]);
            if let Some((_, sky, ..)) = &self.sky_group {
                pass.set_bind_group(2, sky, &[]);
            }
            whole &= self.draw_clear(&mut pass, clear, frame, instances);
            mark(&mut pass, "see-through blocks and effects");
            if !highlit {
                whole &= self.draw_last(&mut pass, world, mark);
            }
        }
        if highlit {
            self.highlights.draw(
                &self.device,
                encoder,
                [&self.globals_group, &self.white.group],
                &self.mesh,
                &self.models,
                view,
                &self.targets.flat,
                &self.targets.depth,
                mark,
            );
            let last = timed(world.last);
            let mut pass = self.main_pass(encoder, Some(target), false, true, last);
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &self.globals_group, &[]);
            whole &= self.draw_last(&mut pass, world, mark);
        }
        whole
    }

    /// Draws what is last in the world's last pass: the adornments, the interfaces in the world, the
    /// vignette and the pointer. Says whether each was drawn that was wanted.
    fn draw_last(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        world: &World<'_>,
        mark: &mut Mark<'_>,
    ) -> bool {
        let image = |name: Option<&str>| match name {
            Some(name) => self.images.get(name).map(|held| &held.group),
            None => Some(&self.white.group),
        };
        self.adorns.draw(pass, &image);
        mark(pass, "adornments");
        self.gui.draw_world(pass, &world.frame.gui);
        mark(pass, "gui");
        let whole = self.draw_over(pass, world.frame, world.encodes, world.pointer);
        mark(pass, "vignette and pointer");
        whole
    }

    /// A pass that draws into the picture: cleared if `first`, and resolved into
    /// `resolve` if there is one. What it drew is kept unless it is the `last`.
    fn main_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        resolve: Option<&wgpu::TextureView>,
        first: bool,
        last: bool,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> wgpu::RenderPass<'e> {
        let store = if last {
            wgpu::StoreOp::Discard
        } else {
            wgpu::StoreOp::Store
        };
        let store_depth = if self.post.reads_depth() {
            wgpu::StoreOp::Store
        } else {
            store
        };
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.color,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    // The sky covers every pixel.
                    load: if first {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: if first {
                        wgpu::LoadOp::Clear(0.0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: store_depth,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            ..Default::default()
        })
    }

    /// Draws blocks, and says whether each was drawn by the pipeline it wanted. A draw
    /// with a pattern in it needs the patterned pipelines; one without is drawn the
    /// same by either. Until neither is made, none is drawn.
    pub(super) fn draw_blocks(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        draws: Vec<plan::Draw>,
    ) -> bool {
        let (plain, patterned) = (self.plain.made(), self.patterned.made());
        let mut whole = true;
        let mut ours = false;
        for draw in draws {
            if let Some(block) = draw.model {
                whole &= self.models.draw_clear(pass, block);
                ours = false;
                continue;
            }
            if !std::mem::replace(&mut ours, true) {
                pass.set_vertex_buffer(0, self.mesh.slice(..));
                pass.set_vertex_buffer(1, self.instances.slice(..));
            }
            let (wanted, other) = if draw.patterned {
                (patterned, plain)
            } else {
                (plain, patterned)
            };
            whole &= wanted.is_some();
            let Some(blocks) = wanted.or(other) else {
                continue;
            };
            pass.set_pipeline(if draw.writes_depth {
                &blocks.solid
            } else {
                &blocks.overlay
            });
            let image = match &draw.image {
                Some(name) => self.images.get(&**name).unwrap_or(&self.white),
                None => &self.white,
            };
            pass.set_bind_group(1, &image.group, &[]);
            pass.draw(draw.vertices, draw.instances);
        }
        whole
    }

    /// Draws what can be seen through, blocks and effects together, the farthest first,
    /// and says whether each block was drawn by the pipeline it wanted. `draws` are the
    /// blocks', in that order, of the frame's `instances`.
    fn draw_clear(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        mut draws: Vec<plan::Draw>,
        frame: &Frame,
        instances: &[f32],
    ) -> bool {
        let Some(effects) = &frame.effects else {
            return self.draw_blocks(pass, draws);
        };
        let eye = frame.camera.seen_from();
        let away = |draw: &plan::Draw| {
            let middle = match draw.model {
                Some(block) => frame.blocks.get(block)?.transform.position,
                None => {
                    let from = draw.instances.start as usize * INSTANCE_FLOATS + 12;
                    let at = instances.get(from..from + 3)?;
                    [at[0], at[1], at[2]]
                }
            };
            Some(math::away(middle, eye))
        };
        let image = |name: Option<&str>| match name {
            Some(name) => self.images.get(name).map(|held| &held.group),
            None => Some(&self.white.group),
        };
        let mut whole = true;
        let mut turn = 0;
        let batches: Vec<f32> = self.effects.distances().collect();
        while turn < batches.len() {
            // The blocks behind the next batch, then the batches behind the block after.
            let behind = draws
                .iter()
                .position(|draw| away(draw).is_some_and(|away| away < batches[turn]))
                .unwrap_or(draws.len());
            let nearer = draws.split_off(behind);
            whole &= self.draw_blocks(pass, std::mem::replace(&mut draws, nearer));
            let next = draws.first().and_then(away);
            let last = batches[turn..]
                .iter()
                .position(|batch| next.is_some_and(|next| *batch <= next))
                .map_or(batches.len(), |count| turn + count.max(1));
            self.effects.draw(pass, effects, turn..last, &image);
            turn = last;
        }
        whole & self.draw_blocks(pass, draws)
    }
}
