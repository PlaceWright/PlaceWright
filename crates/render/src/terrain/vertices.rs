//! The corners of terrain's triangles as the device takes them.

use crate::terrain::{TerrainTriangles, TERRAIN_MATERIALS};

/// Bytes in one corner as the device takes it: the place as three floats, the normal
/// as three signed bytes and a fourth for how far the corner is outside its own chunk,
/// and four bytes: the materials of the triangle's three corners, each with which
/// [`face`] of it the corner shows in the top two bits, and which of the three this is
/// with the chunk's level over it.
pub(crate) const TERRAIN_VERTEX_BYTES: usize = 20;

/// The least a corner faces up to show its material's top image: a slope of 66 degrees.
const TOP_FROM: f32 = 0.4;

/// The most it faces up, or the least down, to show the bottom's.
const BOTTOM_FROM: f32 = -0.6;

/// Which of its material's images a corner shows, by how far up the ground faces at it:
/// 0 the sides', 1 the top's, 2 the bottom's. A corner has one whole, as it has a
/// material, so on a slope near the bound whole corners change, not every pixel a
/// little. Both bounds are those that part Studio's corners on ramps of every slope.
fn face(up: f32) -> u8 {
    if up >= TOP_FROM {
        1
    } else if up > BOTTOM_FROM {
        0
    } else {
        2
    }
}

/// How many studs a chunk of terrain spans, as the terrain's grid has it.
pub(crate) const TERRAIN_CHUNK_STUDS: f32 = 128.0;

/// The studs that the fourth byte of a corner's normal, at its largest, says the
/// corner is outside its own chunk.
pub(crate) const OUTSIDE_STUDS: f32 = 64.0;

/// Triangles as the corners the device draws, three for each triangle and none shared,
/// so each can carry all three of its triangle's materials.
#[cfg(test)]
pub(crate) fn vertices(triangles: &TerrainTriangles) -> Vec<u8> {
    let mut out = Vec::new();
    vertices_into(triangles, [0; 3], 0, &mut out);
    out
}

/// [`vertices`] of a chunk at a place among chunks and of a level of detail, into a
/// buffer kept for it, emptied first. Each corner of a chunk with less detail says
/// how far it is outside the chunk, in studs, or how far inside as a negative; each
/// corner of a full mesh says it is well inside.
pub(crate) fn vertices_into(
    triangles: &TerrainTriangles,
    at: [i32; 3],
    level: u8,
    out: &mut Vec<u8>,
) {
    out.clear();
    out.reserve(triangles.indices.len() * TERRAIN_VERTEX_BYTES);
    let snorm = |v: f32| ((v.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8;
    let low = at.map(|c| c as f32 * TERRAIN_CHUNK_STUDS);
    let outside = |p: [f32; 3]| -> f32 {
        if level == 0 {
            return -OUTSIDE_STUDS;
        }
        (0..3)
            .map(|a| (low[a] - p[a]).max(p[a] - low[a] - TERRAIN_CHUNK_STUDS))
            .fold(f32::MIN, f32::max)
    };
    let level = level.min(3) << 2;
    for (triangle, corners) in triangles.indices.chunks_exact(3).enumerate() {
        let own = triangles
            .triangle_materials
            .get(triangle)
            .copied()
            .unwrap_or(0);
        let shown = |corner: u32| {
            let corner = corner as usize;
            let up = triangles
                .ups
                .get(corner)
                .copied()
                .or_else(|| triangles.normals.get(corner).map(|n| n[1]))
                .unwrap_or(1.0);
            let m = triangles.materials.get(corner).copied().unwrap_or(own);
            let m = if usize::from(m) < TERRAIN_MATERIALS {
                m
            } else {
                own
            };
            (m & 63) | face(up) << 6
        };
        let materials = [shown(corners[0]), shown(corners[1]), shown(corners[2])];
        for (which, &corner) in corners.iter().enumerate() {
            let position = triangles
                .positions
                .get(corner as usize)
                .copied()
                .unwrap_or_default();
            let normal = triangles
                .normals
                .get(corner as usize)
                .copied()
                .unwrap_or([0.0, 1.0, 0.0]);
            for value in position {
                out.extend_from_slice(&value.to_le_bytes());
            }
            out.extend_from_slice(&[
                snorm(normal[0]),
                snorm(normal[1]),
                snorm(normal[2]),
                snorm(outside(position) / OUTSIDE_STUDS),
            ]);
            out.extend_from_slice(&[
                materials[0],
                materials[1],
                materials[2],
                which as u8 | level,
            ]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::mesh::one_triangle;

    #[test]
    fn each_corner_carries_its_triangles_three_materials_and_which_it_is() {
        let bytes = vertices(&one_triangle());
        assert_eq!(bytes.len(), 3 * TERRAIN_VERTEX_BYTES);
        for which in 0..3 {
            let corner = &bytes[which * TERRAIN_VERTEX_BYTES..][..TERRAIN_VERTEX_BYTES];
            // A corner with no terrain material takes the triangle's.
            // The first faces up, so it shows the top's image; the others the sides'.
            assert_eq!(&corner[16..], &[1 << 6, 3, 16, which as u8]);
        }
        let second = &bytes[TERRAIN_VERTEX_BYTES..];
        assert_eq!(f32::from_le_bytes(second[0..4].try_into().unwrap()), 1.0);
        // A full mesh's corner is well inside its chunk.
        assert_eq!(&second[12..16], &[127, 0, 0, 129]);
        let third = &bytes[2 * TERRAIN_VERTEX_BYTES..];
        assert_eq!(f32::from_le_bytes(third[8..12].try_into().unwrap()), 3.0);
        assert_eq!(third[14] as i8, -127);
    }

    #[test]
    fn a_corner_shows_the_image_of_the_way_the_ground_faces_there() {
        // Studio changes at a slope of 66 degrees, and at 53 from facing straight down.
        let at = |slope: f32| face(slope.to_radians().cos());
        assert_eq!([0.0, 45.0, 66.0].map(at), [1; 3]);
        assert_eq!([67.0, 90.0, 126.0].map(at), [0; 3]);
        assert_eq!([127.5, 180.0].map(at), [2; 2]);
        // On ground lit flat, by the way its corner faces, not its triangle.
        let mut flat = one_triangle();
        flat.ups = vec![0.1, 0.9, -0.9];
        let bytes = vertices(&flat);
        let faces = [16, 17, 18].map(|i| bytes[i] >> 6);
        assert_eq!(faces, [0, 1, 2]);
    }

    #[test]
    fn a_corner_of_less_detail_says_how_far_outside_its_chunk_it_is() {
        // The chunk at [1, 0, 0] spans 128 to 256 studs along X; at level 2.
        let mut triangles = one_triangle();
        triangles.positions = vec![[130.0, 64.0, 10.0], [96.0, 64.0, 10.0], [200.0, 64.0, 10.0]];
        let mut bytes = Vec::new();
        vertices_into(&triangles, [1, 0, 0], 2, &mut bytes);
        let corner = |i: usize| &bytes[i * TERRAIN_VERTEX_BYTES..][..TERRAIN_VERTEX_BYTES];
        let outside = |i: usize| f32::from(corner(i)[15] as i8) / 127.0 * OUTSIDE_STUDS;
        // 2 studs inside, 32 outside, and 10 inside: the nearest side counts.
        assert!((outside(0) + 2.0).abs() < 0.5, "{}", outside(0));
        assert!((outside(1) - 32.0).abs() < 0.5, "{}", outside(1));
        assert!((outside(2) + 10.0).abs() < 0.5, "{}", outside(2));
        // The level rides over which corner it is.
        assert_eq!(corner(1)[19], 1 | 2 << 2);
    }
}
