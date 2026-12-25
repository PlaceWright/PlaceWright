//! Sounds that play on without an instance of their own: the copy `PlayLocalSound` plays,
//! and what a sound that is to play as it is removed leaves behind.

use placewright_core::value::asset::canonical;
use placewright_core::{DataModel, InstanceId};
use placewright_sound::mix::Effect;

use super::playing::Kind;
use super::space::Source;
use super::{effects, SoundState};
use crate::runtime::Shared;

/// How long one waits for its clip, in seconds.
const PATIENCE: f64 = 60.0;

/// One of them.
#[derive(Clone, Debug)]
pub(super) struct Passing {
    /// Its number among them.
    pub(super) number: u64,
    /// The sound it is a copy of, whose place it keeps to while that is there.
    of: Option<InstanceId>,
    pub(super) content: String,
    pub(super) volume: f32,
    pub(super) speed: f64,
    pub(super) from: f64,
    time: f64,
    /// How long it has waited for its clip.
    waited: f64,
    /// Where it ends, once its clip has come.
    pub(super) end: Option<f64>,
    regions: Option<[f32; 2]>,
    pub(super) source: Option<Source>,
    pub(super) effects: Vec<Effect>,
    pub(super) group: Option<InstanceId>,
    /// Whether the reverb of the place is on it.
    pub(super) ambient: bool,
}

impl Passing {
    fn of(model: &DataModel, id: InstanceId, number: u64) -> Passing {
        let read = model.read(id);
        let from = read.wide_number("TimePosition", 0.0).max(0.0);
        let regions = read
            .flag("PlaybackRegionsEnabled", false)
            .then(|| read.range("PlaybackRegion", [0.0, 60_000.0]));
        Passing {
            number,
            of: None,
            content: canonical(&read.content_id("AudioContent")),
            volume: read.number("Volume", 0.5).clamp(0.0, 10.0),
            speed: read.wide_number("PlaybackSpeed", 1.0).clamp(0.0, 20.0),
            from: from.max(regions.map_or(0.0, |[low, _]| low.into())),
            time: 0.0,
            waited: 0.0,
            end: None,
            regions,
            source: Source::of(model, id),
            effects: effects::chain(model, id)
                .into_iter()
                .map(|(_, effect)| effect)
                .collect(),
            group: read.instance("SoundGroup"),
            ambient: true,
        }
    }
}

fn add(state: &SoundState, passing: Passing) {
    if passing.content.is_empty() {
        return;
    }
    state.ask(&passing.content);
    state.passing.borrow_mut().push(passing);
}

/// Plays a copy of a sound for this side alone, once whatever its `Looped` says.
pub(super) fn play_local(shared: &Shared, id: InstanceId) {
    let state = &shared.sound;
    if !state.heard.get() {
        return;
    }
    let model = shared.model.borrow();
    let mut copy = Passing::of(&model, id, state.next_cue());
    copy.of = Some(id);
    copy.ambient = false;
    add(state, copy);
}

/// Has each sound that is to play as it is removed do so. The tree is as it was before.
pub(super) fn left(state: &SoundState, model: &DataModel, leaving: &[InstanceId]) {
    if !state.heard.get() {
        return;
    }
    for &id in leaving {
        if Kind::of(model, id) == Some(Kind::Sound) && model.read(id).flag("PlayOnRemove", false) {
            add(state, Passing::of(model, id, state.next_cue()));
        }
    }
}

/// Lets `dt` seconds pass for each, and forgets those that have ended.
pub(super) fn advance(shared: &Shared, dt: f64) {
    let state = &shared.sound;
    let lengths = state.lengths.borrow();
    let model = shared.model.borrow();
    state.passing.borrow_mut().retain_mut(|passing| {
        if let Some(of) = passing.of.filter(|of| super::in_game(&model, *of)) {
            passing.source = Source::of(&model, of);
        }
        let Some(&length) = lengths.get(&passing.content) else {
            passing.waited += dt;
            return passing.waited < PATIENCE;
        };
        let end = match passing.regions {
            Some([low, high]) if high > low => length.min(high.into()),
            _ => length,
        };
        passing.end = Some(end);
        passing.time += dt * passing.speed;
        passing.from + passing.time < end
    });
}
