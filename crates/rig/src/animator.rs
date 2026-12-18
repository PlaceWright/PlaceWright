//! Animation playback for one rig: tracks that play clips, fade in and out, and mix
//! into one pose for each joint.
//!
//! Nothing here touches the tree or a clock: the caller advances time and takes the
//! pose.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::clip::{Clip, Priority};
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
    /// A playing track passed one of its clip's markers: the index into
    /// [`Clip::markers`].
    Reached(usize),
}

/// One clip being played.
#[derive(Clone, Debug)]
pub struct Track {
    clip: Rc<Clip>,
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
}

impl Track {
    /// The clip it plays.
    pub fn clip(&self) -> &Rc<Clip> {
        &self.clip
    }

    /// The clip's length in seconds.
    pub fn length(&self) -> f64 {
        self.clip.length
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

    fn fade_to(&mut self, target: f64, fade: f64) {
        self.target = target;
        if fade > 0.0 {
            self.fade_rate = (target - self.weight).abs() / fade;
        } else {
            self.weight = target;
            self.fade_rate = 0.0;
        }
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
/// A marker at the time a move starts from is not passed again; one at the time it
/// ends at is.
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

/// What the tracks give one joint: weights and poses, by priority.
type Levels = BTreeMap<Priority, Vec<(f64, JointPose)>>;

/// The tracks of one rig.
#[derive(Clone, Debug, Default)]
pub struct Animator {
    tracks: BTreeMap<TrackId, Track>,
    next: u32,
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
    /// passes at `speed`. A track that was not playing starts from the beginning of
    /// its clip, or from the end if the speed is negative.
    pub fn play(&mut self, id: TrackId, fade: f64, weight: f64, speed: f64) {
        let Some(track) = self.tracks.get_mut(&id) else {
            return;
        };
        track.speed = clean(speed, 1.0);
        if !track.playing {
            track.time = if track.speed < 0.0 {
                track.length()
            } else {
                0.0
            };
        }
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
    /// round and reports `DidLoop`; a track that does not loop holds its last pose,
    /// stops with the default fade and reports `Stopped`. A stopped track whose weight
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
            let length = track.length();
            let before = track.time;
            let time = track.time + track.speed * dt;
            let past_end =
                (track.speed > 0.0 && time >= length) || (track.speed < 0.0 && time < 0.0);
            // A track that stops by itself starts its fade at the next call.
            let mut stopped = false;
            if !past_end || length <= 0.0 {
                track.time = time.clamp(0.0, length.max(0.0));
                stopped = length <= 0.0 && track.stop(DEFAULT_FADE);
            } else if track.looped {
                track.time = time.rem_euclid(length);
                if track.playing {
                    events.push((*id, TrackEvent::DidLoop));
                }
            } else {
                track.time = if track.speed > 0.0 { length } else { 0.0 };
            }
            if track.playing {
                let wrapped = past_end && track.looped && length > 0.0;
                let passed = passed(&track.clip, before, track.time, track.speed, wrapped);
                events.extend(passed.map(|index| (*id, TrackEvent::Reached(index))));
            }
            if past_end && !track.looped && length > 0.0 {
                stopped = track.stop(DEFAULT_FADE);
            }
            if stopped {
                events.push((*id, TrackEvent::Stopped));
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
        let mut given: BTreeMap<Rc<str>, Levels> = BTreeMap::new();
        for track in self.tracks.values().filter(|track| track.weight > 0.0) {
            for (part, pose) in track.clip.pose_at(track.time) {
                let levels = given.entry(part.clone()).or_default();
                let level = levels.entry(track.priority).or_default();
                level.push((track.weight, pose));
            }
        }
        let mut out = BTreeMap::new();
        for (part, levels) in given {
            let mut left = 1.0;
            let mut shares = Vec::new();
            for poses in levels.values().rev() {
                if left <= 0.0 {
                    break;
                }
                let total: f64 = poses.iter().map(|(weight, _)| weight).sum();
                let share = left * total.min(1.0);
                shares.push((share, JointPose::blend(poses)));
                left -= share;
            }
            if left > 0.0 {
                shares.push((left, JointPose::REST));
            }
            out.insert(part, JointPose::blend(&shares));
        }
        out
    }
}
