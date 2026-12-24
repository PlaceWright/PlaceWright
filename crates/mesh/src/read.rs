//! The versions of the file and how each lays its parts out.

use crate::bytes::{float, whole, Reader};
use crate::{draco, Bone, FacePose, Frame, Mesh, MeshError, Vertex, MOST_TRIANGLES, MOST_VERTICES};

/// The most levels of detail taken from a file; the usual has four.
const MOST_LEVELS: usize = 16;

/// Reads a mesh file of any version from 1.00 to 7.00.
pub fn read(bytes: &[u8]) -> Result<Mesh, MeshError> {
    let line = bytes
        .iter()
        .take(16)
        .position(|b| *b == b'\n')
        .ok_or(MeshError::NotAMesh)?;
    let version = std::str::from_utf8(&bytes[..line])
        .ok()
        .and_then(|line| line.trim_end().strip_prefix("version "))
        .ok_or(MeshError::NotAMesh)?;
    let rest = &bytes[line + 1..];
    let parts = match version {
        "1.00" => text(rest, 0.5)?,
        "1.01" => text(rest, 1.0)?,
        "2.00" => sized(&mut Reader::new(rest), false)?,
        "3.00" | "3.01" => sized(&mut Reader::new(rest), true)?,
        "4.00" | "4.01" | "5.00" => skeletal(&mut Reader::new(rest))?,
        "6.00" | "7.00" => chunks(&mut Reader::new(rest))?,
        other => return Err(MeshError::Unknown(format!("version {other:.8}"))),
    };
    parts.finish()
}

/// What a file holds, before it is checked and joined up.
#[derive(Default)]
struct Parts {
    vertices: Vec<Vertex>,
    triangles: Vec<[u32; 3]>,
    /// Where each level of detail's triangles begin, the fullest first, and where the
    /// last ends.
    levels: Vec<u32>,
    skin: Skin,
    face: Vec<FacePose>,
}

type Influence = ([u8; 4], [u8; 4]);

#[derive(Default)]
struct Skin {
    /// For each vertex, four places in its subset's bones and each one's share.
    influences: Vec<Influence>,
    /// Each bone, with where its name starts among the names.
    bones: Vec<(usize, u16, Frame)>,
    names: Vec<u8>,
    /// A run of vertices, from where and how many, and the bones they may name.
    subsets: Vec<(u32, u32, Vec<u16>)>,
}

impl Parts {
    /// Parts the fullest level of detail's triangles from those of the lesser ones,
    /// which follow them and which it gives, the fullest first.
    fn part_levels(&mut self) -> Vec<Vec<[u32; 3]>> {
        let count = self.triangles.len();
        // A table that says nothing, as one of nothing but noughts, is not heeded.
        let sound = |ends: &[u32]| ends[0] < ends[1] && ends[1] as usize <= count;
        let mut runs: Vec<&[u32]> = self.levels.windows(2).take_while(|e| sound(e)).collect();
        runs.truncate(MOST_LEVELS);
        let cut = |ends: &&[u32]| self.triangles[ends[0] as usize..ends[1] as usize].to_vec();
        let mut levels = runs.iter().map(cut).collect::<Vec<_>>().into_iter();
        if let Some(full) = levels.next() {
            self.triangles = full;
        }
        levels.collect()
    }

    fn finish(mut self) -> Result<Mesh, MeshError> {
        let count = self.vertices.len() as u32;
        if self.triangles.iter().flatten().any(|v| *v >= count) {
            return Err(MeshError::Damaged("a triangle has a vertex it does not"));
        }
        let lesser = self.part_levels();
        let mut vertices = self.vertices;
        for vertex in &mut vertices {
            let numbers = vertex.position.iter().chain(&vertex.uv);
            if numbers.chain(&vertex.normal).any(|n| !n.is_finite()) {
                return Err(MeshError::Damaged("a vertex is nowhere"));
            }
            vertex.normal = unit(vertex.normal);
        }
        let (bones, weights) = self.skin.join(vertices.len())?;
        Ok(Mesh {
            vertices,
            triangles: self.triangles,
            lesser,
            bones,
            weights,
            face: self.face,
        })
    }
}

type Weights = Vec<[(u16, f32); 4]>;

impl Skin {
    fn join(self, vertices: usize) -> Result<(Vec<Bone>, Weights), MeshError> {
        if self.bones.is_empty() || self.influences.len() != vertices {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut bones = Vec::with_capacity(self.bones.len());
        for (index, (name, parent, rest)) in self.bones.into_iter().enumerate() {
            let parent = match usize::from(parent) {
                0xffff => None,
                parent if parent < index => Some(parent),
                _ => return Err(MeshError::Damaged("a bone comes before its parent")),
            };
            let name = self.names.get(name..).unwrap_or_default();
            let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
            bones.push(Bone {
                name: String::from_utf8_lossy(&name[..end]).into_owned(),
                parent,
                rest,
            });
        }
        // A vertex no subset covers is moved by nothing but the first bone.
        let mut weights: Weights = vec![[(0, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)]; vertices];
        for (from, count, named) in &self.subsets {
            let from = *from as usize;
            let run = from..from.saturating_add(*count as usize);
            let (Some(weights), Some(influences)) =
                (weights.get_mut(run.clone()), self.influences.get(run))
            else {
                return Err(MeshError::Damaged("a subset has vertices it does not"));
            };
            for (weights, (places, shares)) in weights.iter_mut().zip(influences) {
                let whole: u32 = shares.iter().map(|share| u32::from(*share)).sum();
                if whole == 0 {
                    continue;
                }
                for slot in 0..4 {
                    let bone = match shares[slot] {
                        0 => 0,
                        _ => *named
                            .get(usize::from(places[slot]))
                            .filter(|bone| usize::from(**bone) < bones.len())
                            .ok_or(MeshError::Damaged("a vertex hangs from no bone"))?,
                    };
                    weights[slot] = (bone, f32::from(shares[slot]) / whole as f32);
                }
            }
        }
        Ok((bones, weights))
    }
}

/// A vector of length 1 the same way, or up when it has none.
pub(crate) fn unit(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length.is_normal() {
        v.map(|n| n / length)
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// Version 1: numbers in brackets, a position, a normal and image coordinates for each
/// corner of each triangle.
fn text(bytes: &[u8], scale: f32) -> Result<Parts, MeshError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| MeshError::Damaged("it should be text and is not"))?;
    let (count, data) = text.split_once('\n').ok_or(MeshError::Short)?;
    let count: usize = count
        .trim()
        .parse()
        .map_err(|_| MeshError::Damaged("it does not say how many triangles it has"))?;
    if count > MOST_TRIANGLES || count * 3 > MOST_VERTICES {
        return Err(MeshError::TooLarge);
    }
    let mut numbers = data
        .split(['[', ']', ','])
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(|word| {
            word.parse::<f32>()
                .map_err(|_| MeshError::Damaged("one of its numbers is none"))
        });
    let mut three = || -> Result<[f32; 3], MeshError> {
        let mut next = || numbers.next().ok_or(MeshError::Short)?;
        Ok([next()?, next()?, next()?])
    };
    let mut parts = Parts::default();
    for triangle in 0..count as u32 {
        for _ in 0..3 {
            let (position, normal, uv) = (three()?, three()?, three()?);
            parts.vertices.push(Vertex {
                position: position.map(|n| n * scale),
                normal,
                // This version counts from the image's bottom.
                uv: [uv[0], 1.0 - uv[1]],
                color: [255; 4],
            });
        }
        parts
            .triangles
            .push([0, 1, 2].map(|corner| triangle * 3 + corner));
    }
    Ok(parts)
}

fn vertices(r: &mut Reader, count: usize, size: usize) -> Result<Vec<Vertex>, MeshError> {
    if count > MOST_VERTICES {
        return Err(MeshError::TooLarge);
    }
    let three = |v: &[u8], at: usize| [float(v, at), float(v, at + 4), float(v, at + 8)];
    Ok(r.items(count, size)?
        .map(|v| Vertex {
            position: three(v, 0),
            normal: three(v, 12),
            uv: [float(v, 24), float(v, 28)],
            // Four bytes of tangent come between. What they hold is not always along
            // the image, so none is read.
            color: match v.get(36..40) {
                Some(color) => [color[0], color[1], color[2], color[3]],
                None => [255; 4],
            },
        })
        .collect())
}

fn triangles(r: &mut Reader, count: usize) -> Result<Vec<[u32; 3]>, MeshError> {
    if count > MOST_TRIANGLES {
        return Err(MeshError::TooLarge);
    }
    Ok(r.items(count, 12)?
        .map(|t| [whole(t, 0), whole(t, 4), whole(t, 8)])
        .collect())
}

fn levels(r: &mut Reader, count: usize) -> Result<Vec<u32>, MeshError> {
    Ok(r.items(count, 4)?.map(|b| whole(b, 0)).collect())
}

/// A header that gives its own size, and the bytes of it after that.
fn header<'b>(r: &mut Reader<'b>) -> Result<Reader<'b>, MeshError> {
    let size = usize::from(r.u16()?);
    let rest = size.checked_sub(2).ok_or(MeshError::Short)?;
    Ok(Reader::new(r.take(rest)?))
}

/// Versions 2 and 3: a header with the size of a vertex, then vertices and triangles,
/// and in version 3 the levels of detail.
fn sized(r: &mut Reader, detailed: bool) -> Result<Parts, MeshError> {
    let h = &mut header(r)?;
    let (vertex, triangle) = (usize::from(h.u8()?), h.u8()?);
    if !(36..=64).contains(&vertex) || triangle != 12 {
        return Err(MeshError::Unknown(
            "vertices or triangles of another size".into(),
        ));
    }
    let level_count = if detailed {
        let _size = h.u16()?;
        usize::from(h.u16()?)
    } else {
        0
    };
    let (vertex_count, triangle_count) = (h.count()?, h.count()?);
    Ok(Parts {
        vertices: vertices(r, vertex_count, vertex)?,
        triangles: triangles(r, triangle_count)?,
        levels: levels(r, level_count)?,
        ..Parts::default()
    })
}

/// Versions 4 and 5: as version 3, with a skeleton. What version 5 adds, how a face
/// moves, comes last and is not read: no public page says how it is laid out but one
/// that was worked out by reverse engineering. A mesh that a script made has its face
/// there in a layout of [our own](crate::face::read).
fn skeletal(r: &mut Reader) -> Result<Parts, MeshError> {
    let h = &mut header(r)?;
    let _how_simplified = h.u16()?;
    let (vertex_count, triangle_count) = (h.count()?, h.count()?);
    let (level_count, bone_count) = (usize::from(h.u16()?), usize::from(h.u16()?));
    let (name_size, subset_count) = (h.count()?, usize::from(h.u16()?));

    let mut parts = Parts {
        vertices: vertices(r, vertex_count, 40)?,
        ..Parts::default()
    };
    if bone_count > 0 {
        parts.skin.influences = influences(r, vertex_count)?;
    }
    parts.triangles = triangles(r, triangle_count)?;
    parts.levels = levels(r, level_count)?;
    parts.skin.bones = bones(r, bone_count)?;
    parts.skin.names = r.take(name_size)?.to_vec();
    parts.skin.subsets = subsets(r, subset_count)?;
    parts.face = crate::face::read(r, bone_count)?;
    Ok(parts)
}

/// Versions 6 and 7: named chunks, one after another to the end. One not known is
/// passed over.
fn chunks(r: &mut Reader) -> Result<Parts, MeshError> {
    let mut parts = Parts::default();
    let mut found = false;
    while r.left() > 0 {
        let name = r.take(8)?;
        let (version, size) = (r.u32()?, r.count()?);
        let c = &mut Reader::new(r.take(size)?);
        match (name, version) {
            (b"COREMESH", 1) => {
                let count = c.count()?;
                parts.vertices = vertices(c, count, 40)?;
                let count = c.count()?;
                parts.triangles = triangles(c, count)?;
                found = true;
            }
            (b"COREMESH", 2) => {
                let size = c.count()?;
                (parts.vertices, parts.triangles) = compressed(c.take(size)?)?;
                found = true;
            }
            (b"COREMESH", other) => {
                return Err(MeshError::Unknown(format!("core mesh version {other}")))
            }
            (b"LODS\0\0\0\0", 1) => {
                let _how_simplified = (c.u16()?, c.u8()?);
                let count = c.count()?;
                parts.levels = levels(c, count)?;
            }
            (b"SKINNING", 1) => {
                let count = c.count()?;
                parts.skin.influences = influences(c, count)?;
                let count = c.count()?;
                parts.skin.bones = bones(c, count)?;
                let count = c.count()?;
                parts.skin.names = c.take(count)?.to_vec();
                let count = c.count()?;
                parts.skin.subsets = subsets(c, count)?;
            }
            _ => {}
        }
    }
    if !found {
        return Err(MeshError::Short);
    }
    Ok(parts)
}

/// The vertices and triangles of a Draco part. Its attributes are told by their ids.
fn compressed(bytes: &[u8]) -> Result<(Vec<Vertex>, Vec<[u32; 3]>), MeshError> {
    let decoded = draco::decode(bytes)?;
    let mut vertices = vec![
        Vertex {
            color: [255; 4],
            ..Vertex::default()
        };
        decoded.points
    ];
    let mut placed = decoded.points == 0;
    for attribute in &decoded.attributes {
        let points = vertices
            .iter_mut()
            .zip(attribute.values.chunks_exact(attribute.width));
        match (attribute.id, attribute.width) {
            (0, 3) => {
                placed = true;
                points.for_each(|(v, n)| v.position = [n[0], n[1], n[2]]);
            }
            (1, 3) => points.for_each(|(v, n)| v.normal = [n[0], n[1], n[2]]),
            (2, 2) => points.for_each(|(v, n)| v.uv = [n[0], n[1]]),
            (4, 4) => points.for_each(|(v, n)| v.color = [0, 1, 2, 3].map(|c| n[c] as u8)),
            _ => {}
        }
    }
    if !placed {
        return Err(MeshError::Damaged("its vertices have no positions"));
    }
    Ok((vertices, decoded.triangles))
}

fn influences(r: &mut Reader, count: usize) -> Result<Vec<Influence>, MeshError> {
    Ok(r.items(count, 8)?
        .map(|b| ([b[0], b[1], b[2], b[3]], [b[4], b[5], b[6], b[7]]))
        .collect())
}

fn bones(r: &mut Reader, count: usize) -> Result<Vec<(usize, u16, Frame)>, MeshError> {
    r.items(count, 60)?
        .map(|b| {
            // The parent at less detail and how far the bone reaches come between.
            let row = |at: usize| [float(b, at), float(b, at + 4), float(b, at + 8)];
            let rest = Frame {
                rotation: [row(12), row(24), row(36)],
                position: row(48),
            };
            if !rest.is_finite() {
                return Err(MeshError::Damaged("a bone is nowhere"));
            }
            Ok((whole(b, 0) as usize, u16::from_le_bytes([b[4], b[5]]), rest))
        })
        .collect()
}

fn subsets(r: &mut Reader, count: usize) -> Result<Vec<(u32, u32, Vec<u16>)>, MeshError> {
    Ok(r.items(count, 72)?
        .map(|b| {
            let named = (whole(b, 16) as usize).min(26);
            let bones = b[20..]
                .chunks_exact(2)
                .take(named)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            (whole(b, 8), whole(b, 12), bones)
        })
        .collect())
}
