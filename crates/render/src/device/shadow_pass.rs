//! The passes that draw what casts shadows into the shadow maps.

use crate::device::draw::{Mark, ShadowDraws, Timed};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::frame::plan::INSTANCE_FLOATS;
use crate::lighting::shadow::{self, Drawn, Redraw};
use crate::lighting::shadow_maps::SHADOW_SIZE;
use crate::lighting::{keys, local_lights};

impl WgpuRenderer {
    /// Draws the sun's shadow maps and the roofs', those whose shadows have changed.
    /// `maps` are those the frame looks in, after the number of the first of them.
    pub(super) fn draw_sun_shadows(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        (first, maps): (usize, &[shadow::Cascade]),
        instances: &[f32],
        shadow_draws: &ShadowDraws,
        timed: &mut Timed<'_, '_>,
        mark: &mut Mark<'_>,
    ) {
        let Some((shadow_pipeline, clear_pipeline)) = self.shadow.get() else {
            return;
        };
        let mut casts = shadow::casts(instances, INSTANCE_FLOATS, shadow_draws, maps, SHADOW_SIZE);
        self.models.casts(maps, SHADOW_SIZE, &mut casts);
        let ground = self.terrain.ground_key();
        for (((map, held), casts), drawn) in maps
            .iter()
            .zip(&self.shadow_maps[first..])
            .zip(casts)
            .zip(&mut self.drawn_maps[first..])
        {
            // A map is drawn again only where what it would show has changed.
            let now = Drawn::new(map, ground, casts);
            let part = match shadow::redraw(drawn.as_ref(), &now, SHADOW_SIZE) {
                Redraw::Nothing => continue,
                Redraw::All => None,
                Redraw::Part {
                    x,
                    y,
                    width,
                    height,
                } => Some([x, y, width, height]),
            };
            *drawn = Some(now);
            held.send(&self.queue, &map.matrix);
            let mut pass = held.pass(encoder, "shadow map", part.is_some(), timed(false));
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &held.group, &[]);
            // Only the part is cleared and drawn, and only what can reach it.
            let reach = match part {
                Some([x, y, width, height]) => {
                    pass.set_scissor_rect(x, y, width, height);
                    pass.set_pipeline(clear_pipeline);
                    pass.draw(0..3, 0..1);
                    shadow::part_matrix(&map.matrix, SHADOW_SIZE, [x, y, width, height])
                }
                None => map.matrix,
            };
            pass.set_pipeline(shadow_pipeline);
            pass.set_vertex_buffer(0, self.mesh.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (vertices, instances) in shadow_draws {
                pass.draw(vertices.clone(), instances.clone());
            }
            mark(&mut pass, "shadow: blocks");
            self.models.cast(&mut pass, &reach);
            mark(&mut pass, "shadow: models");
            self.terrain.cast(&mut pass, &reach);
            mark(&mut pass, "shadow: terrain");
        }
    }

    /// Draws the shadow maps of the lights in the world, those whose shadows have
    /// changed.
    pub(super) fn draw_light_shadows(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        maps: &[local_lights::Map],
        instances: &[f32],
        shadow_draws: &ShadowDraws,
        timed: &mut Timed<'_, '_>,
        mark: &mut Mark<'_>,
    ) {
        let Some((shadow_pipeline, _)) = self.shadow.get() else {
            return;
        };
        for map in maps {
            let (blocks, blocks_key) =
                local_lights::casters(instances, INSTANCE_FLOATS, shadow_draws, map);
            let models = self.models.cast_key(map.middle, map.range);
            let key = keys::key([blocks_key, models, self.terrain.ground_key()]);
            if !self.local_lights.changed(map.layer, key) {
                continue;
            }
            let held = &self.local_lights.layers[map.layer];
            held.send(&self.queue, &map.matrix);
            let mut pass = held.pass(encoder, "light shadow map", false, timed(false));
            mark(&mut pass, "between passes");
            pass.set_bind_group(0, &held.group, &[]);
            pass.set_pipeline(shadow_pipeline);
            pass.set_vertex_buffer(0, self.mesh.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            for (vertices, instances) in blocks {
                pass.draw(vertices, instances);
            }
            self.models.cast(&mut pass, &map.matrix);
            self.terrain.cast(&mut pass, &map.matrix);
            mark(&mut pass, "light shadows");
        }
    }
}
