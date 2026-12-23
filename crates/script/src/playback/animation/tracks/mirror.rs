//! The tracks of an `Animator` as another side is told of them, and as this side follows
//! what another plays.

use super::*;

/// Which tracks of an `Animator` [`tracks_of`] gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Whose {
    /// Those played on this side.
    Own,
    /// Those that follow another side's too.
    All,
}

/// What the tracks of an `Animator` that play or still fade out are doing. One of a clip
/// a script registered is left out: another side has no such clip.
pub(crate) fn tracks_of(shared: &Shared, animator: InstanceId, whose: Whose) -> Vec<TrackMirror> {
    let players = shared.animation.players.borrow();
    let Some(player) = players.get(&animator) else {
        return Vec::new();
    };
    let model = shared.model.borrow();
    let follows = |id| player.mirrored.values().any(|(theirs, _)| *theirs == id);
    let mut out = Vec::new();
    for handle in &player.handles {
        if whose == Whose::Own && follows(handle.id) {
            continue;
        }
        let Some(track) = player.mixer.track(handle.id).filter(|t| t.is_active()) else {
            continue;
        };
        let animation = canonical(&id_of(&model, handle.instance));
        if crate::playback::animation::library::is_registered(&animation) {
            continue;
        }
        out.push(TrackMirror {
            key: handle.id.number(),
            animation,
            playing: track.playing,
            looped: track.looped,
            priority: track.priority,
            time: track.time,
            speed: track.speed,
            weight: track.weight,
            target: track.target,
            fade_rate: track.fade_rate(),
            parameters: match track.graph() {
                Some(_) => handle.parameters.clone().into_iter().collect(),
                None => Vec::new(),
            },
        });
    }
    out
}

/// The slowest fade, in weight per second, of a mirrored track whose original has ended.
const ENDED_FADE_RATE: f64 = 1.0 / DEFAULT_FADE;

/// Makes an `Animator`'s tracks do what another side's copy of it says its tracks
/// do. A track is loaded for each key not seen before, from the clip its content
/// names; every mirrored track is then put in the state reported, and one no longer
/// reported ends. `AnimationPlayed` fires for a track that starts and `Stopped`
/// for one that stops; the other signals and the pose follow from the step, as for any
/// track.
pub(crate) fn mirror(shared: &Shared, animator: InstanceId, tracks: &[TrackMirror]) {
    for report in tracks {
        let known = shared
            .animation
            .players
            .borrow()
            .get(&animator)
            .and_then(|player| player.mirrored.get(&report.key))
            .is_some_and(|(_, animation)| *animation == report.animation);
        if known {
            continue;
        }
        let animation = {
            let mut model = shared.model.borrow_mut();
            let Ok(animation) = model.create_unchecked("Animation") else {
                return;
            };
            let id = Value::string(report.animation.as_str());
            let _ = model.set_unchecked(animation, "AnimationId", id);
            animation
        };
        let Ok(instance) = load(shared, animator, animation) else {
            continue;
        };
        let loaded = shared.animation.tracks.borrow().get(&instance).copied();
        let mut players = shared.animation.players.borrow_mut();
        if let (Some((_, id)), Some(player)) = (loaded, players.get_mut(&animator)) {
            let entry = (id, report.animation.clone());
            player.mirrored.insert(report.key, entry);
        }
    }

    let (mut started, mut stopped) = (Vec::new(), Vec::new());
    {
        let mut players = shared.animation.players.borrow_mut();
        let Some(player) = players.get_mut(&animator) else {
            return;
        };
        let mut model = shared.model.borrow_mut();
        let reported: HashMap<u32, &TrackMirror> =
            tracks.iter().map(|report| (report.key, report)).collect();
        for (key, (id, _)) in &player.mirrored {
            let told = reported.get(key).map(|report| &report.parameters);
            let handle = player.handles.iter_mut().find(|h| h.id == *id);
            if let (Some(told), Some(handle)) = (told, handle) {
                for (name, value) in told {
                    graph::set(&mut player.mixer, handle, name.clone(), value.clone());
                }
            }
            let Some(handle) = player.handles.iter_mut().find(|h| h.id == *id) else {
                continue;
            };
            let Some(track) = player.mixer.track_mut(*id) else {
                continue;
            };
            let was_playing = track.playing;
            match reported.get(key) {
                Some(report) => {
                    if report.speed.is_finite() {
                        track.speed = report.speed;
                    }
                    track.looped = report.looped;
                    track.priority = report.priority;
                    track.follow(report.playing, report.time);
                    track.follow_fade(report.weight, report.target, report.fade_rate);
                }
                // It ended: at once if it was not fading out when last told of, and
                // otherwise as that fade runs out.
                None => {
                    let weight = if track.playing { 0.0 } else { track.weight };
                    track.follow(false, track.time);
                    let rate = track.fade_rate().max(ENDED_FADE_RATE);
                    track.follow_fade(weight, 0.0, rate);
                }
            }
            match (was_playing, track.playing) {
                (false, true) => started.push(handle.instance),
                (true, false) => stopped.push(handle.instance),
                _ => {}
            }
            // What the instance holds is read back each step, so it must agree.
            let (looped, priority) = (track.looped, track.priority);
            let _ = model.set_unchecked(handle.instance, "Looped", Value::Bool(looped));
            if let Some(priority) = priority_value(&model, priority) {
                let _ = model.set_unchecked(handle.instance, "Priority", priority);
            }
            write(&mut model, &player.mixer, handle);
        }
    }
    for instance in started {
        announce_played(shared, animator, instance);
    }
    for instance in stopped {
        announce(shared, instance, TrackEvent::Stopped, None);
    }
}
