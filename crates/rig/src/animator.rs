//! Animation playback for one rig: tracks that play clips, fade in and out, and mix
//! into one pose for each joint.
//!
//! Nothing here touches the tree or a clock: the caller advances time and takes the
//! pose.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::clip::{Clip, Marker, Priority};
use crate::graph::GraphPlay;
use crate::pose::JointPose;

/// The fade a track gets when none is given, and when a clip that does not loop
/// reaches its end, in seconds.
pub const DEFAULT_FADE: f64 = 0.1;

/// Names one track of one [`Animator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackId(u32);

impl TrackId {
    /// The track's number in its animator: the order it was loaded in, from 0.
    pub fn number(self) -> u32 {
        self.0
    }
}

/// Something a track did that scripts are told of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackEvent {
    /// A looped track started again.
    DidLoop,
    /// The track stopped playing: it was stopped, or its clip reached its end. It may
    /// still be fading out.
    Stopped,
    /// The track has stopped and faded out: it moves nothing any more.
    Ended,
    /// A playing track passed a marker, which [`Track::marker`] gives by this number.
    Reached(usize),
}

/// One clip, or graph of clips, being played.
#[derive(Clone, Debug)]
pub struct Track {
    clip: Rc<Clip>,
    /// What it plays in place of the clip, for a track of a graph.
    graph: Option<Box<GraphPlay>>,
    /// Whether it is playing. A stopped track still moves joints while it fades out.
    pub playing: bool,
    /// Seconds into the clip.
    pub time: f64,
    /// How fast time passes; 1 is the clip's own speed, negative runs it backwards.
    pub speed: f64,
    /// The weight it has now.
    pub weight: f64,
    /// The weight it is fading towards.
    pub target: f64,
    /// Whether it starts again at its end.
    pub looped: bool,
    /// Its priority among the tracks.
    pub priority: Priority,
    /// How fast the weight moves towards the target, in weight per second.
    fade_rate: f64,
    /// How far into the clip the markers have been reported. It is `time` but for a
    /// track that follows another, whose time is put right now and then.
    heard: f64,
    /// Whether the marker at `heard` itself is still to be reported.
    fresh: bool,
    /// Whether its clip is still on its way. Until it is there the track stands still.
    loading: bool,
}

/// How far a track that follows another may be put forward or back, in seconds, and
/// still report each marker once: more is a jump, which reports none.
const FOLLOWS: f64 = 0.25;

impl Track {
    /// The clip it plays.
    pub fn clip(&self) -> &Rc<Clip> {
        &self.clip
    }

    /// The graph it plays, or `None` for a track of a clip.
    pub fn graph(&self) -> Option<&GraphPlay> {
        self.graph.as_deref()
    }

    /// The graph it plays, to set its parameters or to give it clips.
    pub fn graph_mut(&mut self) -> Option<&mut GraphPlay> {
        self.graph.as_deref_mut()
    }

    /// The length in seconds of the clip, or of the graph as it begins.
    pub fn length(&self) -> f64 {
        match &self.graph {
            Some(graph) => graph.length(),
            None => self.clip.length,
        }
    }

    /// A marker by the number [`TrackEvent::Reached`] gave.
    pub fn marker(&self, number: usize) -> Option<&Marker> {
        match &self.graph {
            Some(graph) => graph.marker(number),
            None => self.clip.markers.get(number),
        }
    }

    /// Whether it moves or may yet move a joint: it is playing or still fading out.
    pub fn is_active(&self) -> bool {
        self.playing || self.weight > 0.0
    }

    /// How fast the weight moves towards the target, in weight per second; zero once
    /// it is there or for a fade of no time.
    pub fn fade_rate(&self) -> f64 {
        self.fade_rate
    }

    /// Puts the weight, the weight it fades towards and the rate of the fade as
    /// another track has them, so that this one follows it. A number that is not
    /// finite keeps what the track had; a weight below zero is zero.
    pub fn follow_fade(&mut self, weight: f64, target: f64, rate: f64) {
        self.weight = clean(weight, self.weight).max(0.0);
        self.target = clean(target, self.target).max(0.0);
        self.fade_rate = clean(rate, self.fade_rate).max(0.0);
    }

    /// Whether its clip is still on its way.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// Says that the clip is on its way: until [`set_clip`](Self::set_clip) gives it,
    /// the track plays and fades, but its time stands still.
    pub fn wait_for_clip(&mut self) {
        self.loading = true;
    }

    /// Gives the track its clip. What was set on the track stays as it is.
    pub fn set_clip(&mut self, clip: Rc<Clip>) {
        self.loading = false;
        self.clip = clip;
        if self.speed < 0.0 && self.playing && self.time <= 0.0 {
            self.seek(self.length());
        } else {
            self.time = self.within(self.time);
            self.heard = self.within(self.heard);
        }
    }

    /// Makes it a track of a graph. What was set on the track stays as it is. The graph
    /// plays from its start until the track is stopped, and what it shows follows from
    /// its parameters and not from the track's time.
    pub fn set_graph(&mut self, graph: GraphPlay) {
        self.loading = false;
        self.graph = Some(Box::new(graph));
        self.restart_graph();
    }

    fn restart_graph(&mut self) {
        if let Some(graph) = &mut self.graph {
            graph.restart();
        }
    }

    /// `time` held to the clip, or as it is for a graph and while the clip is on its
    /// way.
    fn within(&self, time: f64) -> f64 {
        if self.loading || self.graph.is_some() {
            time.max(0.0)
        } else {
            time.clamp(0.0, self.length().max(0.0))
        }
    }

    /// Puts the track at a time of its clip. The markers on the way there are not
    /// passed.
    pub fn seek(&mut self, time: f64) {
        self.time = self.within(time);
        self.heard = self.time;
        self.fresh = false;
    }

    /// Does what another side's track does: plays or not, at the time it is at. A
    /// marker between where this track was and where that one is, is passed at the
    /// next step, unless they are far apart. Returns whether this stopped the track.
    pub fn follow(&mut self, playing: bool, time: f64) -> bool {
        let stopped = self.playing && !playing;
        let started = playing && !self.playing;
        if started {
            self.restart_graph();
        }
        self.playing = playing;
        if time.is_finite() {
            let time = self.within(time);
            if started && self.speed >= 0.0 && time < FOLLOWS {
                (self.time, self.heard, self.fresh) = (time, 0.0, true);
            } else if started || (time - self.time).abs() > FOLLOWS {
                self.seek(time);
            } else {
                self.time = time;
            }
        }
        stopped
    }

    fn fade_to(&mut self, target: f64, fade: f64) {
        self.target = target;
        if fade > 0.0 {
            self.fade_rate = (target - self.weight).abs() / fade;
        } else {
            self.weight = target;
            self.fade_rate = 0.0;
        }
    }

    /// Moves on by `dt` seconds, and says what it passed. `Stopped` comes last.
    fn pass(&mut self, dt: f64) -> Vec<TrackEvent> {
        let mut events = Vec::new();
        if self.loading {
            return events;
        }
        if let Some(graph) = &mut self.graph {
            self.time = (self.time + self.speed * dt).max(0.0);
            let passed = graph.advance(self.speed * dt).into_iter();
            if self.playing {
                events.extend(passed.map(TrackEvent::Reached));
            }
            return events;
        }
        let length = self.length();
        if length <= 0.0 {
            // One pose. A looped track holds it; any other is at its end already.
            (self.time, self.heard) = (0.0, 0.0);
            if self.playing && self.fresh {
                self.fresh = false;
                events.extend((0..self.clip.markers.len()).map(TrackEvent::Reached));
            }
            if !self.looped && self.stop(DEFAULT_FADE) {
                events.push(TrackEvent::Stopped);
            }
            return events;
        }
        let time = self.time + self.speed * dt;
        let past_end = (self.speed > 0.0 && time >= length) || (self.speed < 0.0 && time < 0.0);
        let wrapped = past_end && self.looped;
        if wrapped {
            self.time = time.rem_euclid(length);
            if self.playing {
                events.push(TrackEvent::DidLoop);
            }
        } else {
            self.time = time.clamp(0.0, length);
        }
        if self.playing && self.speed != 0.0 {
            // A track put back a little has reported what is on the way already.
            let again = !wrapped && (self.time - self.heard) * self.speed < 0.0;
            if !again {
                let mut from = self.heard;
                if self.fresh {
                    from -= self.speed.signum() * f64::EPSILON * from.max(1.0);
                }
                let passed = passed(&self.clip, from, self.time, self.speed, wrapped);
                events.extend(passed.map(TrackEvent::Reached));
                (self.heard, self.fresh) = (self.time, false);
            }
        } else if !self.playing {
            self.heard = self.time;
        }
        if past_end && !self.looped && self.stop(DEFAULT_FADE) {
            events.push(TrackEvent::Stopped);
        }
        events
    }

    fn stop(&mut self, fade: f64) -> bool {
        if !self.playing {
            return false;
        }
        self.playing = false;
        self.fade_to(0.0, fade);
        true
    }
}

/// The markers a track passed going from `from` to `to`, in the order it passed them.
/// A marker at the time a move starts from is not passed again, unless the move is the
/// first; one at the time it ends at is.
fn passed(
    clip: &Clip,
    from: f64,
    to: f64,
    speed: f64,
    wrapped: bool,
) -> impl Iterator<Item = usize> + '_ {
    let forward = speed > 0.0;
    let mut order: Vec<usize> = (0..clip.markers.len()).collect();
    if !forward {
        order.reverse();
    }
    // Passed before the wrap, then after it.
    let (first, second): (Vec<usize>, Vec<usize>) = order
        .into_iter()
        .filter(|&index| {
            let at = clip.markers[index].time;
            match (forward, wrapped) {
                (true, false) => at > from && at <= to,
                (true, true) => at > from || at <= to,
                (false, false) => at < from && at >= to,
                (false, true) => at < from || at >= to,
            }
        })
        .partition(|&index| {
            let at = clip.markers[index].time;
            if forward {
                at > from
            } else {
                at < from
            }
        });
    first.into_iter().chain(second)
}

/// What the tracks give one joint or number: weights and poses, by priority.
type Levels<P> = BTreeMap<Priority, Vec<(f64, P)>>;

/// Shares one joint or number out among the tracks that move it.
///
/// The tracks of the highest priority are mixed by their weights. If those weights add
/// up to less than one, the rest is given to the next priority down in the same way,
/// and what is still left at the bottom to `rest`.
fn mix<P: Copy>(levels: &Levels<P>, rest: P, blend: impl Fn(&[(f64, P)]) -> P) -> P {
    let mut left = 1.0;
    let mut shares = Vec::new();
    for poses in levels.values().rev() {
        if left <= 0.0 {
            break;
        }
        let total: f64 = poses.iter().map(|(weight, _)| weight).sum();
        let share = left * total.min(1.0);
        shares.push((share, blend(poses)));
        left -= share;
    }
    if left > 0.0 {
        shares.push((left, rest));
    }
    blend(&shares)
}

/// The weighted mean of numbers.
fn mean(numbers: &[(f64, f64)]) -> f64 {
    let total: f64 = numbers.iter().map(|(weight, _)| weight).sum();
    let sum: f64 = numbers.iter().map(|(weight, number)| weight * number).sum();
    if total > 0.0 {
        sum / total
    } else {
        0.0
    }
}

/// The tracks of one rig.
#[derive(Clone, Debug, Default)]
pub struct Animator {
    tracks: BTreeMap<TrackId, Track>,
    next: u32,
    /// How high the rig's `Humanoid` stands, for a rig whose joints move as far as its
    /// size asks: a clip made on a rig of another height is scaled to this one.
    pub hip_height: Option<f64>,
}

fn clean(number: f64, fallback: f64) -> f64 {
    if number.is_finite() {
        number
    } else {
        fallback
    }
}

impl Animator {
    /// An animator with no tracks.
    pub fn new() -> Animator {
        Animator::default()
    }

    /// Makes a track for a clip. It does not play yet.
    pub fn load(&mut self, clip: Rc<Clip>) -> TrackId {
        let id = TrackId(self.next);
        self.next += 1;
        let track = Track {
            playing: false,
            time: 0.0,
            speed: 1.0,
            weight: 0.0,
            target: 0.0,
            looped: clip.looped,
            priority: clip.priority,
            fade_rate: 0.0,
            heard: 0.0,
            fresh: false,
            loading: false,
            graph: None,
            clip,
        };
        self.tracks.insert(id, track);
        id
    }

    /// Forgets a track. It moves nothing from then on.
    pub fn remove(&mut self, id: TrackId) {
        self.tracks.remove(&id);
    }

    /// A track.
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.get(&id)
    }

    /// A track, to set its `time`, `looped` or `priority`.
    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.get_mut(&id)
    }

    /// Every track, in the order they were loaded.
    pub fn tracks(&self) -> impl Iterator<Item = (TrackId, &Track)> {
        self.tracks.iter().map(|(id, track)| (*id, track))
    }

    /// Starts a track: its weight goes to `weight` over `fade` seconds, and time
    /// passes at `speed`. It starts from the beginning of its clip, even if it was
    /// playing already, or from the end if the speed is negative.
    pub fn play(&mut self, id: TrackId, fade: f64, weight: f64, speed: f64) {
        let Some(track) = self.tracks.get_mut(&id) else {
            return;
        };
        track.speed = clean(speed, 1.0);
        track.seek(if track.speed < 0.0 {
            track.length()
        } else {
            0.0
        });
        track.restart_graph();
        track.fresh = true;
        track.playing = true;
        track.fade_to(clean(weight, 1.0).max(0.0), clean(fade, DEFAULT_FADE));
    }

    /// Stops a track: its weight goes to zero over `fade` seconds. Returns whether it
    /// was playing, which is when `Stopped` is due.
    pub fn stop(&mut self, id: TrackId, fade: f64) -> bool {
        let fade = clean(fade, DEFAULT_FADE);
        self.tracks.get_mut(&id).is_some_and(|t| t.stop(fade))
    }

    /// Changes how fast time passes for a track.
    pub fn adjust_speed(&mut self, id: TrackId, speed: f64) {
        if let Some(track) = self.tracks.get_mut(&id) {
            track.speed = clean(speed, 1.0);
        }
    }

    /// Changes the weight a playing track fades towards, over `fade` seconds.
    pub fn adjust_weight(&mut self, id: TrackId, weight: f64, fade: f64) {
        if let Some(track) = self.tracks.get_mut(&id).filter(|t| t.playing) {
            track.fade_to(clean(weight, 1.0).max(0.0), clean(fade, DEFAULT_FADE));
        }
    }

    /// Lets `dt` seconds pass for every track, and returns what happened, in track
    /// order.
    ///
    /// Time moves on for a track that plays or still fades out. A looped track wraps
    /// round and reports `DidLoop`, or holds its pose if its clip is a single one; a
    /// track that does not loop holds its last pose, stops with the default fade and
    /// reports `Stopped`. A stopped track whose weight
    /// has reached zero reports `Ended`. A playing track reports `Reached` for each
    /// marker it passes.
    pub fn advance(&mut self, dt: f64) -> Vec<(TrackId, TrackEvent)> {
        let mut events = Vec::new();
        if dt.is_nan() || dt <= 0.0 {
            return events;
        }
        for (id, track) in &mut self.tracks {
            if !track.is_active() {
                continue;
            }
            if let Some(graph) = &mut track.graph {
                graph.hip_height = self.hip_height;
            }
            events.extend(track.pass(dt).into_iter().map(|event| (*id, event)));
            if events.last() == Some(&(*id, TrackEvent::Stopped)) {
                // A track that stops by itself starts its fade at the next call.
                continue;
            }

            let step = track.fade_rate * dt;
            if (track.target - track.weight).abs() <= step || track.fade_rate <= 0.0 {
                track.weight = track.target;
            } else if track.target > track.weight {
                track.weight += step;
            } else {
                track.weight -= step;
            }
            if !track.playing && track.weight <= 0.0 {
                track.weight = 0.0;
                events.push((*id, TrackEvent::Ended));
            }
        }
        events
    }

    /// The pose of every joint some track moves, by the name of the part the joint
    /// moves.
    ///
    /// For each joint, the tracks of the highest priority that move it are mixed by
    /// their weights. If those weights add up to less than one, the rest is given to
    /// the next priority down in the same way, and what is still left at the bottom
    /// to the rest pose.
    pub fn pose(&self) -> BTreeMap<Rc<str>, JointPose> {
        // For each joint: the weight and pose given by each track, by priority.
        let mut given: BTreeMap<Rc<str>, Levels<JointPose>> = BTreeMap::new();
        for track in self.moving() {
            let mut give = |part: &Rc<str>, weight: f64, pose: JointPose| {
                let levels = given.entry(part.clone()).or_default();
                let level = levels.entry(track.priority).or_default();
                level.push((weight, pose));
            };
            if let Some(graph) = &track.graph {
                for (part, whole, pose) in graph.joints() {
                    give(part, track.weight * whole, pose);
                }
                continue;
            }
            let scale = track.clip.scale_for(self.hip_height);
            for (part, mut pose) in track.clip.pose_at(track.time) {
                pose.translation = pose.translation.map(|n| n * scale);
                give(part, track.weight, pose);
            }
        }
        let mixed = |levels: &Levels<_>| mix(levels, JointPose::REST, JointPose::blend);
        let joints = given.iter();
        joints
            .map(|(part, levels)| (part.clone(), mixed(levels)))
            .collect()
    }

    /// Every number of a face's controls some track moves, mixed as the joints are,
    /// each held to 0 to 1.
    pub fn numbers(&self) -> BTreeMap<Rc<str>, f64> {
        self.numbers_of(|_| true)
    }

    /// As [`numbers`](Self::numbers), from the tracks of `wanted` alone.
    pub fn numbers_of(&self, wanted: impl Fn(TrackId) -> bool) -> BTreeMap<Rc<str>, f64> {
        let mut given: BTreeMap<Rc<str>, Levels<f64>> = BTreeMap::new();
        let all = self.tracks.iter().filter(|(id, _)| wanted(**id));
        for track in all.map(|(_, track)| track).filter(|t| t.weight > 0.0) {
            let mut give = |control: Rc<str>, weight: f64, number: f64| {
                let levels = given.entry(control).or_default();
                let level = levels.entry(track.priority).or_default();
                level.push((weight, number));
            };
            if let Some(graph) = &track.graph {
                for (control, whole, number) in graph.numbers() {
                    give(control.into(), track.weight * whole, number);
                }
                continue;
            }
            for (control, number) in track.clip.numbers_at(track.time) {
                give(control.clone(), track.weight, number);
            }
        }
        let mixed = |levels: &Levels<_>| mix(levels, 0.0, mean).clamp(0.0, 1.0);
        let numbers = given.iter();
        numbers
            .map(|(control, levels)| (control.clone(), mixed(levels)))
            .collect()
    }

    /// The tracks that have any weight.
    fn moving(&self) -> impl Iterator<Item = &Track> {
        self.tracks.values().filter(|track| track.weight > 0.0)
    }
}
