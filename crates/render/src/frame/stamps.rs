//! What each part of a frame costs the device, for a host that measures: stamps of
//! the device's own counter written between the parts of a frame, read back once the
//! device has done it.
//!
//! Only made on a device asked for with [`Graphics::request_timed`](crate::Graphics),
//! which has the features where the adapter offers them; a frame without them, as
//! every normal run's, writes none and costs nothing more. The renderer keeps no clock
//! of its own: the counter is the device's, and only differences of it are told.

/// The most stamps a frame writes; those past it are left out.
const MOST: u32 = 96;

/// The device's features stamps need: stamps written inside a pass, between draws.
pub(crate) const FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES);

pub(crate) struct Stamps {
    set: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    /// What the time up to each stamp written this frame was spent on.
    labels: Vec<&'static str>,
    /// Nanoseconds a tick of the device's counter lasts.
    period: f32,
    /// Whether the read buffer holds a frame's stamps not yet read.
    pending: Option<Vec<&'static str>>,
}

impl Stamps {
    /// Stamps for `device`, if it has the features they need.
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Stamps> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let size = u64::from(MOST) * 8;
        Some(Stamps {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("stamps"),
                ty: wgpu::QueryType::Timestamp,
                count: MOST,
            }),
            resolved: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("stamps"),
                size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("stamps read"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            labels: Vec::new(),
            period: queue.get_timestamp_period(),
            pending: None,
        })
    }

    /// Starts a frame's stamps.
    pub(crate) fn begin(&mut self) {
        self.labels.clear();
    }

    /// Writes a stamp: the time since the last was spent on `label`. The first of a
    /// frame only starts it.
    pub(crate) fn mark(&mut self, pass: &mut wgpu::RenderPass<'_>, label: &'static str) {
        if self.pending.is_some() || self.labels.len() as u32 >= MOST {
            return;
        }
        pass.write_timestamp(&self.set, self.labels.len() as u32);
        self.labels.push(label);
    }

    /// Ends a frame's stamps: has the device copy them where they can be read.
    pub(crate) fn end(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if self.pending.is_some() || self.labels.len() < 2 {
            return;
        }
        let count = self.labels.len() as u32;
        encoder.resolve_query_set(&self.set, 0..count, &self.resolved, 0);
        encoder.copy_buffer_to_buffer(&self.resolved, 0, &self.read, 0, u64::from(count) * 8);
        self.pending = Some(std::mem::take(&mut self.labels));
    }

    /// The last frame's parts and what each cost in milliseconds, those of the same
    /// name summed, in the order first written; waits for the device. Nothing if no
    /// frame wrote stamps since the last read.
    pub(crate) fn read(&mut self, device: &wgpu::Device) -> Vec<(&'static str, f64)> {
        let Some(labels) = self.pending.take() else {
            return Vec::new();
        };
        let bytes = labels.len() as u64 * 8;
        self.read
            .slice(..bytes)
            .map_async(wgpu::MapMode::Read, |_| {});
        if device.poll(wgpu::PollType::wait_indefinitely()).is_err() {
            return Vec::new();
        }
        let ticks: Vec<u64> = match self.read.slice(..bytes).get_mapped_range() {
            Ok(data) => data
                .chunks_exact(8)
                .map(|b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
                .collect(),
            Err(_) => return Vec::new(),
        };
        self.read.unmap();
        let mut out: Vec<(&'static str, f64)> = Vec::new();
        for (i, label) in labels.iter().enumerate().skip(1) {
            let ms = ticks[i].saturating_sub(ticks[i - 1]) as f64 * f64::from(self.period) / 1e6;
            match out.iter_mut().find(|(name, _)| name == label) {
                Some((_, sum)) => *sum += ms,
                None => out.push((label, ms)),
            }
        }
        out
    }
}
