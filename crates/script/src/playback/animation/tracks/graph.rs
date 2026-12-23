//! The tracks that play an animation graph: getting its clips, and its parameters and
//! expressions.

use std::hash::{BuildHasher, Hash, Hasher};

use placewright_rig::graph::{Graph, GraphPlay};

use super::*;
use crate::playback::animation::formulas::Formulas;

/// What a handle keeps of the graph its track plays.
#[derive(Default)]
pub(super) struct GraphHandle {
    /// The clips still on their way: the node each is for, and its id.
    pub(super) waits: Vec<(usize, String)>,
    formulas: Option<Formulas>,
    /// Whether a parameter changed since the expressions were last run.
    stale: bool,
}

/// A play of a graph with every clip that is there, and what a handle keeps of it.
/// It warns of what the graph will play without.
pub(super) fn prepare(shared: &Shared, graph: &Rc<Graph>) -> (GraphPlay, GraphHandle) {
    // Some number no other play has: what a graph picks at random is its own.
    let mut seed = std::collections::hash_map::RandomState::new().build_hasher();
    shared.animation.tracks.borrow().len().hash(&mut seed);
    let mut play = GraphPlay::new(graph.clone(), seed.finish());
    let mut handle = GraphHandle {
        stale: true,
        ..GraphHandle::default()
    };
    let name = &graph.name;
    let mut wrong = Vec::new();
    for (node, id) in graph.animations() {
        match shared.animation.library.find(&id) {
            Found::Known(known) if known.graph.is_none() => play.set_clip(node, known.clip),
            Found::Known(_) => wrong.push(format!(
                "the clip \"{id}\" is a graph, and a graph cannot play another"
            )),
            Found::Coming => handle.waits.push((node, canonical(&id))),
            Found::None => wrong.push(format!("Animation \"{id}\" is not known")),
        }
    }
    if let Some(lua) = shared.lua.try_upgrade() {
        match Formulas::new(&lua, &graph.expressions) {
            Ok((formulas, errors)) => {
                handle.formulas = Some(formulas);
                wrong.extend(errors);
            }
            Err(error) => shared.report(&error),
        }
    }
    for wrong in wrong {
        shared.emit(OutputLevel::Warn, &format!("{name}: {wrong}"));
    }
    (play, handle)
}

/// Makes a handle's track one of a graph, with the parameters set before now.
pub(super) fn begin(mixer: &mut Animator, handle: &mut Handle, given: (GraphPlay, GraphHandle)) {
    let (mut play, kept) = given;
    for (name, value) in &handle.parameters {
        play.set_parameter(name, value.clone());
    }
    if let Some(track) = mixer.track_mut(handle.id) {
        track.set_graph(play);
    }
    handle.graph = Some(kept);
}

/// Gives a handle's graph a clip it waits for. Returns whether it did.
pub(super) fn clip_came(
    mixer: &mut Animator,
    handle: &mut Handle,
    id: &str,
    clip: &Rc<Clip>,
) -> bool {
    let play = mixer.track_mut(handle.id).and_then(|t| t.graph_mut());
    let (Some(kept), Some(play)) = (&mut handle.graph, play) else {
        return false;
    };
    let before = kept.waits.len();
    kept.waits.retain(|(node, wanted)| {
        let came = wanted == id;
        if came {
            play.set_clip(*node, clip.clone());
        }
        !came
    });
    kept.waits.len() != before
}

/// Sets a parameter of a handle's track, and of its graph if it plays one.
pub(super) fn set(mixer: &mut Animator, handle: &mut Handle, name: String, value: Value) {
    if handle.parameters.get(&name) == Some(&value) {
        return;
    }
    let graph = mixer.track_mut(handle.id).and_then(|t| t.graph_mut());
    if graph.is_some_and(|graph| graph.set_parameter(&name, value.clone())) {
        if let Some(kept) = &mut handle.graph {
            kept.stale = true;
        }
    }
    handle.parameters.insert(name, value);
}

/// Gives the graphs of an `Animator` what their expressions come to now. The tree and
/// the tracks are not borrowed while an expression runs.
pub(super) fn evaluate(shared: &Shared, animator: InstanceId) {
    let mut due = Vec::new();
    if let Some(player) = shared.animation.players.borrow_mut().get_mut(&animator) {
        for handle in &mut player.handles {
            let Some(kept) = &mut handle.graph else {
                continue;
            };
            let changing = kept.formulas.as_ref().is_some_and(|all| all.changing);
            if !kept.stale && !changing {
                continue;
            }
            kept.stale = false;
            let play = player.mixer.track(handle.id).and_then(|t| t.graph());
            let play = play.filter(|play| !play.graph().expressions.is_empty());
            if let (Some(play), Some(formulas)) = (play, kept.formulas.take()) {
                let (graph, parameters) = (play.graph().clone(), play.parameters().clone());
                due.push((handle.id, graph, parameters, formulas));
            }
        }
    }
    if due.is_empty() {
        return;
    }
    let Some(lua) = shared.lua.try_upgrade() else {
        return;
    };
    for (id, graph, parameters, mut formulas) in due {
        let mut wrong = Vec::new();
        let texts = &graph.expressions;
        let values = formulas.run(&lua, shared, texts, &parameters, &mut wrong);
        for wrong in wrong {
            let name = &graph.name;
            shared.emit(OutputLevel::Warn, &format!("{name}: {wrong}"));
        }
        let mut players = shared.animation.players.borrow_mut();
        let Some(player) = players.get_mut(&animator) else {
            return;
        };
        let mut handles = player.handles.iter_mut();
        if let Some(kept) = handles
            .find(|handle| handle.id == id)
            .and_then(|handle| handle.graph.as_mut())
        {
            kept.formulas = Some(formulas);
        }
        let play = player.mixer.track_mut(id).and_then(|t| t.graph_mut());
        match (values, play) {
            (Ok(values), Some(play)) => {
                for (index, value) in values.into_iter().enumerate() {
                    play.set_expression(index, value);
                }
            }
            (Err(error), _) => {
                drop(players);
                shared.report(&error);
            }
            _ => {}
        }
    }
}

/// The parameters of a track's graph with the values they start with.
pub(in crate::playback::animation) fn defaults(
    shared: &Shared,
    track: InstanceId,
) -> BTreeMap<String, Value> {
    let defaults = with_track(shared, track, |mixer, id| {
        let graph = mixer.track(id)?.graph()?.graph().clone();
        Some(graph.defaults.clone())
    });
    defaults.flatten().unwrap_or_default()
}
