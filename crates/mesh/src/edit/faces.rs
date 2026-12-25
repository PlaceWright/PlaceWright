//! The faces of a mesh that is edited: making and taking them, what each corner has, and
//! what is next to what.

use std::collections::{HashMap, HashSet};

use super::near::apart;
use super::{EditMesh, Face, Id, Kind, Outcome, MOST_EDITED_TRIANGLES};
use crate::math::{cross, sub};

/// The kinds a corner has one of each of.
const ATTRIBUTES: [Kind; 3] = [Kind::Normal, Kind::Color, Kind::Uv];

fn once(numbers: impl IntoIterator<Item = u32>) -> Vec<u32> {
    let mut seen = HashSet::new();
    let mut numbers: Vec<u32> = numbers.into_iter().collect();
    numbers.retain(|number| seen.insert(*number));
    numbers
}

fn named(kind: Kind, numbers: impl IntoIterator<Item = u32>) -> Vec<Id> {
    numbers.into_iter().map(|n| Id::new(kind, n)).collect()
}

impl EditMesh {
    fn face(&self, id: Id) -> Outcome<(u32, Face)> {
        let number = self.number(id, Kind::Face)?;
        let face = self.faces.get(number).copied();
        Ok((number, face.ok_or("the face is gone")?))
    }

    /// The vertices of a face, which must be three or four and none twice.
    fn corners(&self, ids: &[Id]) -> Outcome<Vec<u32>> {
        if !(3..=4).contains(&ids.len()) {
            return Err("a face has three or four vertices".to_owned());
        }
        let numbers: Outcome<Vec<u32>> = ids
            .iter()
            .map(|id| self.number(*id, Kind::Vertex))
            .collect();
        let numbers = numbers?;
        if once(numbers.iter().copied()).len() < numbers.len() {
            return Err("a face has each of its vertices once".to_owned());
        }
        Ok(numbers)
    }

    fn has_room(&self, triangles: usize) -> Outcome<()> {
        if self.triangles + triangles > MOST_EDITED_TRIANGLES {
            return Err(format!(
                "a mesh has at most {MOST_EDITED_TRIANGLES} triangles"
            ));
        }
        Ok(())
    }

    /// What a new corner at a vertex has: what the vertex has in the first of its faces,
    /// or new attributes if it is in none.
    fn new_corner(&mut self, vertex: u32) -> [u32; 4] {
        let first = self.vertices.get(vertex).and_then(|point| {
            let face = self.faces.get(*point.faces.first()?)?;
            let corner = face.of(Kind::Vertex).iter().position(|v| *v == vertex)?;
            Some(face.ids.map(|of| of[corner]))
        });
        first.unwrap_or_else(|| {
            [
                vertex,
                self.normals.add(None),
                self.colors.add([1.0; 4]),
                self.uvs.add([0.0; 2]),
            ]
        })
    }

    /// Adds a face of three or four vertices, anticlockwise seen from its front.
    pub fn add_face(&mut self, ids: &[Id]) -> Outcome<Id> {
        self.may_change()?;
        let vertices = self.corners(ids)?;
        self.has_room(vertices.len() - 2)?;
        let mut face = Face {
            ids: [[0; 4]; 4],
            corners: vertices.len(),
        };
        for (corner, vertex) in vertices.iter().enumerate() {
            for (kind, number) in self.new_corner(*vertex).into_iter().enumerate() {
                face.ids[kind][corner] = number;
            }
        }
        self.triangles += face.triangles();
        let number = self.faces.add(face);
        self.join(number, &vertices);
        self.moved();
        Ok(Id::new(Kind::Face, number))
    }

    fn join(&mut self, face: u32, vertices: &[u32]) {
        for vertex in vertices {
            if let Some(point) = self.vertices.get_mut(*vertex) {
                point.faces.push(face);
            }
        }
    }

    fn part(&mut self, face: u32, vertices: &[u32]) {
        for vertex in vertices {
            if let Some(point) = self.vertices.get_mut(*vertex) {
                point.faces.retain(|of| *of != face);
            }
        }
    }

    fn take_face(&mut self, number: u32) {
        if let Some(face) = self.faces.remove(number) {
            self.triangles -= face.triangles();
            self.part(number, face.of(Kind::Vertex));
        }
        self.moved();
    }

    /// Removes faces and none of what they had. With one that is not there, none.
    pub fn remove_faces(&mut self, ids: &[Id]) -> Outcome<()> {
        self.may_change()?;
        let numbers: Outcome<Vec<u32>> =
            ids.iter().map(|id| self.number(*id, Kind::Face)).collect();
        for number in once(numbers?) {
            self.take_face(number);
        }
        Ok(())
    }

    /// What the corners of a face have of a kind, in their order.
    pub fn face_ids(&self, face: Id, kind: Kind) -> Outcome<Vec<Id>> {
        corner_kind(kind)?;
        let (_, face) = self.face(face)?;
        Ok(named(kind, face.of(kind).iter().copied()))
    }

    /// Gives the corners of a face others of the kind the ids are of. Vertices may be
    /// three or four, whatever the face had.
    pub fn set_face_ids(&mut self, face: Id, ids: &[Id]) -> Outcome<()> {
        let kind = ids.first().and_then(|id| id.kind());
        self.set_face_ids_of(face, kind.unwrap_or(Kind::Vertex), ids)
    }

    /// The same for ids that must be of a kind.
    pub fn set_face_ids_of(&mut self, face: Id, kind: Kind, ids: &[Id]) -> Outcome<()> {
        self.may_change()?;
        corner_kind(kind)?;
        let (number, mut face) = self.face(face)?;
        if kind == Kind::Vertex {
            let vertices = self.corners(ids)?;
            self.has_room((vertices.len() - 2).saturating_sub(face.triangles()))?;
            self.part(number, face.of(Kind::Vertex));
            self.triangles -= face.triangles();
            for (corner, vertex) in vertices.iter().enumerate().skip(face.corners) {
                let new = self.new_corner(*vertex);
                for kind in ATTRIBUTES {
                    face.ids[kind as usize][corner] = new[kind as usize];
                }
            }
            face.corners = vertices.len();
            face.ids[0][..vertices.len()].copy_from_slice(&vertices);
            self.triangles += face.triangles();
            self.join(number, &vertices);
        } else {
            if ids.len() != face.corners {
                return Err(format!("the face has {} corners", face.corners));
            }
            for (corner, id) in ids.iter().enumerate() {
                face.ids[kind as usize][corner] = self.number(*id, kind)?;
            }
        }
        self.faces.set(number, face);
        self.moved();
        Ok(())
    }

    fn corner(&self, vertex: Id, face: Id) -> Outcome<(u32, Face, usize)> {
        let vertex = self.number(vertex, Kind::Vertex)?;
        let (number, face) = self.face(face)?;
        let corner = face.of(Kind::Vertex).iter().position(|v| *v == vertex);
        let corner = corner.ok_or("the vertex is not a corner of the face")?;
        Ok((number, face, corner))
    }

    /// What one corner has of a kind.
    pub fn corner_id(&self, vertex: Id, face: Id, kind: Kind) -> Outcome<Id> {
        attribute_kind(kind)?;
        let (_, face, corner) = self.corner(vertex, face)?;
        Ok(Id::new(kind, face.ids[kind as usize][corner]))
    }

    /// Gives one corner another of the kind the id must be of.
    pub fn set_corner_id(&mut self, vertex: Id, face: Id, kind: Kind, id: Id) -> Outcome<()> {
        self.may_change()?;
        attribute_kind(kind)?;
        let (number, mut face, corner) = self.corner(vertex, face)?;
        face.ids[kind as usize][corner] = self.number(id, kind)?;
        self.faces.set(number, face);
        self.moved();
        Ok(())
    }

    // ----- What has what -----

    /// The faces with a vertex or an attribute at one of their corners.
    pub fn faces_with(&self, id: Id) -> Outcome<Vec<Id>> {
        let kind = id.kind().unwrap_or(Kind::Face);
        corner_kind(kind)?;
        let number = self.number(id, kind)?;
        if kind == Kind::Vertex {
            let point = self.vertices.get(number);
            let faces = point.map(|point| point.faces.clone()).unwrap_or_default();
            return Ok(named(Kind::Face, faces));
        }
        let with = self
            .faces
            .iter()
            .filter(|(_, face)| face.of(kind).contains(&number));
        Ok(named(Kind::Face, with.map(|(number, _)| number)))
    }

    /// The vertices of a face, or those with an attribute at one of their corners.
    pub fn vertices_with(&self, id: Id) -> Outcome<Vec<Id>> {
        let kind = id.kind().unwrap_or(Kind::Vertex);
        if kind == Kind::Face {
            return self.face_ids(id, Kind::Vertex);
        }
        attribute_kind(kind)?;
        let number = self.number(id, kind)?;
        let with = self.faces.values().flat_map(|face| {
            let corners = face.of(Kind::Vertex).iter().zip(face.of(kind));
            corners.filter(|(_, of)| **of == number).map(|(v, _)| *v)
        });
        Ok(named(Kind::Vertex, once(with)))
    }

    /// The faces of a vertex, or what they have of a kind there.
    pub fn vertex_ids(&self, vertex: Id, kind: Kind) -> Outcome<Vec<Id>> {
        let number = self.number(vertex, Kind::Vertex)?;
        if kind == Kind::Face {
            return self.faces_with(vertex);
        }
        attribute_kind(kind)?;
        let faces = self.vertices.get(number).map(|point| &point.faces);
        let faces = faces
            .into_iter()
            .flatten()
            .filter_map(|n| self.faces.get(*n));
        let of = faces.filter_map(|face| {
            let corner = face.of(Kind::Vertex).iter().position(|v| *v == number)?;
            Some(face.ids[kind as usize][corner])
        });
        Ok(named(kind, once(of)))
    }

    /// The faces that share an edge with one.
    pub fn adjacent_faces(&self, id: Id) -> Outcome<Vec<Id>> {
        let (own, face) = self.face(id)?;
        let mut shared: Vec<(u32, usize)> = Vec::new();
        for vertex in face.of(Kind::Vertex) {
            let faces = self.vertices.get(*vertex).map(|point| &point.faces);
            for other in faces.into_iter().flatten().filter(|other| **other != own) {
                match shared.iter_mut().find(|(face, _)| face == other) {
                    Some((_, corners)) => *corners += 1,
                    None => shared.push((*other, 1)),
                }
            }
        }
        let beside = shared.into_iter().filter(|(_, corners)| *corners > 1);
        Ok(named(Kind::Face, beside.map(|(face, _)| face)))
    }

    /// The vertices an edge of a face leads to from one.
    pub fn adjacent_vertices(&self, id: Id) -> Outcome<Vec<Id>> {
        let number = self.number(id, Kind::Vertex)?;
        let faces = self.vertices.get(number).map(|point| &point.faces);
        let faces = faces
            .into_iter()
            .flatten()
            .filter_map(|n| self.faces.get(*n));
        let beside = faces.flat_map(|face| {
            let corners = face.of(Kind::Vertex);
            let at = corners.iter().position(|v| *v == number).unwrap_or(0);
            let count = corners.len();
            [corners[(at + count - 1) % count], corners[(at + 1) % count]]
        });
        Ok(named(Kind::Vertex, once(beside)))
    }

    // ----- The whole of it -----

    /// Removes every vertex and attribute no face has, and gives their ids.
    pub fn remove_unused(&mut self) -> Outcome<Vec<Id>> {
        self.may_change()?;
        let mut used: [HashSet<u32>; 4] = Default::default();
        for face in self.faces.values() {
            for (used, ids) in used.iter_mut().zip(&face.ids) {
                used.extend(&ids[..face.corners]);
            }
        }
        let mut gone = Vec::new();
        for kind in [Kind::Vertex, Kind::Normal, Kind::Uv, Kind::Color] {
            for id in self.ids(kind) {
                let number = id.0 as u32;
                if used[kind as usize].contains(&number) {
                    continue;
                }
                match kind {
                    Kind::Vertex => drop(self.vertices.remove(number)),
                    Kind::Normal => drop(self.normals.remove(number)),
                    Kind::Color => drop(self.colors.remove(number)),
                    _ => drop(self.uvs.remove(number)),
                }
                gone.push(id);
            }
        }
        Ok(gone)
    }

    /// Makes one of vertices no further apart than `within`, each corner keeping its
    /// attributes. A face left with fewer than three corners goes. Gives each vertex
    /// that went with the one it became.
    pub fn merge_vertices(&mut self, within: f32) -> Outcome<Vec<(Id, Id)>> {
        self.may_change()?;
        let within = f64::from(within.max(0.0));
        let within = if within.is_finite() { within } else { f64::MAX };
        // Any two that touch are in cells beside each other.
        let cell = within.max(1e-6);
        let mut kept: HashMap<[i64; 3], Vec<(u32, [f32; 3])>> = HashMap::new();
        let mut became: HashMap<u32, u32> = HashMap::new();
        for (number, point) in self.vertices.iter() {
            let own = point.at.map(|n| (f64::from(n) / cell).floor() as i64);
            let beside = (0..27).map(|n| {
                let step = [n % 3 - 1, n / 3 % 3 - 1, n / 9 - 1];
                [0, 1, 2].map(|i| own[i].saturating_add(step[i]))
            });
            let near = |(_, at): &&(u32, [f32; 3])| {
                let apart = [0, 1, 2].map(|i| f64::from(at[i]) - f64::from(point.at[i]));
                apart.iter().map(|n| n * n).sum::<f64>().sqrt() <= within
            };
            let first = beside
                .filter_map(|cell| kept.get(&cell)?.iter().find(near))
                .min_by_key(|(n, _)| *n);
            match first {
                Some((first, _)) => drop(became.insert(number, *first)),
                None => kept.entry(own).or_default().push((number, point.at)),
            }
        }
        let touched: Vec<(u32, Face)> = self
            .faces
            .iter()
            .filter(|(_, face)| face.of(Kind::Vertex).iter().any(|v| became.contains_key(v)))
            .map(|(number, face)| (number, *face))
            .collect();
        for (number, face) in touched {
            self.part(number, face.of(Kind::Vertex));
            let mut merged = Face { corners: 0, ..face };
            for corner in 0..face.corners {
                let mut ids = face.ids.map(|of| of[corner]);
                ids[0] = became.get(&ids[0]).copied().unwrap_or(ids[0]);
                if merged.of(Kind::Vertex).contains(&ids[0]) {
                    continue;
                }
                for (kind, id) in ids.into_iter().enumerate() {
                    merged.ids[kind][merged.corners] = id;
                }
                merged.corners += 1;
            }
            self.triangles -= face.triangles();
            if merged.corners < 3 {
                self.faces.remove(number);
                continue;
            }
            self.triangles += merged.triangles();
            self.join(number, merged.of(Kind::Vertex));
            self.faces.set(number, merged);
        }
        let mut gone: Vec<(u32, u32)> = became.into_iter().collect();
        gone.sort_unstable();
        for (number, _) in &gone {
            self.vertices.remove(*number);
        }
        self.moved();
        let id = |number| Id::new(Kind::Vertex, number);
        Ok(gone
            .into_iter()
            .map(|(old, new)| (id(old), id(new)))
            .collect())
    }

    /// Makes two triangles of every face of four corners.
    pub fn triangulate(&mut self) -> Outcome<()> {
        self.may_change()?;
        let wide: Vec<(u32, Face)> = self
            .faces
            .iter()
            .filter(|(_, face)| face.corners == 4)
            .map(|(number, face)| (number, *face))
            .collect();
        for (number, face) in wide {
            self.take_face(number);
            for corners in self.parted(&face) {
                let half = Face {
                    ids: face.ids.map(|of| {
                        let [a, b, c] = corners.map(|corner| of[corner]);
                        [a, b, c, 0]
                    }),
                    corners: 3,
                };
                self.triangles += 1;
                let number = self.faces.add(half);
                self.join(number, half.of(Kind::Vertex));
            }
        }
        Ok(())
    }

    pub(super) fn at(&self, vertex: u32) -> [f32; 3] {
        self.vertices.get(vertex).map_or([0.0; 3], |point| point.at)
    }

    /// The triangles a face is drawn as, by its corners: one of four is parted along the
    /// shorter way across.
    pub(super) fn parted(&self, face: &Face) -> Vec<[usize; 3]> {
        if face.corners == 3 {
            return vec![[0, 1, 2]];
        }
        let [a, b, c, d] = face.ids[0].map(|vertex| self.at(vertex));
        if apart(a, c) <= apart(b, d) {
            vec![[0, 1, 2], [0, 2, 3]]
        } else {
            vec![[0, 1, 3], [1, 2, 3]]
        }
    }

    /// A normal that is not given: across all its faces, the larger ones the more.
    pub(super) fn worked_out(&self, normal: u32) -> [f32; 3] {
        let mut worked = self.worked.borrow_mut();
        let worked = worked.get_or_insert_with(|| {
            let mut sums: HashMap<u32, [f32; 3]> = HashMap::new();
            for face in self.faces.values() {
                let at = |corner: usize| self.at(face.ids[0][corner]);
                // Across both ways over it, which for three corners are two of its sides.
                let last = face.corners - 1;
                let (over, other) = match face.corners {
                    3 => (sub(at(1), at(0)), sub(at(2), at(0))),
                    _ => (sub(at(2), at(0)), sub(at(last), at(1))),
                };
                let across = cross(over, other);
                for normal in once(face.of(Kind::Normal).iter().copied()) {
                    let sum = sums.entry(normal).or_default();
                    *sum = [0, 1, 2].map(|i| sum[i] + across[i]);
                }
            }
            sums
        });
        crate::math::unit(worked.get(&normal).copied().unwrap_or_default())
    }
}

/// Fails for a kind the corners of faces do not have.
fn corner_kind(kind: Kind) -> Outcome<()> {
    if matches!(kind, Kind::Face | Kind::Bone) {
        return Err(format!("the corner of a face has no {}", kind.name()));
    }
    Ok(())
}

/// Fails for a kind that is no attribute of a corner.
fn attribute_kind(kind: Kind) -> Outcome<()> {
    if ATTRIBUTES.contains(&kind) {
        return Ok(());
    }
    Err(format!("a {} is not an attribute", kind.name()))
}
