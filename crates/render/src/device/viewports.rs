//! The pictures within the picture: each viewport's world drawn into a texture of its
//! own, which the interface then shows.

use std::collections::HashMap;
use std::rc::Rc;

use crate::device::images::{sky_names, BoundSky};
use crate::device::make::{bytes, texture_of};
use crate::device::targets::{is_srgb, DEPTH_FORMAT, SAMPLES};
use crate::device::wgpu_renderer::WgpuRenderer;
use crate::frame::globals::globals;
use crate::frame::plan;
use crate::lighting::light::Lit;
use crate::lighting::shadow::{self, CASCADES};
use crate::lighting::shadow_maps::SHADOW_SIZE;
use crate::{math, Frame, Lighting, PlainLight, Viewport};

/// The most pixels a viewport's picture has along a side. A larger one is drawn at this
/// size and shown stretched.
const LARGEST: u32 = 2048;

/// The viewports on the device.
#[derive(Default)]
pub(super) struct Viewports {
    held: HashMap<Rc<str>, HeldView>,
    /// What they are drawn into before they are brought down to one sample a pixel: their
    /// size, colour and depth.
    targets: Option<([u32; 2], wgpu::TextureView, wgpu::TextureView)>,
    /// The sky one of them last mirrored, kept apart from the world's.
    sky: Option<BoundSky>,
}

struct HeldView {
    size: [u32; 2],
    picture: wgpu::TextureView,
    /// What is drawn there, if it was drawn whole, and how much the renderer had been
    /// given by then.
    drawn: Option<(Rc<Frame>, u64)>,
}

impl Viewports {
    pub(super) fn forget_sky(&mut self) {
        self.sky = None;
    }

    /// The picture of the viewport of this name.
    pub(super) fn picture(&self, name: &str) -> Option<&wgpu::TextureView> {
        self.held.get(name).map(|held| &held.picture)
    }
}

/// The size a picture asked for at `size` is drawn at: its own shape, no side longer than
/// `most`.
fn fitted(size: [u32; 2], most: u32) -> [u32; 2] {
    let size = size.map(|side| side.max(1));
    let longest = size[0].max(size[1]);
    if longest <= most {
        return size;
    }
    let by = f64::from(most) / f64::from(longest);
    size.map(|side| ((f64::from(side) * by).round() as u32).clamp(1, most))
}

impl WgpuRenderer {
    /// Draws the viewports that are not as last drawn, lets go of those not asked for, and
    /// says whether each is drawn as it is meant to be. It is done with the renderer's
    /// buffers when it returns.
    pub(super) fn draw_viewports(&mut self, asked: &[Viewport]) -> bool {
        if asked.is_empty() && self.viewports.held.is_empty() {
            return true;
        }
        let gone: Vec<Rc<str>> = self
            .viewports
            .held
            .keys()
            .filter(|name| !asked.iter().any(|view| view.name == **name))
            .cloned()
            .collect();
        for name in gone {
            self.viewports.held.remove(&name);
            self.gui.image_changed(&name);
        }
        let most = LARGEST.min(self.device.limits().max_texture_dimension_2d);
        let mut whole = true;
        for view in asked {
            let size = fitted(view.size, most);
            let held = self.viewports.held.get(&view.name);
            let as_drawn = held.filter(|held| held.size == size).is_some_and(|held| {
                held.drawn.as_ref().is_some_and(|(frame, given)| {
                    *given == self.given
                        && (Rc::ptr_eq(frame, &view.frame) || **frame == *view.frame)
                })
            });
            if as_drawn {
                continue;
            }
            if held.is_none_or(|held| held.size != size) {
                let usage =
                    wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
                let format = self.config.format;
                let picture = texture_of(&self.device, "viewport", size, format, usage)
                    .create_view(&Default::default());
                let held = HeldView {
                    size,
                    picture,
                    drawn: None,
                };
                self.viewports.held.insert(Rc::clone(&view.name), held);
                self.gui.image_changed(&view.name);
            }
            // The world's sky stays bound for the picture after.
            let world_sky = std::mem::replace(&mut self.sky_group, self.viewports.sky.take());
            let done = self.draw_viewport(view, size);
            self.viewports.sky = std::mem::replace(&mut self.sky_group, world_sky);
            whole &= done;
            if let Some(held) = self.viewports.held.get_mut(&view.name) {
                held.drawn = done.then(|| (Rc::clone(&view.frame), self.given));
            }
            self.gui.pixels_changed(&view.name);
        }
        whole
    }

    fn draw_viewport(&mut self, view: &Viewport, size: [u32; 2]) -> bool {
        let frame = &*view.frame;
        let aspect = size[0] as f32 / size[1] as f32;
        let to_clip = math::view_projection(&frame.camera, aspect);
        let eye = frame.camera.transform.position;
        self.models
            .plan(&self.device, &self.queue, &frame.blocks, eye, &[]);
        let planned = plan::plan(frame, &|name| self.images.contains_key(name), &|block| {
            self.models.stand(block)
        });
        self.send_instances(&planned.instances);

        let lit = Lit::new(&Lighting {
            plain: Some(frame.lighting.plain.unwrap_or(PlainLight::NONE)),
            sky: frame.lighting.sky.clone(),
            ..Lighting::default()
        });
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
        debug_assert_eq!(maps.len(), CASCADES);
        let told = globals(
            frame,
            &self.detail,
            &lit,
            &maps,
            None,
            &has,
            &sky_light,
            aspect,
            false,
            is_srgb(self.config.format),
        );
        self.queue.write_buffer(&self.globals, 0, &bytes(&told));
        self.local_lights.send(
            &self.queue,
            None,
            &frame.camera,
            aspect,
            size.map(|side| side as f32),
            &self.detail,
            false,
        );

        if self
            .viewports
            .targets
            .as_ref()
            .is_none_or(|(held, ..)| *held != size)
        {
            let make = |label, format| {
                self.device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: size[0],
                            height: size[1],
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: SAMPLES,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    })
                    .create_view(&Default::default())
            };
            let color = make("viewport colour", self.config.format);
            let depth = make("viewport depth", DEPTH_FORMAT);
            self.viewports.targets = Some((size, color, depth));
        }
        let (Some((_, color, depth)), Some(held)) =
            (&self.viewports.targets, self.viewports.held.get(&view.name))
        else {
            return false;
        };

        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("viewport"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: Some(&held.picture),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.globals_group, &[]);
        pass.set_bind_group(1, &self.white.group, &[]);
        if let Some((_, sky, ..)) = &self.sky_group {
            pass.set_bind_group(2, sky, &[]);
        }
        let mut solid = planned.draws;
        let clear = solid.split_off(planned.clear_from.min(solid.len()));
        let mut whole = self.draw_blocks(&mut pass, solid);
        whole &= self.models.draw_solid(&mut pass, &to_clip);
        pass.set_bind_group(1, &self.white.group, &[]);
        whole &= self.draw_blocks(&mut pass, clear);
        drop(pass);
        self.queue.submit([encoder.finish()]);
        // A mesh still on its way is given later, which draws this again.
        whole
    }
}

#[cfg(test)]
mod tests {
    use super::fitted;

    #[test]
    fn a_large_viewport_keeps_its_shape() {
        assert_eq!(fitted([300, 200], 2048), [300, 200]);
        assert_eq!(fitted([4096, 1024], 2048), [2048, 512]);
        assert_eq!(fitted([0, 9000], 2048), [1, 2048]);
    }
}
