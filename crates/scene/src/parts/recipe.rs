//! What a fitted mesh is made of, and what it is called by that. See [fitted
//! parts](super::worn).

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use placewright_core::value::CFrame;

/// What the name of every fitted mesh begins with.
const PREFIX: &str = "fit:";

pub(crate) fn is_fitted(name: &str) -> bool {
    name.starts_with(PREFIX)
}

/// The mesh of a part, and what stretches it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shape {
    pub mesh: Rc<str>,
    pub size: [f32; 3],
    /// The size and the middle a mesh that a script edits had when the part was made.
    pub edited: Option<([f32; 3], [f32; 3])>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CageOf {
    pub mesh: Rc<str>,
    pub origin: CFrame,
}

/// One part of the body, seen from the garment's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LimbOf {
    pub name: Rc<str>,
    pub rest: CFrame,
    pub size: [f32; 3],
    pub shape: Option<Shape>,
    pub cage: Option<CageOf>,
    pub bones: Vec<Rc<str>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayerOf {
    pub at: CFrame,
    pub shape: Shape,
    pub inner: CageOf,
    pub outer: CageOf,
    pub puffiness: f32,
}

/// What a garment is fitted from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Outfit {
    pub limbs: Vec<LimbOf>,
    /// The lowest first.
    pub layers: Vec<LayerOf>,
    /// Which of them it is.
    pub own: usize,
    pub bind: CFrame,
    pub shrink: f32,
    /// As the `WrapLayerAutoSkin` enum numbers it.
    pub auto_skin: u32,
    pub bones: Vec<Rc<str>>,
    /// The fitting maps, in the order of [`MAPS`].
    pub maps: [Option<Rc<str>>; 3],
    pub axes: [[f32; 3]; 3],
    /// `TargetShaping`, which only a garment with maps has.
    pub shaping: f32,
}

/// The properties that name fitting maps.
pub(crate) const MAPS: [&str; 3] = [
    "RotateUniformScaleContent",
    "UniformScaleContent",
    "NonUniformScaleContent",
];

/// What a fitted mesh is made of.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Recipe {
    Worn(Box<Outfit>),
    Reshaped {
        shape: Shape,
        from: CageOf,
        to: CageOf,
    },
    /// The mesh laid out as its cage is, for an image a `WrapTextureTransfer` puts on it.
    Transferred {
        shape: Shape,
        cage: CageOf,
        reference: Option<Rc<str>>,
        /// The bounds of the image. One that is not finite is that of the cage.
        bounds: [[f32; 2]; 2],
        /// How far off the mesh it is, in studs.
        lift: f32,
    },
}

impl Recipe {
    /// The name of what it makes, the same wherever the same is made.
    pub fn name(&self) -> Rc<str> {
        let words = format!("{self:?}");
        let half = |seed: u8| {
            let mut hasher = DefaultHasher::new();
            (seed, &words).hash(&mut hasher);
            hasher.finish()
        };
        format!("{PREFIX}{:016x}{:016x}", half(0), half(1)).into()
    }

    /// The meshes it needs.
    pub fn meshes(&self) -> Vec<&Rc<str>> {
        match self {
            Recipe::Worn(outfit) => {
                let limbs = outfit.limbs.iter().flat_map(|limb| {
                    let shape = limb.shape.iter().map(|shape| &shape.mesh);
                    shape.chain(limb.cage.iter().map(|cage| &cage.mesh))
                });
                let layers = outfit.layers.iter();
                let layers = layers
                    .flat_map(|layer| [&layer.shape.mesh, &layer.inner.mesh, &layer.outer.mesh]);
                limbs.chain(layers).collect()
            }
            Recipe::Reshaped { shape, from, to } => vec![&shape.mesh, &from.mesh, &to.mesh],
            Recipe::Transferred {
                shape,
                cage,
                reference,
                ..
            } => [&shape.mesh, &cage.mesh]
                .into_iter()
                .chain(reference)
                .collect(),
        }
    }

    /// The images it needs.
    pub fn images(&self) -> impl Iterator<Item = &Rc<str>> {
        let maps = match self {
            Recipe::Worn(outfit) => &outfit.maps[..],
            Recipe::Reshaped { .. } | Recipe::Transferred { .. } => &[],
        };
        maps.iter().flatten()
    }
}

/// How far a limb may be from where it was, in studs and as a share, and be taken for
/// where it was.
const STILL: f32 = 1e-3;

impl Recipe {
    /// Takes the places of the last recipe for those that are as good as the same: what
    /// holds two parts as they were is measured, and never twice the same.
    pub fn settle(&mut self, last: &Recipe) {
        let (Recipe::Worn(now), Recipe::Worn(last)) = (self, last) else {
            return;
        };
        let settle = |now: &mut CFrame, last: &CFrame| {
            let numbers = |frame: &CFrame| {
                let turn = frame.rotation.into_iter().flatten();
                turn.chain(frame.position).collect::<Vec<f32>>()
            };
            let both = numbers(now).into_iter().zip(numbers(last));
            if both.into_iter().all(|(a, b)| (a - b).abs() < STILL) {
                *now = *last;
            }
        };
        for (now, last) in now.limbs.iter_mut().zip(&last.limbs) {
            settle(&mut now.rest, &last.rest);
        }
        for (now, last) in now.layers.iter_mut().zip(&last.layers) {
            settle(&mut now.at, &last.at);
        }
        let turned = |axes| CFrame {
            position: [0.0; 3],
            rotation: axes,
        };
        let mut axes = turned(now.axes);
        settle(&mut axes, &turned(last.axes));
        now.axes = axes.rotation;
    }
}
