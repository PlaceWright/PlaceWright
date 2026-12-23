//! Reads an animation saved from Roblox Studio, a `KeyframeSequence` or a
//! `CurveAnimation` in a model file, into a [`Clip`].
//!
//! The first animation in the file, in file order, is the one read. What its instances
//! say is in [`placewright_rig::read_clip`], which reads one a script holds the same way.

use std::fmt;
use std::rc::Rc;

use placewright_classdata::attributes;
use placewright_core::{ClassDb, DataModel, InstanceId};
use placewright_replication::snapshot;
use placewright_rig::{find_animation, graph, read_clip, Clip, ClipReport};

use crate::{detect, load_model, Error, Format};

/// The asset id and the file that a program's `--animation <id>=<file>` gives, from
/// what follows the flag, or how to write it.
pub fn animation_flag(given: Option<&String>) -> Result<(&str, &str), &'static str> {
    given
        .and_then(|pair| pair.split_once('='))
        .ok_or("`--animation` needs <id>=<file>, such as rbxassetid://1=walk.rbxm")
}

/// An animation file that could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnimationError {
    /// The bytes are neither a binary nor an XML model file.
    UnknownFormat,
    /// The file is damaged.
    Malformed {
        /// The format it claims to be in.
        format: Format,
        /// What the reader reported.
        message: String,
    },
    /// The file holds no animation.
    NoAnimation,
    /// The animation has no keyframe, or no curve with a key.
    NoKeyframes,
    /// It is an animation graph that cannot be played, for the reason given.
    Graph(String),
}

impl fmt::Display for AnimationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnimationError::UnknownFormat => {
                write!(f, "not a model file: it is neither binary nor XML")
            }
            AnimationError::Malformed { format, message } => {
                let format = match format {
                    Format::Binary => "binary",
                    Format::Xml => "XML",
                };
                write!(f, "malformed {format} model file: {message}")
            }
            AnimationError::NoAnimation => {
                write!(f, "the file holds no KeyframeSequence or CurveAnimation")
            }
            AnimationError::NoKeyframes => write!(f, "the animation has no keyframe"),
            AnimationError::Graph(why) => {
                write!(f, "the animation graph cannot be played: {why}")
            }
        }
    }
}

impl std::error::Error for AnimationError {}

impl From<Error> for AnimationError {
    fn from(error: Error) -> AnimationError {
        match error {
            Error::UnknownFormat => AnimationError::UnknownFormat,
            Error::Malformed { format, message } => AnimationError::Malformed { format, message },
            // No instance of a file is one the tree refuses but for a damaged file's.
            Error::Tree(error) => AnimationError::Malformed {
                format: Format::Binary,
                message: error.to_string(),
            },
        }
    }
}

/// An animation file: the instances it holds, and the clip they stand for.
pub struct AnimationFile {
    /// The tree the file was read into.
    pub model: DataModel,
    /// The `KeyframeSequence`, `CurveAnimation` or `AnimationGraphDefinition` in it.
    pub instance: InstanceId,
    /// What it plays. A graph's is empty: it plays those [`clips`](Self::clips) names.
    pub clip: Clip,
    /// What the clip leaves out of it.
    pub report: ClipReport,
}

impl AnimationFile {
    /// The ids of the animations a graph in it plays.
    pub fn clips(&self) -> Vec<Rc<str>> {
        let named = graph::clips_named(&self.model, self.instance, &attributes).into_iter();
        named.map(|(_, id)| id).collect()
    }
}

/// Reads an animation file, binary or XML, with the instances it holds.
pub fn read_animation_file(
    bytes: &[u8],
    classes: &Rc<ClassDb>,
) -> Result<AnimationFile, AnimationError> {
    let (model, holder, _) = load_model(bytes, classes)?;
    let instance = find_animation(&model, holder).ok_or(AnimationError::NoAnimation)?;
    let (clip, report) = read_clip(&model, instance);
    let keyframes = model.children(instance).unwrap_or_default();
    let has_keyframe = keyframes.iter().any(|id| model.read(*id).is("Keyframe"));
    let is_graph = model.read(instance).is(graph::GRAPH_CLASS);
    if is_graph {
        graph::read_graph(&model, instance, &attributes).map_err(AnimationError::Graph)?;
    } else if clip.is_empty() && clip.markers.is_empty() && !has_keyframe {
        return Err(AnimationError::NoKeyframes);
    }
    Ok(AnimationFile {
        model,
        instance,
        clip,
        report,
    })
}

/// Reads an animation file, binary or XML, into a clip.
pub fn read_animation(bytes: &[u8]) -> Result<Clip, AnimationError> {
    let classes = Rc::new(placewright_classdata::class_db());
    read_animation_file(bytes, &classes).map(|file| file.clip)
}

/// Reads an animation file, and gives the ids of the animations it plays when it is an
/// animation graph.
pub fn read_animation_names(bytes: &[u8]) -> Result<Vec<String>, AnimationError> {
    let classes = Rc::new(placewright_classdata::class_db());
    let clips = read_animation_file(bytes, &classes)?.clips();
    Ok(clips.iter().map(|id| id.to_string()).collect())
}

/// An animation file as a game's pack holds it: its animation's instances, alone in a
/// tree, as a baked place's are. `placewright_simulation::animations` reads it.
pub fn pack_animation(bytes: &[u8]) -> Result<Vec<u8>, AnimationError> {
    let classes = Rc::new(placewright_classdata::class_db());
    let file = read_animation_file(bytes, &classes)?;
    let mut alone = DataModel::new(classes);
    let holder = alone
        .create_service("ReplicatedStorage")
        .map_err(Error::Tree)?;
    let copy = alone
        .copy_from(&file.model, file.instance)
        .map_err(Error::Tree)?;
    alone.set_parent(copy, Some(holder)).map_err(Error::Tree)?;
    let encode_other = Some(placewright_classdata::wire::encode_other as _);
    snapshot::write_whole(&mut alone, encode_other).map_err(|error| AnimationError::Malformed {
        format: detect(bytes).unwrap_or(Format::Binary),
        message: error.to_string(),
    })
}
