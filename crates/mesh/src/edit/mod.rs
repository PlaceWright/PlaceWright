//! A mesh taken apart so that it can be changed: what a script edits through an
//! `EditableMesh`, as [the public
//! reference](https://create.roblox.com/docs/reference/engine/classes/EditableMesh) has
//! it.
//!
//! A vertex joins faces and has one place. What else a corner of a face has, its normal,
//! its colour and its image coordinates, is an attribute of its own, which any number of
//! corners share. Everything goes by an id that stays while other things come and go.

mod bones;
mod convert;
mod faces;
mod facs;
pub(crate) mod near;
mod slots;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use slots::Slots;

use crate::Frame;

pub use bones::NewBone;
pub use near::Spot;

/// The most vertices and triangles a mesh is edited with. A face of four corners counts
/// as two triangles.
pub const MOST_EDITED_VERTICES: usize = 60_000;
pub const MOST_EDITED_TRIANGLES: usize = 20_000;

/// What an id names, in the order of Roblox's `MeshAttribute`, with bones after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Vertex,
    Normal,
    Color,
    Uv,
    Face,
    Bone,
}

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Vertex,
        Kind::Normal,
        Kind::Color,
        Kind::Uv,
        Kind::Face,
        Kind::Bone,
    ];

    fn name(self) -> &'static str {
        ["vertex", "normal", "color", "UV", "face", "bone"][self as usize]
    }
}

/// Names one thing of one mesh: what it is above, its number, from 1, below. A script
/// holds it as a whole number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

const NUMBER_BITS: u32 = 32;

impl Id {
    fn new(kind: Kind, number: u32) -> Id {
        Id((kind as u64 + 1) << NUMBER_BITS | u64::from(number))
    }

    /// What it names and its number, if it is the id of anything.
    fn parts(self) -> Option<(Kind, u32)> {
        let kind = (self.0 >> NUMBER_BITS).checked_sub(1)?;
        let kind = *Kind::ALL.get(usize::try_from(kind).ok()?)?;
        Some((kind, self.0 as u32))
    }

    pub fn kind(self) -> Option<Kind> {
        self.parts().map(|(kind, _)| kind)
    }

    /// The id in words, as `v12` or `f3`.
    pub fn told(self) -> String {
        match self.parts() {
            Some((kind, number)) => format!("{}{number}", kind.name()[..1].to_lowercase()),
            None => "invalid".to_owned(),
        }
    }
}

/// Why something cannot be done to a mesh, for whoever asked.
pub type Outcome<T> = Result<T, String>;

/// What a vertex or an attribute is set to or reads as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Given {
    /// Where a vertex is, or a normal.
    Vector([f32; 3]),
    Uv([f32; 2]),
    Color([f32; 3]),
    /// How solid a colour is, 0 to 1.
    Alpha(f32),
    /// A normal that follows from the faces round it.
    Auto,
}

#[derive(Clone, Debug, Default)]
struct Point {
    at: [f32; 3],
    /// The faces it is a corner of, each once.
    faces: Vec<u32>,
    bones: Vec<u32>,
    weights: Vec<f32>,
}

/// A face of three or four corners, anticlockwise seen from its front.
#[derive(Clone, Copy, Debug)]
struct Face {
    /// For each of the first four kinds, the number of what each corner has.
    ids: [[u32; 4]; 4],
    corners: usize,
}

impl Face {
    fn of(&self, kind: Kind) -> &[u32] {
        &self.ids[kind as usize][..self.corners]
    }

    /// How many triangles it counts as.
    fn triangles(&self) -> usize {
        self.corners - 2
    }
}

#[derive(Clone, Debug, Default)]
pub struct EditMesh {
    fixed: bool,
    vertices: Slots<Point>,
    /// `None` for one worked out from its faces.
    normals: Slots<Option<[f32; 3]>>,
    /// Red, green, blue and how solid.
    colors: Slots<[f32; 4]>,
    uvs: Slots<[f32; 2]>,
    faces: Slots<Face>,
    bones: Slots<bones::EditBone>,
    /// The poses of a face, by their controls: for each bone, by its number, where it
    /// goes from where it rests.
    face: BTreeMap<Vec<u8>, Vec<(u32, Frame)>>,
    triangles: usize,
    /// The normals worked out from the faces, until something moves.
    worked: RefCell<Option<HashMap<u32, [f32; 3]>>>,
}

fn finite<const N: usize>(numbers: [f32; N]) -> Outcome<[f32; N]> {
    if numbers.iter().all(|n| n.is_finite()) {
        Ok(numbers)
    } else {
        Err("a value must be finite".to_owned())
    }
}

impl EditMesh {
    /// Whether nothing may be added to it or taken from it.
    pub fn is_fixed(&self) -> bool {
        self.fixed
    }

    pub fn set_fixed(&mut self, fixed: bool) {
        self.fixed = fixed;
    }

    fn may_change(&self) -> Outcome<()> {
        if self.fixed {
            return Err("nothing can be added to or removed from a fixed-size mesh".to_owned());
        }
        Ok(())
    }

    fn moved(&mut self) {
        *self.worked.get_mut() = None;
    }

    fn has(&self, kind: Kind, number: u32) -> bool {
        match kind {
            Kind::Vertex => self.vertices.get(number).is_some(),
            Kind::Normal => self.normals.get(number).is_some(),
            Kind::Color => self.colors.get(number).is_some(),
            Kind::Uv => self.uvs.get(number).is_some(),
            Kind::Face => self.faces.get(number).is_some(),
            Kind::Bone => self.bones.get(number).is_some(),
        }
    }

    /// The number of a thing of one kind, which must be there.
    fn number(&self, id: Id, kind: Kind) -> Outcome<u32> {
        let found = id.parts().filter(|(of, number)| {
            let is = *of == kind;
            is && self.has(kind, *number)
        });
        let wrong = || format!("{} is not a {} id of this mesh", id.told(), kind.name());
        found.map(|(_, number)| number).ok_or_else(wrong)
    }

    /// Every id of a kind, in the order they were made.
    pub fn ids(&self, kind: Kind) -> Vec<Id> {
        let of = |numbers: Vec<u32>| numbers.into_iter().map(|n| Id::new(kind, n)).collect();
        of(match kind {
            Kind::Vertex => self.vertices.numbers().collect(),
            Kind::Normal => self.normals.numbers().collect(),
            Kind::Color => self.colors.numbers().collect(),
            Kind::Uv => self.uvs.numbers().collect(),
            Kind::Face => self.faces.numbers().collect(),
            Kind::Bone => self.bones.numbers().collect(),
        })
    }

    // ----- What each vertex and attribute is -----

    pub fn add_vertex(&mut self, at: [f32; 3]) -> Outcome<Id> {
        self.may_change()?;
        let at = finite(at)?;
        if self.vertices.len() >= MOST_EDITED_VERTICES {
            return Err(format!(
                "a mesh has at most {MOST_EDITED_VERTICES} vertices"
            ));
        }
        let point = Point {
            at,
            ..Point::default()
        };
        Ok(Id::new(Kind::Vertex, self.vertices.add(point)))
    }

    /// Adds a normal, worked out from its faces if it is not given.
    pub fn add_normal(&mut self, normal: Option<[f32; 3]>) -> Outcome<Id> {
        self.may_add()?;
        let normal = normal.map(finite).transpose()?;
        self.moved();
        Ok(Id::new(Kind::Normal, self.normals.add(normal)))
    }

    pub fn add_color(&mut self, [r, g, b]: [f32; 3], alpha: f32) -> Outcome<Id> {
        self.may_add()?;
        let color = finite([r, g, b, alpha])?;
        Ok(Id::new(Kind::Color, self.colors.add(color)))
    }

    pub fn add_uv(&mut self, uv: [f32; 2]) -> Outcome<Id> {
        self.may_add()?;
        Ok(Id::new(Kind::Uv, self.uvs.add(finite(uv)?)))
    }

    /// Whether another attribute may be made: there is no use for more of a kind than
    /// there can be corners.
    fn may_add(&self) -> Outcome<()> {
        self.may_change()?;
        let most = self
            .normals
            .len()
            .max(self.colors.len())
            .max(self.uvs.len());
        if most >= MOST_EDITED_TRIANGLES * 6 {
            return Err("the mesh has too many attributes".to_owned());
        }
        Ok(())
    }

    /// What a vertex, a normal, a colour or image coordinates are.
    pub fn value(&self, id: Id) -> Outcome<Given> {
        let wrong = || format!("{} has no value in this mesh", id.told());
        let (kind, n) = id.parts().ok_or_else(wrong)?;
        let found = match kind {
            Kind::Vertex => self.vertices.get(n).map(|point| Given::Vector(point.at)),
            Kind::Normal => self
                .normals
                .get(n)
                .map(|given| Given::Vector(given.unwrap_or_else(|| self.worked_out(n)))),
            Kind::Color => self
                .colors
                .get(n)
                .map(|[r, g, b, _]| Given::Color([*r, *g, *b])),
            Kind::Uv => self.uvs.get(n).map(|uv| Given::Uv(*uv)),
            Kind::Face | Kind::Bone => None,
        };
        found.ok_or_else(wrong)
    }

    /// How solid a colour is.
    pub fn alpha(&self, id: Id) -> Outcome<f32> {
        let n = self.number(id, Kind::Color)?;
        Ok(self.colors.get(n).map_or(1.0, |color| color[3]))
    }

    pub fn set_value(&mut self, id: Id, given: Given) -> Outcome<()> {
        let kind = id.kind().unwrap_or(Kind::Bone);
        let n = self.number(id, kind)?;
        match (kind, given) {
            (Kind::Vertex, Given::Vector(at)) => {
                let at = finite(at)?;
                if let Some(point) = self.vertices.get_mut(n) {
                    point.at = at;
                }
                self.moved();
            }
            (Kind::Normal, Given::Vector(normal)) => {
                let normal = finite(normal)?;
                self.normals.set(n, Some(normal));
            }
            (Kind::Normal, Given::Auto) => {
                self.normals.set(n, None);
                self.moved();
            }
            (Kind::Color, Given::Color(color)) => {
                let color = finite(color)?;
                if let Some(old) = self.colors.get_mut(n) {
                    old[..3].copy_from_slice(&color);
                }
            }
            (Kind::Color, Given::Alpha(alpha)) => {
                let [alpha] = finite([alpha])?;
                if let Some(old) = self.colors.get_mut(n) {
                    old[3] = alpha;
                }
            }
            (Kind::Uv, Given::Uv(uv)) => self.uvs.set(n, finite(uv)?),
            _ => return Err(format!("a {} cannot be set to that", kind.name())),
        }
        Ok(())
    }

    /// The middle and the size of the box round its vertices.
    pub fn extents(&self) -> ([f32; 3], [f32; 3]) {
        let mut points = self.vertices.values().map(|point| point.at);
        let Some(first) = points.next() else {
            return ([0.0; 3], [0.0; 3]);
        };
        let (low, high) = points.fold((first, first), |(low, high), at| {
            (
                [0, 1, 2].map(|i| at[i].min(low[i])),
                [0, 1, 2].map(|i| at[i].max(high[i])),
            )
        });
        (
            [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0),
            [0, 1, 2].map(|i| high[i] - low[i]),
        )
    }

    /// Empties it.
    pub fn clear(&mut self) -> Outcome<()> {
        self.may_change()?;
        self.vertices.clear();
        self.normals.clear();
        self.colors.clear();
        self.uvs.clear();
        self.faces.clear();
        self.bones.clear();
        self.face.clear();
        self.triangles = 0;
        self.moved();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
