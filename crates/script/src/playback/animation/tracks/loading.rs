//! Making a track for an animation, and giving it what it waits for.

use super::*;

/// `Animator:LoadAnimation(animation)`: a new `AnimationTrack` for the clip the
/// animation's `AnimationId` names. One still on its way gives a track of no length
/// until it is there; an unknown name warns and gives an empty track.
pub(in crate::playback::animation) fn load(
    shared: &Shared,
    animator: InstanceId,
    animation: InstanceId,
) -> mlua::Result<InstanceId> {
    let id = {
        let model = shared.model.borrow();
        if model.is_descendant_of(animator, model.root()) != Ok(true) {
            return fail(
                "LoadAnimation requires the Animator object to be a descendant of the game object",
            );
        }
        model.read(animation).content_id("AnimationId")
    };
    let found = shared.animation.library.find(&id);
    if matches!(found, Found::None) {
        let text = format!("Animation \"{id}\" is not known; its track is empty");
        shared.emit(OutputLevel::Warn, &text);
    }
    let graph = match &found {
        Found::Known(known) => known.graph.as_ref().map(|all| graph::prepare(shared, all)),
        _ => None,
    };

    let mut model = shared.model.borrow_mut();
    let name = or_fail(model.name(animation))?;
    let instance = or_fail(model.create_unchecked(TRACK))?;
    for (name, value) in [
        // It has the name its animation had then.
        ("Name", Value::string(&*name)),
        ("Animation", Value::Instance(Some(animation))),
        ("Length", Value::Number(0.0)),
    ] {
        // A class data without the property simply does not show it.
        let _ = model.set_unchecked(instance, name, value);
    }
    let mut players = shared.animation.players.borrow_mut();
    let player = players.entry(animator).or_default();
    let (clip, waits) = match found {
        Found::Known(known) => (known.clip, None),
        Found::Coming => (Rc::new(Clip::empty(&id)), Some(canonical(&id))),
        Found::None => (Rc::new(Clip::empty(&id)), None),
    };
    let coming = waits.is_some();
    let mut handle = Handle {
        id: player.mixer.load(clip),
        instance,
        animation: canonical(&id),
        written_time: 0.0,
        read: None,
        settled: None,
        waits,
        idle: false,
        parameters: BTreeMap::new(),
        graph: None,
    };
    if let Some(graph) = graph {
        graph::begin(&mut player.mixer, &mut handle, graph);
    }
    if coming {
        if let Some(track) = player.mixer.track_mut(handle.id) {
            track.wait_for_clip();
            track.priority = Priority::Action;
        }
    } else {
        write_clip(&mut model, &mut player.mixer, &handle);
    }
    write(&mut model, &player.mixer, &mut handle);
    let mut tracks = shared.animation.tracks.borrow_mut();
    tracks.insert(instance, (animator, handle.id));
    player.handles.push(handle);
    Ok(instance)
}

/// Gives every track that waits for a clip the clip, or an empty one if there is none
/// after all, and every graph that does.
pub(in crate::playback::animation) fn clip_came(shared: &Shared, id: &str) {
    let known = match shared.animation.library.find(id) {
        Found::Known(known) => Some(known),
        _ => None,
    };
    let graph = known.as_ref().and_then(|known| known.graph.clone());
    let clip = known.map_or_else(|| Rc::new(Clip::empty(id)), |known| known.clip);
    let waits = |handle: &Handle| handle.waits.as_deref() == Some(id);
    // Each play of a graph is made while nothing is borrowed: it may warn.
    let mut plays = Vec::new();
    if let Some(graph) = graph {
        let players = shared.animation.players.borrow();
        let all = players.values().flat_map(|player| &player.handles);
        let count = all.filter(|handle| waits(handle)).count();
        drop(players);
        plays.extend((0..count).map(|_| graph::prepare(shared, &graph)));
    }
    let mut players = shared.animation.players.borrow_mut();
    let mut model = shared.model.borrow_mut();
    for Player { mixer, handles, .. } in players.values_mut() {
        for handle in handles {
            if waits(handle) {
                handle.waits = None;
                read_back(&model, mixer, handle);
                if let Some(track) = mixer.track_mut(handle.id) {
                    track.set_clip(clip.clone());
                }
                if let Some(play) = plays.pop() {
                    graph::begin(mixer, handle, play);
                }
            } else if !graph::clip_came(mixer, handle, id, &clip) {
                continue;
            }
            write_clip(&mut model, mixer, handle);
            write(&mut model, mixer, handle);
        }
    }
}
