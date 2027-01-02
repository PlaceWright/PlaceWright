//! The mix: everything that is to be heard, read from the tree each frame.
//!
//! A `Sound` is a voice, then its effects, then the way to its listener if it is heard
//! from a place, then its group with that one's effects, and so on up the groups. What is
//! left goes through the reverb of the place. The newer audio instances are what their
//! wires make of them, and between each emitter and each listener that hears it is the way
//! through the world.

use std::collections::{HashMap, HashSet};

use placewright_core::players::local_player;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};
use placewright_sound::mix::{Effect, Input, Kind, Link, Node, Place, Voice, Window};
use placewright_sound::{Layout, Level, Mix, NodeId, Speaker};

use super::obstacles::{Obstacles, Rays, Simulated};
use super::playing::{self, Record, Regions};
use super::{effects, is, service, space, wiring, SoundState, PLAYER, SOUND};
use crate::runtime::Shared;

const GROUP: &str = "SoundGroup";
/// The most groups one may be in another of.
const DEEP: usize = 32;
/// Quieter than this, what is sent through the world is not heard.
const FAINT: f32 = 1e-4;

/// What a node of the mix is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Of {
    Instance(InstanceId),
    /// A sound that plays without an instance, and what it goes through, from 1.
    Passing(u64, usize),
    /// The sum of every `Sound`, and of those the place's reverb is not on.
    Sounds,
    Dry,
    Ambient,
    /// The echo of what is round a listener; none is the listener of every `Sound`.
    Echo(Option<InstanceId>),
    Device,
}

/// The number each node goes by for as long as it is in the mix.
#[derive(Debug, Default)]
pub(crate) struct Numbers {
    given: HashMap<Of, u64>,
    last: u64,
}

impl Numbers {
    fn of(&mut self, of: Of) -> NodeId {
        NodeId(*self.given.entry(of).or_insert_with(|| {
            self.last += 1;
            self.last
        }))
    }
}

/// How loud the clip of a `Sound` is where it plays.
pub(super) fn loudness(state: &SoundState, id: InstanceId) -> Option<f32> {
    let node = NodeId(*state.numbers.borrow().given.get(&Of::Instance(id))?);
    let reading = state.reading.borrow();
    let found = reading.loudness.iter().find(|(own, _)| *own == node)?;
    Some(found.1)
}

/// Something an analyzer measures.
pub(super) fn level<T>(
    state: &SoundState,
    id: InstanceId,
    read: impl FnOnce(&Level) -> T,
) -> Option<T> {
    let node = NodeId(*state.numbers.borrow().given.get(&Of::Instance(id))?);
    let reading = state.reading.borrow();
    let found = reading.levels.iter().find(|level| level.id == node)?;
    Some(read(found))
}

/// A mix being made.
struct Making<'a> {
    shared: &'a Shared,
    model: &'a DataModel,
    numbers: &'a mut Numbers,
    obstacles: &'a mut Obstacles,
    /// What of the world's obstacles the place simulates, if it does.
    simulated: Option<Simulated>,
    /// The nodes that are in it.
    has: HashSet<NodeId>,
    mix: Mix,
    /// The compressors that go by another sound or group, with it.
    sides: Vec<(InstanceId, NodeId)>,
    /// The echo round each listener, and how loud it is.
    echoes: HashMap<Option<InstanceId>, (NodeId, f32)>,
}

impl<'a> Making<'a> {
    fn add(&mut self, of: Of, kind: Kind) -> NodeId {
        let id = self.numbers.of(of);
        if self.has.insert(id) {
            self.mix.nodes.push(Node { id, kind });
        }
        id
    }

    fn join(&mut self, from: NodeId, to: NodeId) {
        self.mix.links.push(Link::plain(from, to));
    }

    fn device(&mut self) -> NodeId {
        self.add(Of::Device, Kind::Output)
    }

    /// The sum of every `Sound`, which goes through the reverb of the place if it has one.
    fn sounds(&mut self, ambient: bool) -> NodeId {
        let of = if ambient { Of::Sounds } else { Of::Dry };
        let (id, fresh) = self.fresh(of, Kind::Sum { gain: 1.0 });
        if fresh {
            let device = self.device();
            match effects::ambient(self.model).filter(|_| ambient) {
                Some(effect) => {
                    let bypass = false;
                    let room = self.add(Of::Ambient, Kind::Effect { effect, bypass });
                    self.join(id, room);
                    self.join(room, device);
                }
                None => self.join(id, device),
            }
        }
        id
    }

    /// As [`add`](Self::add), and whether it was not there before.
    fn fresh(&mut self, of: Of, kind: Kind) -> (NodeId, bool) {
        let before = self.has.len();
        let id = self.add(of, kind);
        (id, self.has.len() > before)
    }

    /// Puts effects after a node, and gives the last.
    fn through(
        &mut self,
        mut from: NodeId,
        chain: Vec<(Of, Effect, Option<InstanceId>)>,
    ) -> NodeId {
        for (of, effect, side) in chain {
            let bypass = false;
            let node = self.add(of, Kind::Effect { effect, bypass });
            self.join(from, node);
            self.sides.extend(side.map(|side| (side, node)));
            from = node;
        }
        from
    }

    /// The effects in a `Sound` or a `SoundGroup`.
    fn effects_of(&self, id: InstanceId) -> Vec<(Of, Effect, Option<InstanceId>)> {
        let chain = effects::chain(self.model, id).into_iter();
        chain
            .map(|(id, effect)| {
                let side = self.model.read(id).instance("SideChain");
                (Of::Instance(id), effect, side)
            })
            .collect()
    }

    /// The node another sound or group is heard at, for a compressor that goes by it.
    fn heard_of(&mut self, id: InstanceId) -> Option<NodeId> {
        if is(self.model, id, GROUP) {
            self.group(id, 0)
        } else {
            let node = NodeId(*self.numbers.given.get(&Of::Instance(id))?);
            is(self.model, id, SOUND).then_some(node)
        }
    }

    /// The sum of a group, whose effects and whose own group come after it.
    fn group(&mut self, id: InstanceId, deep: usize) -> Option<NodeId> {
        if deep > DEEP || !is(self.model, id, GROUP) {
            return None;
        }
        let gain = self.model.read(id).number("Volume", 0.5).clamp(0.0, 10.0);
        let (node, fresh) = self.fresh(Of::Instance(id), Kind::Sum { gain });
        if fresh {
            let chain = self.effects_of(id);
            let last = self.through(node, chain);
            let parent = self.model.parent(id).ok().flatten();
            let next = parent.and_then(|parent| self.group(parent, deep + 1));
            let next = match next {
                Some(next) => next,
                None => self.sounds(true),
            };
            self.join(last, next);
        }
        Some(node)
    }

    /// Whether a part is in nobody's way: what the source is in, what the listener is in,
    /// the player's own character, and what lets sound through.
    fn past(
        &self,
        part: Option<InstanceId>,
        listener: Option<InstanceId>,
    ) -> impl Fn(InstanceId) -> bool + 'a {
        let model = self.model;
        let own = listener.and_then(|listener| space::part_of(model, listener));
        let character =
            local_player(model).and_then(|player| model.read(player).instance("Character"));
        move |id| {
            Some(id) == part
                || Some(id) == own
                || !model.read(id).flag("AudioCanCollide", true)
                || character
                    .is_some_and(|character| model.is_descendant_of(id, character) == Ok(true))
        }
    }

    /// Changes how something is heard for what is in its way, and gives how loud the walls
    /// round the listener echo it.
    fn pass(
        &mut self,
        (source, part): (InstanceId, Option<InstanceId>),
        listener: Option<InstanceId>,
        (from, ear): (&CFrame, &CFrame),
        simulated: Simulated,
        place: &mut Place,
    ) -> Option<(NodeId, f32)> {
        let world = self.shared.world.host()?;
        let model = self.model;
        if !simulated.any() || place.gain < FAINT {
            return None;
        }
        let past = self.past(part, listener);
        let rays = Rays {
            world: &*world,
            model,
            past: &past,
        };
        let before = place.gain;
        if simulated.occlusion {
            let pair = [source, listener.unwrap_or(source)];
            let points = (from.position, ear);
            self.obstacles
                .pass(&rays, pair, points, simulated.diffraction, place);
        }
        let echo = self.echoes.get(&listener).filter(|_| simulated.reverb)?;
        let (node, loud) = *echo;
        // An echo fades less with the distance than what is heard straight.
        Some((node, before.sqrt() * loud))
    }

    /// Makes the echo of what is round a listener, or round that of every `Sound`. It is
    /// there whether or not anything plays, so that what ended dies away.
    fn echo(&mut self, listener: Option<InstanceId>, ear: &CFrame, to: NodeId) {
        let Some(world) = self.shared.world.host() else {
            return;
        };
        let past = self.past(None, listener);
        let rays = Rays {
            world: &*world,
            model: self.model,
            past: &past,
        };
        let whose = listener.unwrap_or(self.model.root());
        let echo = self.obstacles.echo(&rays, whose, ear.position);
        let Some((room, loud)) = echo else {
            return;
        };
        let bypass = false;
        let effect = Effect::Reverb(room);
        let node = self.add(Of::Echo(listener), Kind::Effect { effect, bypass });
        self.join(node, to);
        self.echoes.insert(listener, (node, loud));
    }

    /// Every `Sound` that plays.
    fn play_sounds(&mut self, records: &std::collections::BTreeMap<InstanceId, Record>) {
        let ear = space::listener(self.shared, self.model);
        let service = self.model.service(super::SERVICE);
        let steeper = service.map_or(1.0, |id| self.model.read(id).number("RolloffScale", 1.0));
        // What has an echo of its own is there while nothing plays, for that to die away.
        for id in self.model.instances_of(GROUP).collect::<Vec<_>>() {
            if super::in_game(self.model, id) && !self.effects_of(id).is_empty() {
                self.group(id, 0);
            }
        }
        if effects::ambient(self.model).is_some() {
            self.sounds(true);
        }
        if let (Some(simulated), Some(ear)) = (self.simulated, &ear) {
            if simulated.reverb {
                let to = self.sounds(true);
                self.echo(None, ear, to);
            }
        }
        for (&id, record) in records {
            if !is(self.model, id, SOUND) || !record.playing {
                continue;
            }
            let Some(voice) = self.voice(id, record, 10.0) else {
                continue;
            };
            let node = self.add(Of::Instance(id), Kind::Voice(voice));
            let source = space::Source::of(self.model, id);
            let chain = self.effects_of(id);
            let last = self.through(node, chain);
            let group = self.model.read(id).instance("SoundGroup");
            let to = match group.and_then(|group| self.group(group, 0)) {
                Some(group) => group,
                None => self.sounds(true),
            };
            let Some(source) = source else {
                self.join(last, to);
                continue;
            };
            let Some(ear) = &ear else {
                continue;
            };
            let mut place = source.heard(ear, steeper);
            let simulated = self.simulated.filter(|_| {
                let read = self.model.read(id);
                read.flag("AcousticSimulationEnabled", true)
            });
            let holder = space::source_of(self.model, id);
            let part = holder.and_then(|holder| {
                if is(self.model, holder, "BasePart") {
                    Some(holder)
                } else {
                    self.model.parent(holder).ok().flatten()
                }
            });
            self.send(
                (last, to),
                (id, part),
                None,
                (&source.frame, ear),
                simulated.unwrap_or_default(),
                &mut place,
            );
        }
        let mixing = self.shared.sound.passing.borrow();
        for passing in mixing.iter() {
            // One waits for its clip, which says where it ends.
            let Some(end) = passing.end else {
                continue;
            };
            let voice = Voice {
                volume: passing.volume,
                speed: passing.speed,
                from: passing.from,
                end,
                cue: passing.number,
                ..Voice::of(&*passing.content)
            };
            let node = self.add(Of::Passing(passing.number, 0), Kind::Voice(voice));
            let chain = passing.effects.iter().enumerate();
            let chain =
                chain.map(|(i, effect)| (Of::Passing(passing.number, i + 1), *effect, None));
            let last = self.through(node, chain.collect());
            let to = match passing.group.and_then(|group| self.group(group, 0)) {
                Some(group) => group,
                None => self.sounds(passing.ambient),
            };
            let place = match (&passing.source, &ear) {
                (None, _) => None,
                (Some(source), Some(ear)) => Some(source.heard(ear, steeper)),
                (Some(_), None) => continue,
            };
            self.mix.links.push(Link {
                place,
                ..Link::plain(last, to)
            });
        }
    }

    /// Joins each compressor with what it goes by, but where a sound would go round.
    fn join_sides(&mut self) {
        while let Some((side, node)) = self.sides.pop() {
            let Some(side) = self.heard_of(side) else {
                continue;
            };
            if Downstream::of(&self.mix).reaches(node, side) {
                continue;
            }
            self.mix.links.push(Link {
                input: Input::Sidechain,
                ..Link::plain(side, node)
            });
        }
    }

    /// Joins two nodes through the world.
    fn send(
        &mut self,
        (from, to): (NodeId, NodeId),
        source: (InstanceId, Option<InstanceId>),
        listener: Option<InstanceId>,
        frames: (&CFrame, &CFrame),
        simulated: Simulated,
        place: &mut Place,
    ) {
        let echo = self.pass(source, listener, frames, simulated, place);
        if let Some((node, gain)) = echo {
            let place = Some(Place {
                gain,
                direction: [0.0; 3],
                spread: 180.0,
                muffled: None,
            });
            self.mix.links.push(Link {
                place,
                ..Link::plain(from, node)
            });
        }
        if place.gain >= FAINT {
            self.mix.links.push(Link {
                place: Some(*place),
                ..Link::plain(from, to)
            });
        }
    }

    /// The voice of a sound that plays or waits for its time to; none until its clip has
    /// come.
    fn voice(&self, id: InstanceId, record: &Record, loudest: f32) -> Option<Voice> {
        let state = &self.shared.sound;
        let mixer = state.mixer.get();
        let planned = |plays: bool| {
            let plan = record.plans.iter().find(|plan| plan.plays == plays)?;
            Some(mixer.of_output(plan.at))
        };
        let starts = planned(true).filter(|_| !record.playing);
        if !record.inside || !(record.playing || starts.is_some()) {
            return None;
        }
        let length = *state.lengths.borrow().get(&record.content)?;
        let read = self.model.read(id);
        let Regions { high, round, .. } = playing::regions(self.model, id, length);
        let looped = if is(self.model, id, SOUND) {
            "Looped"
        } else {
            "Looping"
        };
        Some(Voice {
            content: record.content.clone(),
            volume: read.number("Volume", 1.0).clamp(0.0, loudest),
            speed: playing::speed(self.model, &state.motion.borrow(), id),
            looped: read.flag(looped, false),
            cue: record.cue,
            from: record.from,
            end: high,
            round,
            starts,
            stops: planned(false),
        })
    }

    /// What the audio instances and the wires between them make of each other.
    fn play_wired(&mut self, records: &std::collections::BTreeMap<InstanceId, Record>) {
        let state = &self.shared.sound;
        let wires = state.wiring.borrow();
        for (&id, record) in records {
            if is(self.model, id, PLAYER) {
                if let Some(voice) = self.voice(id, record, 10.0) {
                    self.add(Of::Instance(id), Kind::Voice(voice));
                }
            }
        }
        if wires.0.is_empty() {
            return;
        }
        for (id, voice) in crate::playback::video::voices(self.shared, self.model) {
            self.add(Of::Instance(id), Kind::Voice(voice));
        }
        let me = local_player(self.model);
        for joined in wires.0.values() {
            for id in [joined.source, joined.target] {
                self.instance(id, me);
            }
        }
        for joined in wires.0.values() {
            let [from, to] =
                [joined.source, joined.target].map(|id| self.numbers.of(Of::Instance(id)));
            if !self.has.contains(&from) || !self.has.contains(&to) {
                continue;
            }
            let input = match &*joined.target_pin {
                wiring::SIDECHAIN => Input::Sidechain,
                pin => Speaker::named(pin).map_or(Input::Main, Input::Channel),
            };
            self.mix.links.push(Link {
                channel: Speaker::named(&joined.source_pin),
                input,
                ..Link::plain(from, to)
            });
        }
        // The air between emitters and listeners, but where a sound would go round.
        let emitters: Vec<InstanceId> = self.model.instances_of("AudioEmitter").collect();
        let listeners: Vec<InstanceId> = self.model.instances_of("AudioListener").collect();
        let mut after = Downstream::of(&self.mix);
        for &listener in &listeners {
            let ears = self.numbers.of(Of::Instance(listener));
            if !self.has.contains(&ears) {
                continue;
            }
            let own = self
                .simulated
                .map(|whole| Simulated::of(self.model, listener, whole));
            if own.is_some_and(|own| own.reverb) {
                if let Some(ear) = space::place_of(self.model, listener) {
                    self.echo(Some(listener), &ear, ears);
                }
            }
            for &emitter in &emitters {
                let from = self.numbers.of(Of::Instance(emitter));
                if !self.has.contains(&from) || after.reaches(ears, from) {
                    continue;
                }
                self.air(emitter, listener, (from, ears));
                after.add(from, ears);
            }
        }
    }

    /// The way from an emitter to a listener.
    fn air(&mut self, emitter: InstanceId, listener: InstanceId, nodes: (NodeId, NodeId)) {
        let model = self.model;
        let Some(mut place) = space::audible(model, emitter, listener) else {
            return;
        };
        let (Some(from), Some(mut ear)) = (
            space::place_of(model, emitter),
            space::place_of(model, listener),
        ) else {
            return;
        };
        // At a character, the world is heard as the camera is turned.
        if service::turned(self.shared, model, listener) {
            let camera = space::camera(model).and_then(|camera| space::frame_of(model, camera));
            if let Some(camera) = camera {
                let away = ear.vector_to_world(place.direction);
                ear = CFrame {
                    position: ear.position,
                    ..camera
                };
                place.direction = ear.vector_to_object(away);
            }
        }
        let simulated = self.simulated.map_or(Simulated::default(), |whole| {
            Simulated::of(model, emitter, whole).and(Simulated::of(model, listener, whole))
        });
        let part = space::part_of(model, emitter);
        self.send(
            nodes,
            (emitter, part),
            Some(listener),
            (&from, &ear),
            simulated,
            &mut place,
        );
    }

    /// The node of one instance that has wires.
    fn instance(&mut self, id: InstanceId, me: Option<InstanceId>) {
        let read = self.model.read(id);
        let bypass = read.flag("Bypass", false);
        let layout = || Layout::numbered(read.item("Layout", 1)).unwrap_or_default();
        let class = self.model.class_name(id).unwrap_or_default();
        let kind = match &*class {
            "AudioDeviceOutput" => {
                // One that is another player's is heard on that player's machine.
                let whose = read.instance("Player");
                if whose.is_some() && whose != me {
                    return;
                }
                let (node, fresh) = self.fresh(Of::Instance(id), Kind::Sum { gain: 1.0 });
                if fresh {
                    let device = self.device();
                    self.join(node, device);
                }
                return;
            }
            "AudioEmitter" | "AudioListener" => Kind::Sum { gain: 1.0 },
            "AudioFader" => Kind::Sum {
                gain: if bypass {
                    1.0
                } else {
                    read.number("Volume", 1.0)
                },
            },
            "AudioChannelSplitter" => Kind::Splitter { layout: layout() },
            "AudioChannelMixer" => Kind::Mixer { layout: layout() },
            "AudioAnalyzer" => Kind::Analyzer {
                window: Window::numbered(read.item("WindowSize", 1)),
                spectrum: read.flag("SpectrumEnabled", true),
            },
            _ => match effects::wired(self.model, id) {
                Some(effect) => Kind::Effect { effect, bypass },
                None => return,
            },
        };
        self.add(Of::Instance(id), kind);
    }
}

/// Where sound goes from each node.
struct Downstream(HashMap<NodeId, Vec<NodeId>>);

impl Downstream {
    fn of(mix: &Mix) -> Downstream {
        let mut after = Downstream(HashMap::new());
        for link in &mix.links {
            after.add(link.from, link.to);
        }
        after
    }

    fn add(&mut self, from: NodeId, to: NodeId) {
        self.0.entry(from).or_default().push(to);
    }

    fn reaches(&self, from: NodeId, to: NodeId) -> bool {
        let mut seen = HashSet::from([from]);
        let mut next = vec![from];
        while let Some(at) = next.pop() {
            if at == to {
                return true;
            }
            for after in self.0.get(&at).into_iter().flatten() {
                if seen.insert(*after) {
                    next.push(*after);
                }
            }
        }
        false
    }
}

/// Everything that is to be heard now.
pub(super) fn mix(shared: &Shared) -> Mix {
    let state = &shared.sound;
    let model = shared.model.borrow();
    let mut numbers = state.numbers.borrow_mut();
    let mut obstacles = state.obstacles.borrow_mut();
    obstacles.next_frame();
    let records = state.records.borrow();
    let mut making = Making {
        shared,
        model: &model,
        numbers: &mut numbers,
        obstacles: &mut obstacles,
        simulated: Simulated::place(&model),
        has: HashSet::new(),
        mix: Mix::default(),
        sides: Vec::new(),
        echoes: HashMap::new(),
    };
    making.play_sounds(&records);
    making.join_sides();
    making.play_wired(&records);
    let Making { mix, has, .. } = making;
    numbers
        .given
        .retain(|_, number| has.contains(&NodeId(*number)));
    mix
}
