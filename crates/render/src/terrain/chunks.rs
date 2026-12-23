//! Chunks' triangles on the device, and the buffers they are put in.

use std::rc::Rc;

use crate::device::make::vertex_buffer;
use crate::math::Sides;
use crate::terrain::vertices::{vertices_into, TERRAIN_VERTEX_BYTES};
use crate::terrain::{TerrainChunk, TerrainTriangles};

/// The smallest buffer a chunk's triangles are put in, in bytes. A buffer is made a
/// power of two in size, so a chunk that grows a little after an edit still fits.
const SMALLEST_BUFFER: u64 = 4096;

/// How many buffers of chunks taken out are kept to use again.
const SPARE_BUFFERS: usize = 64;

/// Triangles on the device, and the box that holds them.
pub(super) struct Part {
    pub(super) buffer: wgpu::Buffer,
    corners: u32,
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
}

impl Part {
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, sides: &Sides) {
        if sides.hold(self.low, self.high) {
            let bytes = u64::from(self.corners) * TERRAIN_VERTEX_BYTES as u64;
            pass.set_vertex_buffer(0, self.buffer.slice(..bytes));
            pass.draw(0..self.corners, 0..1);
        }
    }
}

/// One chunk on the device: the chunk it was made from, its ground and its water.
pub(super) struct Slot {
    pub(super) from: Rc<TerrainChunk>,
    pub(super) ground: Option<Part>,
    pub(super) water: Option<Part>,
}

/// Buffers for chunks' triangles, used again as chunks change.
#[derive(Default)]
pub(super) struct Buffers {
    spare: Vec<wgpu::Buffer>,
    /// The corners of the chunk being uploaded, as the device takes them.
    bytes: Vec<u8>,
}

impl Buffers {
    /// Puts triangles on the device, in `old`'s buffer if they fit it well, else in a
    /// spare one or a new one. `None` for no triangles.
    pub(super) fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        triangles: &TerrainTriangles,
        at: [i32; 3],
        level: u8,
        old: Option<Part>,
    ) -> Option<Part> {
        let old = old.map(|part| part.buffer);
        let Some((low, high)) = triangles.bounds() else {
            self.retire(old);
            return None;
        };
        vertices_into(triangles, at, level, &mut self.bytes);
        let size = self.bytes.len() as u64;
        // A buffer fits if it holds the triangles and is no more than four times the
        // size they would get now.
        let wanted = size.next_power_of_two().max(SMALLEST_BUFFER);
        let fits = |buffer: &wgpu::Buffer| buffer.size() >= size && buffer.size() <= 4 * wanted;
        let buffer = match old {
            Some(buffer) if fits(&buffer) => buffer,
            other => {
                self.retire(other);
                let best = self
                    .spare
                    .iter()
                    .enumerate()
                    .filter(|(_, buffer)| fits(buffer))
                    .min_by_key(|(_, buffer)| buffer.size())
                    .map(|(i, _)| i);
                match best {
                    Some(i) => self.spare.swap_remove(i),
                    None => vertex_buffer(device, "terrain chunk", wanted),
                }
            }
        };
        queue.write_buffer(&buffer, 0, &self.bytes);
        Some(Part {
            buffer,
            corners: (size / TERRAIN_VERTEX_BYTES as u64) as u32,
            low,
            high,
        })
    }

    /// Keeps a buffer no longer used, for another chunk, while there is room.
    pub(super) fn retire(&mut self, buffer: Option<wgpu::Buffer>) {
        if let Some(buffer) = buffer {
            if self.spare.len() < SPARE_BUFFERS {
                self.spare.push(buffer);
            }
        }
    }
}
