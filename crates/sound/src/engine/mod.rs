//! What makes a [`Mix`] into samples: every output renders with one of these, on its own
//! thread, so that a game sounds the same through each.
//!
//! It works in stretches of [`BLOCK`] frames. In each, every node is worked out after
//! the ones it hears.

mod delay;
mod effects;
mod fft;
mod filter;
mod meter;
mod pitch;
mod reverb;
mod stream;
mod voice;

use std::collections::HashMap;
use std::sync::Arc;

pub use filter::gain_at;

use effects::Unit;
use filter::OnePole;
use meter::Meter;
use stream::{Stream, BLOCK};
use voice::Playing;

use crate::layout::{placed, Layout, Speaker};
use crate::mix::{Input, Kind, Link, Mix, Node, NodeId, Place};
use crate::Clip;

/// How long it takes for what a sudden change leaves to be gone, in seconds.
const SETTLES: f32 = 0.003;

/// What an engine says of what it plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// The seconds it has played.
    pub time: f64,
    /// How loud each voice is, whatever its volume: the root of the mean of the squares.
    pub loudness: Vec<(NodeId, f32)>,
    /// What each analyzer measures.
    pub levels: Vec<Level>,
}

/// What one analyzer measures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Level {
    pub id: NodeId,
    pub peak: f32,
    pub rms: f32,
    /// How loud each stretch of frequencies is, from 0 to half the rate. Empty unless
    /// asked for.
    pub spectrum: Vec<f32>,
}

/// What a node keeps from one stretch to the next.
enum Work {
    Voice(Playing, Meter),
    Gain(f32),
    Effect(Box<Unit>),
    Meter(Meter),
    Nothing,
}

struct Slot {
    node: Node,
    work: Work,
    out: Stream,
    /// The links into it.
    into: Vec<Wire>,
}

/// One link at work.
struct Wire {
    link: Link,
    /// The slot it comes from, which is before the one it is of.
    from: usize,
    /// How loud each speaker was at the end of the last stretch, for one with a place.
    gains: Option<[f32; 8]>,
    muffle: OnePole,
}

/// Renders a mix.
pub struct Engine {
    rate: f32,
    /// How many channels a frame it fills has.
    channels: usize,
    layout: Layout,
    clips: HashMap<String, Arc<Clip>>,
    /// The nodes, each after those it hears.
    slots: Vec<Slot>,
    /// How many frames it has made.
    made: u64,
    /// The last stretch it made, and how many of its frames are taken.
    ready: Stream,
    taken: usize,
    /// Set when something was cut short, so that the step it leaves is smoothed.
    cut: bool,
    last: [f32; 12],
    settling: [f32; 12],
}

/// Changes how loud a stream is, evenly from one volume to another.
fn ramp(out: &mut Stream, from: f32, to: f32) {
    if out.is_silent() || (from == 1.0 && to == 1.0) {
        return;
    }
    let step = (to - from) / BLOCK as f32;
    for channel in out.channels_mut() {
        for (i, x) in channel.iter_mut().enumerate() {
            *x *= from + step * (i + 1) as f32;
        }
    }
}

/// The order to work nodes out in, each after those it hears. Those that hear
/// themselves by some way round are left out.
fn ordered(mix: &Mix) -> Vec<usize> {
    let index: HashMap<NodeId, usize> = mix
        .nodes
        .iter()
        .enumerate()
        .map(|(at, node)| (node.id, at))
        .collect();
    let mut waits = vec![0; mix.nodes.len()];
    let mut heard_by = vec![Vec::new(); mix.nodes.len()];
    for link in &mix.links {
        if let (Some(&from), Some(&to)) = (index.get(&link.from), index.get(&link.to)) {
            waits[to] += 1;
            heard_by[from].push(to);
        }
    }
    let mut order: Vec<usize> = (0..waits.len()).filter(|&at| waits[at] == 0).collect();
    let mut next = 0;
    while let Some(&at) = order.get(next) {
        next += 1;
        for &to in &heard_by[at] {
            waits[to] -= 1;
            if waits[to] == 0 {
                order.push(to);
            }
        }
    }
    order
}

impl Slot {
    fn new(node: Node, rate: f32) -> Slot {
        let work = match &node.kind {
            Kind::Voice(_) => Work::Voice(Playing::default(), Meter::new(None)),
            Kind::Sum { gain } => Work::Gain(*gain),
            Kind::Effect { effect, .. } => Work::Effect(Box::new(Unit::new(*effect, rate))),
            Kind::Analyzer { window, spectrum } => {
                Work::Meter(Meter::new(spectrum.then_some(*window)))
            }
            Kind::Splitter { .. } | Kind::Mixer { .. } | Kind::Output => Work::Nothing,
        };
        Slot {
            node,
            work,
            out: Stream::default(),
            into: Vec::new(),
        }
    }

    /// Takes what a node is now, keeping what it was doing.
    fn becomes(&mut self, node: &Node, rate: f32) {
        if self.node == *node {
            return;
        }
        match (&mut self.work, &node.kind) {
            (Work::Voice(..), Kind::Voice(_)) | (Work::Gain(_), Kind::Sum { .. }) => {}
            (Work::Effect(unit), Kind::Effect { effect, .. }) => unit.set(*effect),
            (Work::Meter(meter), Kind::Analyzer { window, spectrum })
                if meter.is_of(spectrum.then_some(*window)) => {}
            (Work::Nothing, Kind::Splitter { .. } | Kind::Mixer { .. } | Kind::Output) => {}
            _ => *self = Slot::new(node.clone(), rate),
        }
        self.node = node.clone();
    }
}

impl Wire {
    /// Adds what it carries to `bus`, from the stream it comes from.
    fn carry(&mut self, from: &Stream, bus: &mut Stream, whole: Option<Layout>, rate: f32) {
        let link = &self.link;
        let one;
        let from = match link.channel {
            None => from,
            Some(speaker) => {
                let Some(channel) = from.channel(speaker) else {
                    return;
                };
                let mut stream = Stream::default();
                stream.silence(Layout::Mono);
                stream.channels_mut()[0] = *channel;
                one = stream;
                &one
            }
        };
        if from.is_silent() {
            // It starts where it is to be, not from where it was when last heard.
            self.gains = None;
            return;
        }
        if let Input::Channel(speaker) = link.input {
            if whole.is_some_and(|layout| layout.index(speaker).is_some()) {
                bus.add_channel(speaker, &mono(from));
            }
            return;
        }
        let Some(Place {
            gain,
            direction,
            spread,
            muffled,
        }) = link.place
        else {
            if whole.is_none() {
                bus.widen(from.layout);
            }
            bus.add(from);
            return;
        };
        let to = placed(direction, spread).map(|by| by * gain);
        let was = self.gains.replace(to).unwrap_or(to);
        if to.iter().chain(&was).all(|gain| *gain < 1e-6) {
            return;
        }
        let mut heard = mono(from);
        if let Some(frequency) = muffled {
            let keeps = OnePole::keeps(rate, frequency);
            for x in &mut heard {
                *x = self.muffle.run(keeps, *x);
            }
        }
        if whole.is_none() {
            bus.widen(Layout::Surround71);
        }
        for (i, speaker) in Layout::Surround71.speakers().iter().enumerate() {
            let step = (to[i] - was[i]) / BLOCK as f32;
            if was[i] == 0.0 && to[i] == 0.0 {
                continue;
            }
            let mut channel = heard;
            for (at, x) in channel.iter_mut().enumerate() {
                *x *= was[i] + step * (at + 1) as f32;
            }
            bus.add_channel(*speaker, &channel);
        }
    }
}

/// A stream in one channel.
fn mono(from: &Stream) -> stream::Channel {
    if let (Layout::Mono, [only]) = (from.layout, from.channels()) {
        return *only;
    }
    let mut into = Stream::default();
    into.silence(Layout::Mono);
    into.add(from);
    into.channels_mut()[0]
}

impl Engine {
    /// One that fills frames of `channels` channels, `rate` of them a second.
    pub fn new(rate: u32, channels: u16) -> Engine {
        Engine {
            rate: rate.max(1) as f32,
            channels: usize::from(channels.max(1)),
            layout: Layout::of_channels(channels),
            clips: HashMap::new(),
            slots: Vec::new(),
            made: 0,
            ready: Stream::default(),
            taken: BLOCK,
            cut: false,
            last: [0.0; 12],
            settling: [0.0; 12],
        }
    }

    /// Hands it the clip `content` names. A voice of it that waited starts.
    pub fn clip(&mut self, content: String, clip: Arc<Clip>) {
        self.clips.insert(content, clip);
    }

    /// Plays `mix` from now on. A node that was in the last goes on from where it was.
    pub fn apply(&mut self, mix: &Mix) {
        let mut old: HashMap<NodeId, Slot> = std::mem::take(&mut self.slots)
            .into_iter()
            .map(|slot| (slot.node.id, slot))
            .collect();
        let mut wires: HashMap<(NodeId, Option<Speaker>, NodeId, Input), Vec<Wire>> =
            HashMap::new();
        for slot in old.values_mut() {
            for wire in slot.into.drain(..) {
                let link = &wire.link;
                let key = (link.from, link.channel, link.to, link.input);
                wires.entry(key).or_default().push(wire);
            }
        }
        let mut places = HashMap::new();
        let mut fresh = Vec::new();
        for at in ordered(mix) {
            let node = &mix.nodes[at];
            places.insert(node.id, self.slots.len());
            let slot = match old.remove(&node.id) {
                Some(mut slot) => {
                    if let (Work::Voice(playing, _), Kind::Voice(voice)) = (&slot.work, &node.kind)
                    {
                        self.cut |= playing.jumps(voice);
                    }
                    slot.becomes(node, self.rate);
                    slot
                }
                None => {
                    fresh.push(node.id);
                    Slot::new(node.clone(), self.rate)
                }
            };
            self.slots.push(slot);
        }
        for link in &mix.links {
            let (Some(&from), Some(&to)) = (places.get(&link.from), places.get(&link.to)) else {
                continue;
            };
            let key = (link.from, link.channel, link.to, link.input);
            let wire = match wires.get_mut(&key).and_then(Vec::pop) {
                Some(wire) => Wire {
                    link: link.clone(),
                    from,
                    ..wire
                },
                None => {
                    self.cut |= !fresh.contains(&link.from) && !self.slots[from].out.is_silent();
                    Wire {
                        link: link.clone(),
                        from,
                        gains: None,
                        muffle: OnePole::default(),
                    }
                }
            };
            self.slots[to].into.push(wire);
        }
        self.cut |= !old.is_empty() || wires.values().any(|left| !left.is_empty());
    }

    /// The seconds it has made.
    pub fn time(&self) -> f64 {
        self.made as f64 / f64::from(self.rate)
    }

    /// Makes the next stretch.
    fn make(&mut self) {
        let clock = (self.time(), f64::from(self.rate));
        self.ready.silence(self.layout);
        let mut sides = Stream::default();
        for at in 0..self.slots.len() {
            let (before, rest) = self.slots.split_at_mut(at);
            let slot = &mut rest[0];
            let whole = match slot.node.kind {
                Kind::Splitter { layout } | Kind::Mixer { layout } => Some(layout),
                _ => None,
            };
            slot.out.silence(whole.unwrap_or(Layout::Mono));
            sides.silence(Layout::Mono);
            let mut sided = false;
            for wire in &mut slot.into {
                let from = &before[wire.from].out;
                if wire.link.input == Input::Sidechain {
                    sided = true;
                    wire.carry(from, &mut sides, None, self.rate);
                } else {
                    wire.carry(from, &mut slot.out, whole, self.rate);
                }
            }
            let out = &mut slot.out;
            match (&slot.node.kind, &mut slot.work) {
                (Kind::Voice(voice), Work::Voice(playing, meter)) => {
                    let clip = self.clips.get(&voice.content).map(Arc::as_ref);
                    let power = playing.run(voice, clip, clock, out);
                    meter.note(0.0, power);
                }
                (Kind::Sum { gain }, Work::Gain(was)) => {
                    ramp(out, std::mem::replace(was, *gain), *gain);
                }
                (Kind::Effect { bypass: false, .. }, Work::Effect(unit)) => {
                    unit.run(out, sided.then_some(&sides));
                }
                (Kind::Analyzer { .. }, Work::Meter(meter)) => meter.hear(out),
                (Kind::Output, _) => self.ready.add(out),
                _ => {}
            }
        }
        self.settle();
        self.made += BLOCK as u64;
        self.taken = 0;
    }

    /// Smooths the step that something cut short leaves, and keeps the whole within what
    /// a device plays.
    fn settle(&mut self) {
        let settling = self.settling.iter().any(|by| *by != 0.0);
        if self.ready.is_silent() && !self.cut && !settling {
            self.last = [0.0; 12];
            return;
        }
        let keeps = (-1.0 / (SETTLES * self.rate)).exp();
        for (i, channel) in self.ready.channels_mut().iter_mut().enumerate() {
            if self.cut {
                self.settling[i] = self.last[i] - channel[0];
            }
            let by = &mut self.settling[i];
            for x in channel.iter_mut() {
                *x = (*x + *by).clamp(-1.0, 1.0);
                *by *= keeps;
            }
            if by.abs() < 1e-5 {
                *by = 0.0;
            }
            self.last[i] = channel[BLOCK - 1];
        }
        self.cut = false;
    }

    /// Fills `out`, whose frames are interleaved, with what comes next.
    pub fn fill(&mut self, out: &mut [f32]) {
        for frame in out.chunks_mut(self.channels) {
            if self.taken == BLOCK {
                self.make();
            }
            frame.fill(0.0);
            for (x, channel) in frame.iter_mut().zip(self.ready.channels()) {
                *x = channel[self.taken];
            }
            self.taken += 1;
        }
    }

    /// What it measures now.
    pub fn reading(&self) -> Reading {
        let mut reading = Reading {
            time: self.time(),
            ..Reading::default()
        };
        for slot in &self.slots {
            match &slot.work {
                Work::Voice(_, meter) => {
                    reading.loudness.push((slot.node.id, meter.level().1));
                }
                Work::Meter(meter) => {
                    let (peak, rms) = meter.level();
                    reading.levels.push(Level {
                        id: slot.node.id,
                        peak,
                        rms,
                        spectrum: meter.spectrum(),
                    });
                }
                _ => {}
            }
        }
        reading
    }
}

#[cfg(test)]
mod tests;
