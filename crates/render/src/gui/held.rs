//! Layers and their groups on the device: what a frame's are made of there, and
//! keeping them from one frame to the next.

use std::collections::HashMap;
use std::rc::Rc;

use crate::device::make::{bind, buffer_of, bytes, texture_of, uniform_buffer, vertex_buffer};
use crate::gui::gui_painter::GuiPainter;
use crate::gui::gui_pipelines::GROUP_FORMAT;
use crate::gui::quads::{batches, encoded, lies, packed, Batch, Lies, Texture, QUAD_BYTES};
use crate::gui::view::{VIEW_FLOATS, VIEW_STRIDE};
use crate::gui::{GuiLayer, GuiShapes};

/// The sides of a group's texture are multiples of this, so one that grows a little
/// each frame seldom needs another.
const GROUP_STEP: u32 = 64;

/// A texture a group is drawn into, and it bound beside the glyphs.
pub(super) struct Canvas {
    pub(super) size: [u32; 2],
    pub(super) view: wgpu::TextureView,
    pub(super) group: wgpu::BindGroup,
}

/// A group on the device.
pub(super) struct HeldGroup {
    pub(super) canvas: Canvas,
    pub(super) lies: Lies,
    pub(super) batches: Vec<Batch>,
    /// The painter's state its texture was drawn in, if it has been.
    pub(super) drawn: Option<(u64, u64)>,
}

/// A layer on the device.
pub(super) struct HeldLayer {
    shapes: Rc<GuiShapes>,
    pub(super) quads: wgpu::Buffer,
    /// The gradients and the group that binds them, if it has any.
    pub(super) gradients: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    pub(super) batches: Vec<Batch>,
    pub(super) groups: Vec<HeldGroup>,
    /// The painter's state its batches were made in.
    made: u64,
}

impl GuiPainter {
    /// Makes the held layers those of the frame.
    pub(super) fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layers: &[GuiLayer],
        image: &dyn Fn(&str) -> Option<wgpu::TextureView>,
    ) {
        let as_held = self.layers.len() == layers.len()
            && self
                .layers
                .iter()
                .zip(layers)
                .all(|(held, layer)| Rc::ptr_eq(&held.shapes, &layer.shapes));
        if !as_held {
            // A held layer that is still wanted stays with its shapes; the buffers of
            // the others serve what is new.
            let mut held: HashMap<*const GuiShapes, Vec<HeldLayer>> = HashMap::new();
            for layer in self.layers.drain(..) {
                held.entry(Rc::as_ptr(&layer.shapes))
                    .or_default()
                    .push(layer);
            }
            let kept: Vec<Option<HeldLayer>> = layers
                .iter()
                .map(|layer| held.get_mut(&Rc::as_ptr(&layer.shapes))?.pop())
                .collect();
            let mut old: Vec<wgpu::Buffer> = Vec::new();
            for layer in held.into_values().flatten() {
                old.push(layer.quads);
                self.spare
                    .extend(layer.groups.into_iter().map(|group| group.canvas));
            }
            for (layer, kept) in layers.iter().zip(kept) {
                let layer =
                    kept.unwrap_or_else(|| self.upload(device, queue, &layer.shapes, &mut old));
                self.layers.push(layer);
            }
            // What a layer remade this frame did not take again is let go.
            self.spare.clear();
        }
        let state = self.state;
        for layer in &mut self.layers {
            if layer.made == state {
                continue;
            }
            layer.made = state;
            // Which images have come decides what is drawn.
            let shapes = &layer.shapes;
            let groups = shapes.groups.len();
            layer.batches = batches(shapes, shapes.main.clone(), groups, &|n| image(n).is_some());
            for (index, group) in layer.groups.iter_mut().enumerate() {
                let quads = shapes.groups[index].quads.clone();
                group.batches = batches(shapes, quads, index, &|name| image(name).is_some());
            }
        }
        for layer in &self.layers {
            let runs = layer.groups.iter().map(|group| &group.batches);
            for batch in runs.chain([&layer.batches]).flatten() {
                let Texture::Image(name) = &batch.texture else {
                    continue;
                };
                if !self.images.contains_key(name) {
                    if let Some(view) = image(name) {
                        let group = self.bind(device, &view);
                        self.images.insert(Rc::clone(name), group);
                    }
                }
            }
        }
    }

    /// Puts a layer's shapes on the device, in one of the `old` buffers if one is large
    /// enough.
    fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shapes: &Rc<GuiShapes>,
        old: &mut Vec<wgpu::Buffer>,
    ) -> HeldLayer {
        let most = device.limits().max_texture_dimension_2d;
        let groups: Vec<HeldGroup> = shapes
            .groups
            .iter()
            .map(|group| {
                let lies = lies(group.bounds, most);
                HeldGroup {
                    canvas: self.canvas(device, lies.size, most),
                    lies,
                    batches: Vec::new(),
                    drawn: None,
                }
            })
            .collect();
        let lie: Vec<([f32; 4], Lies)> = shapes
            .groups
            .iter()
            .zip(&groups)
            .map(|(group, held)| (group.bounds, held.lies))
            .collect();

        let mut told = Vec::with_capacity(shapes.quads.len() * QUAD_BYTES);
        for quad in &shapes.quads {
            told.extend_from_slice(&encoded(
                quad,
                &lie,
                shapes.gradients.len(),
                self.linear_views(),
            ));
        }
        let fits = old
            .iter()
            .position(|buffer| buffer.size() >= told.len() as u64);
        let quads = match fits {
            Some(index) => old.swap_remove(index),
            None => {
                let size = told.len().max(QUAD_BYTES).next_power_of_two();
                vertex_buffer(device, "gui quads", size as u64)
            }
        };
        if !told.is_empty() {
            queue.write_buffer(&quads, 0, &told);
        }

        let gradients = (!shapes.gradients.is_empty()).then(|| {
            let bytes = bytes(packed(&shapes.gradients).iter().flatten());
            let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
            let buffer = buffer_of(device, "gui gradients", bytes.len() as u64, usage);
            queue.write_buffer(&buffer, 0, &bytes);
            let group = bind_buffer(device, &self.gradient_layout, &buffer, None);
            (buffer, group)
        });
        HeldLayer {
            shapes: Rc::clone(shapes),
            quads,
            gradients,
            batches: Vec::new(),
            groups,
            // Its batches are made next.
            made: u64::MAX,
        }
    }

    /// A texture for a group of `size` texels: a spare one if one is that large and no
    /// larger than it would be made.
    fn canvas(&mut self, device: &wgpu::Device, size: [u32; 2], most: u32) -> Canvas {
        let size = size.map(|side| side.next_multiple_of(GROUP_STEP).min(most));
        if let Some(index) = self.spare.iter().position(|canvas| canvas.size == size) {
            return self.spare.swap_remove(index);
        }
        let view = texture_of(
            device,
            "gui group",
            size,
            GROUP_FORMAT,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let group = self.bind(device, &view);
        Canvas { size, view, group }
    }
}

/// A buffer bound at 0: `size` bytes of it at a time, or the whole.
pub(super) fn bind_buffer(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    size: Option<u64>,
) -> wgpu::BindGroup {
    let part = wgpu::BufferBinding {
        buffer,
        offset: 0,
        size: size.and_then(std::num::NonZeroU64::new),
    };
    bind(device, "gui", layout, [wgpu::BindingResource::Buffer(part)])
}

/// A buffer with room for `count` views, and it bound.
pub(super) fn view_buffer(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    count: usize,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = uniform_buffer(device, "gui views", count * VIEW_STRIDE);
    let group = bind_buffer(device, layout, &buffer, Some(VIEW_FLOATS as u64 * 4));
    (buffer, group)
}

/// The glyphs and one other texture, ready to bind.
pub(super) fn bind_textures(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    [glyphs, image]: [&wgpu::TextureView; 2],
    [smooth, nearest]: [&wgpu::Sampler; 2],
) -> wgpu::BindGroup {
    let resources = [
        wgpu::BindingResource::TextureView(glyphs),
        wgpu::BindingResource::TextureView(image),
        wgpu::BindingResource::Sampler(smooth),
        wgpu::BindingResource::Sampler(nearest),
    ];
    bind(device, "gui textures", layout, resources)
}
