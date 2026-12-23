//! How long the device takes over a whole frame, measured without waiting for it: the
//! device's own counter as a frame's first pass begins and as its last one ends, read
//! some frames later, once the device has done them.
//!
//! What picks a [quality](crate::frame::quality) by how fast frames are drawn needs this: the
//! time between frames says nothing of the room left, since each waits for the display.
//! Unlike [`Stamps`](crate::frame::stamps::Stamps), which measure each part of a frame, it
//! needs only stamps at the ends of passes, which a browser offers too.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// The device's features this needs.
pub(crate) const FEATURES: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY;

/// How many frames may be on their way at once; one more is not measured.
const SLOTS: usize = 4;

/// Longer than any frame takes: a reading past it is a counter that started again.
const LONGEST: f64 = 5.0;

const FREE: u8 = 0;
/// Handed to the device, whose stamps are on their way.
const SENT: u8 = 1;
const COME: u8 = 2;
const FAILED: u8 = 3;

struct Slot {
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
}

pub(crate) struct FrameTimer {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    slots: Vec<Slot>,
    /// The next slot to use, and the next to be read: frames finish in order.
    next: usize,
    oldest: usize,
    /// Seconds a tick of the device's counter lasts.
    tick: f64,
    /// What the last frame measured took, in seconds.
    last: Option<f64>,
}

impl FrameTimer {
    /// A timer on `device`, if it has the feature.
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<FrameTimer> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame timer"),
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(FrameTimer {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("frame timer"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            slots: (0..SLOTS)
                .map(|_| Slot {
                    read: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
                    state: Arc::new(AtomicU8::new(FREE)),
                })
                .collect(),
            next: 0,
            oldest: 0,
            tick: f64::from(queue.get_timestamp_period()) / 1e9,
            last: None,
        })
    }

    /// Whether a frame can be measured now.
    pub fn free(&self) -> bool {
        self.slots[self.next].state.load(Ordering::Acquire) == FREE
    }

    /// What a pass writes that is the frame's first, its last, or both.
    pub fn writes(&self, first: bool, last: bool) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        (first || last).then(|| wgpu::RenderPassTimestampWrites {
            query_set: &self.set,
            beginning_of_pass_write_index: first.then_some(0),
            end_of_pass_write_index: last.then_some(1),
        })
    }

    /// Has the device put the frame's stamps where they can be read: the last thing its
    /// `encoder` does.
    pub fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(&self.set, 0..2, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.slots[self.next].read, 0, 16);
    }

    /// Asks for the stamps of the frame just handed to the device.
    pub fn sent(&mut self) {
        let slot = &self.slots[self.next];
        slot.state.store(SENT, Ordering::Release);
        let state = Arc::clone(&slot.state);
        slot.read
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let now = if result.is_ok() { COME } else { FAILED };
                state.store(now, Ordering::Release);
            });
        self.next = (self.next + 1) % SLOTS;
    }

    /// How long the device took over the last frame it has told of, in seconds; `None`
    /// until it has told of one. Does not wait.
    pub fn last(&mut self, device: &wgpu::Device) -> Option<f64> {
        let _ = device.poll(wgpu::PollType::Poll);
        loop {
            let slot = &self.slots[self.oldest];
            match slot.state.load(Ordering::Acquire) {
                COME => {
                    if let Ok(data) = slot.read.slice(..).get_mapped_range() {
                        let at = |i: usize| {
                            data.get(i..i + 8)
                                .and_then(|b| b.try_into().ok())
                                .map_or(0, u64::from_le_bytes)
                        };
                        let took = at(8).saturating_sub(at(0)) as f64 * self.tick;
                        if took > 0.0 && took < LONGEST {
                            self.last = Some(took);
                        }
                    }
                    slot.read.unmap();
                }
                FAILED => {}
                _ => return self.last,
            }
            slot.state.store(FREE, Ordering::Release);
            self.oldest = (self.oldest + 1) % SLOTS;
        }
    }
}
