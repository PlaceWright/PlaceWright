//! A chunk's blades of grass on the device.

use wgpu::util::DeviceExt;

use crate::terrain::grass::{blades, Cell, Sown, BLADE_BYTES, BLADE_STUDS};
use crate::terrain::TerrainTriangles;

/// One chunk's blades of grass on the device, in cells, each ranked, and the box
/// round them.
pub(super) struct Blades {
    pub(super) buffer: wgpu::Buffer,
    /// What was sown, without its bytes, which are on the device.
    pub(super) sown: Sown,
    pub(super) low: [f32; 3],
    pub(super) high: [f32; 3],
}

/// How many corners a blade of grass is drawn with, as a strip: two at each of three
/// heights and its tip.
pub(super) const BLADE_CORNERS: u32 = 7;

/// The box round the blades of a cell: round their roots, as high as the tallest and
/// as wide as the most a blade leans.
pub(super) fn blade_box(cell: &Cell) -> ([f32; 3], [f32; 3]) {
    (
        cell.low.map(|v| v - BLADE_STUDS),
        cell.high.map(|v| v + BLADE_STUDS),
    )
}

/// A chunk's blades of grass on the device, those of rank below `kept`, or `None` for
/// a chunk with none. The box round them reaches as high as the tallest blade.
pub(super) fn plant(device: &wgpu::Device, ground: &TerrainTriangles, kept: u16) -> Option<Blades> {
    let mut sown = blades(ground, kept);
    if sown.count() == 0 {
        return None;
    }
    let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
    for cell in &sown.cells {
        let (l, h) = blade_box(cell);
        for a in 0..3 {
            low[a] = low[a].min(l[a]);
            high[a] = high[a].max(h[a]);
        }
    }
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("grass"),
        contents: &sown.bytes,
        usage: wgpu::BufferUsages::VERTEX,
    });
    debug_assert_eq!(sown.bytes.len() % BLADE_BYTES, 0);
    sown.bytes = Vec::new();
    Some(Blades {
        buffer,
        sown,
        low,
        high,
    })
}
