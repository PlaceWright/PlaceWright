//! Turns a [`Frame`] into the instances and draw calls the graphics device runs.
//!
//! Nothing here touches the device, so it is tested without one.
//!
//! Every draw uses the mesh of its block's shape. A block is the whole mesh under a
//! white image; a surface is one face of the same mesh under its own image, placed by
//! the very same arithmetic so the two lie at the same depth.

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use crate::models::model_painter::Stand;
use crate::parts::material::has_pattern;
use crate::parts::mesh::meshes;
use crate::{Block, Color, Face, Frame, Material, Placing, Shape, Surface, Tiling, Transform};

/// Floats in one corner of the mesh: a position and a normal.
pub(crate) const VERTEX_FLOATS: usize = 6;
/// Corners in one face of the mesh: two triangles.
pub(crate) const FACE_VERTICES: u32 = 6;
/// Floats in one instance: nine groups of four.
pub(crate) const INSTANCE_FLOATS: usize = 36;

/// The block's mesh: a cube one unit long each way about the origin, six corners a
/// face, the faces in the order of [`Face::ALL`], wound anticlockwise seen from outside.
pub(crate) fn block_mesh() -> Vec<f32> {
    let mut mesh = Vec::with_capacity(Face::ALL.len() * FACE_VERTICES as usize * VERTEX_FLOATS);
    for face in Face::ALL {
        let (n, r, d) = (face.normal(), face.u_axis(), face.v_axis());
        // A corner so many steps right and down of the face's middle.
        let corner = |right: f32, down: f32| {
            [
                0.5 * (n[0] + right * r[0] + down * d[0]),
                0.5 * (n[1] + right * r[1] + down * d[1]),
                0.5 * (n[2] + right * r[2] + down * d[2]),
            ]
        };
        let (top_left, top_right) = (corner(-1.0, -1.0), corner(1.0, -1.0));
        let (bottom_left, bottom_right) = (corner(-1.0, 1.0), corner(1.0, 1.0));
        for position in [
            bottom_left,
            bottom_right,
            top_right,
            bottom_left,
            top_right,
            top_left,
        ] {
            mesh.extend_from_slice(&position);
            mesh.extend_from_slice(&n);
        }
    }
    mesh
}

/// Where an image falls on a face of a block of the given size.
///
/// Returns two rows of four numbers. For a point on the face, given in studs from the
/// block's centre along its own axes, the image coordinate across is the first row's
/// first three numbers times the point, plus the fourth; the coordinate down is the
/// same with the second row. 0 is the image's left or top edge and 1 its right or
/// bottom; a repeated image carries on past 1.
///
/// `None` if the face has no area or the tile no size.
pub fn placed_rows(
    face: Face,
    size: [f32; 3],
    tiling: Tiling,
    placing: &Placing,
) -> Option<[[f32; 4]; 2]> {
    let [across, down] = uv_rows(face, size, tiling)?;
    if *placing == Placing::default() {
        return Some([across, down]);
    }
    // An image turned clockwise is read from where the point was before the turn.
    let (sin, cos) = placing.turn.to_radians().sin_cos();
    let turned = [[cos, sin], [-sin, cos]];
    let mut out = [[0.0_f32; 4]; 2];
    for (which, [a, b]) in turned.into_iter().enumerate() {
        for i in 0..4 {
            out[which][i] = (a * across[i] + b * down[i]) * placing.scale[which];
        }
        let middle = 0.5 - 0.5 * (a + b);
        out[which][3] += middle * placing.scale[which] + placing.offset[which];
    }
    let known = out.iter().flatten().all(|n| n.is_finite());
    known.then_some(out)
}

/// [`placed_rows`] of an image that is not moved.
pub fn uv_rows(face: Face, size: [f32; 3], tiling: Tiling) -> Option<[[f32; 4]; 2]> {
    let row = |axis: [f32; 3], which: usize| {
        // How far the face runs along this axis.
        let extent = (axis[0] * size[0] + axis[1] * size[1] + axis[2] * size[2]).abs();
        if !(extent.is_finite() && extent > 0.0) {
            return None;
        }
        let (scale, offset) = match tiling {
            Tiling::Stretch => (1.0 / extent, 0.5),
            Tiling::Repeat {
                studs_per_tile,
                offset_studs,
            } => {
                let tile = studs_per_tile[which];
                if !(tile.is_finite() && tile > 0.0) {
                    return None;
                }
                // Whole tiles make no difference, and small numbers keep their detail.
                let offset = (extent / 2.0 + offset_studs[which]) / tile;
                (1.0 / tile, offset - offset.floor())
            }
        };
        Some([axis[0] * scale, axis[1] * scale, axis[2] * scale, offset])
    };
    Some([row(face.u_axis(), 0)?, row(face.v_axis(), 1)?])
}

/// One sRGB channel as a linear value.
pub(crate) fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// A block's material and the finish of its six faces as one whole number, small
/// enough for a 32-bit float to hold exactly: the material in the low six bits, then
/// three bits for each face in the order of [`Face::ALL`].
pub(crate) fn look(block: &Block) -> u32 {
    let mut packed = block.material.number();
    for (face, finish) in block.finish.iter().enumerate() {
        packed |= finish.number() << (6 + 3 * face as u32);
    }
    packed
}

/// One call to the device: some corners of the mesh, for a run of instances, under
/// one image.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draw {
    /// The image, or `None` for plain white.
    pub image: Option<Rc<str>>,
    pub vertices: Range<u32>,
    pub instances: Range<u32>,
    /// Whether what is drawn hides what is drawn behind it later.
    pub writes_depth: bool,
    /// Whether a block of a material with a pattern is among those drawn.
    pub patterned: bool,
    /// The place among the frame's blocks of the one whose custom mesh is drawn here,
    /// in place of all the above.
    pub model: Option<usize>,
}

/// The instances and the draws of one frame, in the order to run them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    pub instances: Vec<f32>,
    pub draws: Vec<Draw>,
    /// The instances that cast shadows, each drawn whole.
    pub casters: Range<u32>,
    /// The corners and the instances of those that cast shadows and are not drawn
    /// solid, one entry for each shape.
    pub faded: Vec<(Range<u32>, Range<u32>)>,
    /// Where the draws of what can be seen through begin: the water goes before them.
    pub clear_from: usize,
}

impl Plan {
    /// The draws that fill a shadow map: the corners and the instances of each.
    pub fn shadow_draws(&self) -> impl Iterator<Item = (Range<u32>, Range<u32>)> + '_ {
        let solid = self
            .draws
            .iter()
            .filter(|draw| draw.writes_depth)
            .map(|draw| {
                let end = draw.instances.end.min(self.casters.end);
                (draw.vertices.clone(), draw.instances.start..end)
            })
            .filter(|(_, instances)| !instances.is_empty());
        self.faded.iter().cloned().chain(solid)
    }
}

impl Plan {
    pub(crate) fn count(&self) -> u32 {
        (self.instances.len() / INSTANCE_FLOATS) as u32
    }

    /// Adds an instance. `over` is the colour of the solid block a surface lies on, or
    /// `None` for a block itself or a surface on a block that can be seen through.
    fn push(
        &mut self,
        block: &Block,
        color: Color,
        alpha: f32,
        uv: [[f32; 4]; 2],
        over: Option<Color>,
    ) {
        let Transform { position, rotation } = block.transform;
        for (axis, length) in block.size.iter().enumerate() {
            self.instances.extend_from_slice(&[
                rotation[0][axis],
                rotation[1][axis],
                rotation[2][axis],
                *length,
            ]);
        }
        self.instances.extend_from_slice(&position);
        self.instances.push(look(block) as f32);
        self.instances.extend_from_slice(&color.linear());
        self.instances.push(alpha);
        self.instances.extend_from_slice(&uv[0]);
        self.instances.extend_from_slice(&uv[1]);
        self.instances.extend_from_slice(&match over {
            Some(under) => {
                let [r, g, b] = under.linear();
                [r, g, b, 1.0]
            }
            None => [0.0; 4],
        });
        // The radius a bevelled block's edges are rounded with; no other shape has one.
        let shortest = block.size.iter().fold(f32::INFINITY, |a, b| a.min(*b));
        let round = match block.shape {
            Shape::Bevelled => block.bevel.clamp(0.0, shortest / 2.0),
            _ => 0.0,
        };
        let mirrors = block.reflectance.clamp(0.0, 1.0);
        self.instances
            .extend_from_slice(&[round, 0.0, mirrors, 0.0]);
    }

    pub(crate) fn push_block(&mut self, block: &Block) {
        self.push(
            block,
            block.color,
            1.0 - block.transparency.clamp(0.0, 1.0),
            [[0.0; 4]; 2],
            None,
        );
    }
}

/// How visible something of the given transparency is; `None` if it cannot be seen.
fn alpha(transparency: f32) -> Option<f32> {
    let alpha = 1.0 - transparency;
    (alpha > 0.0).then_some(alpha.min(1.0))
}

/// A surface that can be drawn.
pub(crate) struct Laid<'a> {
    pub surface: &'a Surface,
    /// How visible it is.
    pub alpha: f32,
    /// Where its image falls.
    pub uv: [[f32; 4]; 2],
    /// How many others lie under it on its face.
    pub above: u32,
}

/// The surfaces of a block that can be drawn, those that lie under others first. `size`
/// is what their faces are of.
pub(crate) fn drawable<'a>(
    block: &'a Block,
    size: [f32; 3],
    has_image: &dyn Fn(&'a Surface) -> bool,
) -> Vec<Laid<'a>> {
    let mut laid: Vec<Laid> = block
        .surfaces
        .iter()
        .filter_map(|surface| {
            Some(Laid {
                surface,
                alpha: alpha(surface.transparency)?,
                uv: placed_rows(surface.face, size, surface.tiling, &surface.placing)?,
                above: 0,
            })
        })
        .filter(|laid| has_image(laid.surface))
        .collect();
    laid.sort_by_key(|laid| laid.surface.order);
    let mut on = [0; 6];
    for laid in &mut laid {
        let under = &mut on[laid.surface.face.index()];
        laid.above = *under;
        *under += 1;
    }
    laid
}

/// Whether a frame has a block to draw with a pattern, which needs the patterned
/// pipelines; `stand` as [`plan`] takes it.
pub(crate) fn has_patterned(frame: &Frame, stand: &dyn Fn(&Block) -> Stand) -> bool {
    frame
        .blocks
        .iter()
        .any(|block| has_pattern(block.material) && stand(block) == Stand::Block)
}

/// Plans a frame. `has_image` says whether the renderer holds an image of that name;
/// a surface naming any other is left out. `stand` says which blocks a custom mesh is
/// drawn in place of: of those only the ones that can be seen through are planned, in
/// their place among the others that can.
///
/// The blocks that cast shadows come first among the instances, as [`Plan::casters`]:
/// those that are faded for this player, which only the shadow maps draw as solid, and
/// then the solid ones.
///
/// The order is: every solid block, in one draw for each shape among those that cast
/// shadows and one for each among the rest; the surfaces on solid blocks, one draw for
/// each image, shape and face; then each block that can be seen through, farthest
/// from the camera first, followed by its own surfaces.
pub(crate) fn plan(
    frame: &Frame,
    has_image: &dyn Fn(&str) -> bool,
    stand: &dyn Fn(&Block) -> Stand,
) -> Plan {
    let mut plan = Plan::default();
    let sized = |block: &&Block| {
        block
            .size
            .iter()
            .all(|side| side.is_finite() && *side > 0.0)
    };
    let (mut solid, clear): (Vec<&Block>, Vec<&Block>) = frame
        .blocks
        .iter()
        .filter(sized)
        .filter(|block| stand(block) == Stand::Block)
        .partition(|block| block.transparency <= 0.0 && block.material != Material::ForceField);
    let meshes = meshes();
    // Those that cast shadows first, and those of one shape together; otherwise in
    // the order given.
    solid.sort_by_key(|block| (!block.cast_shadow, block.shape));
    let mut faded: Vec<&Block> = clear.iter().copied().filter(|b| b.casts_faded()).collect();
    faded.sort_by_key(|block| block.shape);
    for same in faded.chunk_by(|a, b| a.shape == b.shape) {
        let start = plan.count();
        for block in same {
            plan.push_block(block);
        }
        plan.faded
            .push((meshes.whole(same[0].shape), start..plan.count()));
    }

    for same in solid.chunk_by(|a, b| a.shape == b.shape) {
        let start = plan.count();
        for block in same {
            plan.push_block(block);
        }
        plan.draws.push(Draw {
            image: None,
            vertices: meshes.whole(same[0].shape),
            instances: start..plan.count(),
            writes_depth: true,
            patterned: same.iter().any(|block| has_pattern(block.material)),
            model: None,
        });
    }
    let casters = solid.iter().filter(|block| block.cast_shadow).count();
    plan.casters = 0..(faded.len() + casters) as u32;

    let has = |surface: &Surface| has_image(&surface.image);
    type Group<'a> = Vec<(&'a Block, Laid<'a>)>;
    let mut groups: BTreeMap<(u32, Rc<str>, Shape, Face), Group> = BTreeMap::new();
    for block in solid.iter().copied() {
        for laid in drawable(block, block.size, &has) {
            let surface = laid.surface;
            groups
                .entry((laid.above, surface.image.clone(), block.shape, surface.face))
                .or_default()
                .push((block, laid));
        }
    }
    for ((above, image, shape, face), group) in groups {
        let start = plan.count();
        let patterned = group.iter().any(|(block, _)| has_pattern(block.material));
        for (block, laid) in group {
            // What lies on another image is mixed into that and not into the block.
            let under = (above == 0).then_some(block.color);
            plan.push(block, laid.surface.tint, laid.alpha, laid.uv, under);
        }
        plan.draws.push(Draw {
            image: Some(image),
            vertices: meshes.face(shape, face),
            instances: start..plan.count(),
            writes_depth: false,
            patterned,
            model: None,
        });
    }

    plan.clear_from = plan.draws.len();
    let eye = frame.camera.seen_from();
    let distance = |block: &Block| {
        let p = block.transform.position;
        (p[0] - eye[0]).powi(2) + (p[1] - eye[1]).powi(2) + (p[2] - eye[2]).powi(2)
    };
    let mut clear: Vec<(f32, &Block, Option<usize>)> =
        clear.into_iter().map(|b| (distance(b), b, None)).collect();
    clear.extend(frame.blocks.iter().enumerate().filter_map(|(at, block)| {
        let seen_through = block.transparency > 0.0 || block.material == Material::ForceField;
        let shown = alpha(block.transparency).is_some() || !block.surfaces.is_empty();
        (seen_through && shown && stand(block) == Stand::Model)
            .then(|| (distance(block), block, Some(at)))
    }));
    clear.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, block, model) in clear {
        if model.is_some() {
            plan.draws.push(Draw {
                image: None,
                vertices: 0..0,
                instances: 0..0,
                writes_depth: false,
                patterned: false,
                model,
            });
            continue;
        }
        let patterned = has_pattern(block.material);
        if alpha(block.transparency).is_some() {
            let start = plan.count();
            plan.push_block(block);
            plan.draws.push(Draw {
                image: None,
                vertices: meshes.whole(block.shape),
                instances: start..plan.count(),
                writes_depth: false,
                patterned,
                model: None,
            });
        }
        for laid in drawable(block, block.size, &has) {
            let surface = laid.surface;
            let start = plan.count();
            plan.push(block, surface.tint, laid.alpha, laid.uv, None);
            plan.draws.push(Draw {
                image: Some(surface.image.clone()),
                vertices: meshes.face(block.shape, surface.face),
                instances: start..plan.count(),
                writes_depth: false,
                patterned,
                model: None,
            });
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Finish, Material};

    /// The plan of a frame none of whose blocks shows a custom mesh.
    fn plan(frame: &Frame, has_image: &dyn Fn(&str) -> bool) -> Plan {
        super::plan(frame, has_image, &|_| Stand::Block)
    }

    fn block(z: f32, transparency: f32, surfaces: Vec<Surface>) -> Block {
        Block {
            transform: Transform::at([0.0, 0.0, z]),
            size: [4.0, 1.0, 2.0],
            shape: Shape::Block,
            bevel: 0.0,
            color: Color::new(1.0, 0.5, 0.0),
            transparency,
            cast_shadow: true,
            faded_here: false,
            material: Material::Plastic,
            reflectance: 0.0,
            finish: [Finish::Smooth; 6],
            surfaces,
            model: None,
        }
    }

    fn surface(image: &str, face: Face) -> Surface {
        Surface {
            face,
            image: image.into(),
            tiling: Tiling::Stretch,
            tint: Color::WHITE,
            transparency: 0.0,
            placing: Placing::default(),
            order: 0,
            maps: None,
            pixelated: false,
        }
    }

    fn frame(blocks: Vec<Block>) -> Frame {
        Frame {
            clear: Color::WHITE,
            camera: Camera::default(),
            lighting: crate::Lighting::default(),
            blocks,
            highlights: Vec::new(),
            vignette: None,
            effects: None,
            adorns: Vec::new(),
            post: Default::default(),
            gui: Vec::new(),
            viewports: Vec::new(),
            pointer: None,
            terrain: None,
            time: 0.0,
        }
    }

    fn at(rows: [[f32; 4]; 2], point: [f32; 3]) -> [f32; 2] {
        rows.map(|r| r[0] * point[0] + r[1] * point[1] + r[2] * point[2] + r[3])
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    #[test]
    fn a_frame_needs_patterns_once_a_block_with_one_is_drawn() {
        let block_of = |material| Block {
            material,
            ..block(0.0, 0.0, vec![])
        };
        let plastic = frame(vec![block_of(Material::Plastic), block_of(Material::Neon)]);
        assert!(!has_patterned(&plastic, &|_| Stand::Block));
        let brick = frame(vec![block_of(Material::Plastic), block_of(Material::Brick)]);
        assert!(has_patterned(&brick, &|_| Stand::Block));
        // The needs are those of the draws.
        for frame in [&plastic, &brick] {
            let drawn = plan(frame, &|_| false)
                .draws
                .iter()
                .any(|draw| draw.patterned);
            assert_eq!(drawn, has_patterned(frame, &|_| Stand::Block));
        }
        // A custom mesh in the brick block's place has pipelines of its own.
        assert!(!has_patterned(&brick, &|_| Stand::Model));
    }

    #[test]
    fn the_mesh_has_six_faces_wound_outwards() {
        let mesh = block_mesh();
        assert_eq!(mesh.len(), 36 * VERTEX_FLOATS);
        for triangle in mesh.chunks(3 * VERTEX_FLOATS) {
            let p = |i: usize| [triangle[i * 6], triangle[i * 6 + 1], triangle[i * 6 + 2]];
            let (a, b, c) = (p(0), p(1), p(2));
            let (ab, ac) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let cross = [
                ab[1] * ac[2] - ab[2] * ac[1],
                ab[2] * ac[0] - ab[0] * ac[2],
                ab[0] * ac[1] - ab[1] * ac[0],
            ];
            // Anticlockwise from outside: the winding's normal is the face's.
            assert_eq!(cross, [triangle[3], triangle[4], triangle[5]]);
        }
    }

    #[test]
    fn a_stretched_image_fills_the_face() {
        let size = [12.0, 1.0, 8.0];
        let rows = uv_rows(Face::Top, size, Tiling::Stretch).unwrap();
        // Seen from above with -Z at the top: the top left corner is -X, -Z.
        assert!(close(at(rows, [-6.0, 0.5, -4.0]), [0.0, 0.0]));
        assert!(close(at(rows, [6.0, 0.5, 4.0]), [1.0, 1.0]));
        assert!(close(at(rows, [0.0, 0.5, 0.0]), [0.5, 0.5]));
    }

    #[test]
    fn a_side_face_has_the_top_of_the_image_at_the_top() {
        let rows = uv_rows(Face::Front, [4.0, 2.0, 6.0], Tiling::Stretch).unwrap();
        // Seen from the front, the block's +X is on the left.
        assert!(close(at(rows, [2.0, 1.0, -3.0]), [0.0, 0.0]));
        assert!(close(at(rows, [-2.0, -1.0, -3.0]), [1.0, 1.0]));
    }

    #[test]
    fn a_tile_keeps_its_size_whatever_the_size_of_the_face() {
        let tiling = Tiling::Repeat {
            studs_per_tile: [8.0, 4.0],
            offset_studs: [0.0, 0.0],
        };
        for size in [[2048.0, 16.0, 2048.0], [24.0, 1.0, 12.0]] {
            let rows = uv_rows(Face::Top, size, tiling).unwrap();
            let here = at(rows, [1.0, 0.0, 1.0]);
            let there = at(rows, [9.0, 0.0, 5.0]);
            assert!(close([there[0] - here[0], there[1] - here[1]], [1.0, 1.0]));
        }
    }

    #[test]
    fn tiles_start_at_the_top_left_corner() {
        let tiling = Tiling::Repeat {
            studs_per_tile: [8.0, 8.0],
            offset_studs: [0.0, 0.0],
        };
        // 20 studs is two and a half tiles: the corner is a tile's edge, the middle is
        // a quarter of the way into one.
        let rows = uv_rows(Face::Top, [20.0, 1.0, 20.0], tiling).unwrap();
        let corner = at(rows, [-10.0, 0.5, -10.0]);
        assert!(close([corner[0].fract(), corner[1].fract()], [0.0, 0.0]));
        let middle = at(rows, [0.0, 0.5, 0.0]);
        assert!(close([middle[0].fract(), middle[1].fract()], [0.25, 0.25]));
    }

    #[test]
    fn an_offset_moves_the_tiles() {
        let tiling = |offset| Tiling::Repeat {
            studs_per_tile: [8.0, 8.0],
            offset_studs: [offset, 0.0],
        };
        let plain = uv_rows(Face::Top, [16.0, 1.0, 16.0], tiling(0.0)).unwrap();
        let moved = uv_rows(Face::Top, [16.0, 1.0, 16.0], tiling(2.0)).unwrap();
        let point = [1.0, 0.5, 1.0];
        assert!(close(
            [at(moved, point)[0] - at(plain, point)[0], 0.0],
            [0.25, 0.0]
        ));
        assert_eq!(at(moved, point)[1], at(plain, point)[1]);
    }

    #[test]
    fn a_tile_or_face_of_no_size_gives_nothing() {
        let tiling = Tiling::Repeat {
            studs_per_tile: [0.0, 8.0],
            offset_studs: [0.0, 0.0],
        };
        assert!(uv_rows(Face::Top, [4.0, 1.0, 4.0], tiling).is_none());
        assert!(uv_rows(Face::Top, [0.0, 1.0, 4.0], Tiling::Stretch).is_none());
    }

    #[test]
    fn solid_blocks_share_one_draw() {
        let plan = plan(
            &frame(vec![block(0.0, 0.0, vec![]), block(5.0, 0.0, vec![])]),
            &|_| true,
        );
        assert_eq!(plan.instances.len(), 2 * INSTANCE_FLOATS);
        assert_eq!(
            plan.draws,
            vec![Draw {
                image: None,
                vertices: 0..36,
                instances: 0..2,
                writes_depth: true,
                patterned: false,
                model: None,
            }]
        );
    }

    #[test]
    fn an_instance_holds_the_axes_size_position_and_linear_colour() {
        let plan = plan(&frame(vec![block(7.0, 0.25, vec![])]), &|_| true);
        let i = &plan.instances;
        assert_eq!(&i[0..4], &[1.0, 0.0, 0.0, 4.0]);
        assert_eq!(&i[4..8], &[0.0, 1.0, 0.0, 1.0]);
        assert_eq!(&i[8..12], &[0.0, 0.0, 1.0, 2.0]);
        assert_eq!(&i[12..16], &[0.0, 0.0, 7.0, 0.0]);
        assert_eq!(i[16], 1.0);
        assert!((i[17] - 0.214).abs() < 1e-3);
        assert_eq!(i[19], 0.75);
        assert_eq!(&i[28..32], &[0.0; 4]);
        assert!(!plan.draws[0].writes_depth);
    }

    #[test]
    fn an_instance_holds_the_material_and_the_finish_of_each_face() {
        let mut studded = block(0.0, 0.0, vec![]);
        studded.material = Material::Brick;
        studded.finish[Face::Top.index()] = Finish::Studs;
        studded.finish[Face::Front.index()] = Finish::Grooves;
        let packed = look(&studded);
        assert_eq!(packed & 63, Material::Brick.number());
        let finish = |face: Face| (packed >> (6 + 3 * face.index())) & 7;
        assert_eq!(finish(Face::Top), Finish::Studs.number());
        assert_eq!(finish(Face::Front), Finish::Grooves.number());
        assert_eq!(finish(Face::Right), Finish::Smooth.number());
        let plan = plan(&frame(vec![studded]), &|_| true);
        assert_eq!(plan.instances[15], packed as f32);
    }

    #[test]
    fn the_most_an_instance_packs_is_exact_in_a_float() {
        let mut most = block(0.0, 0.0, vec![]);
        most.material = Material::ALL[Material::ALL.len() - 1];
        most.finish = [Finish::Grooves; 6];
        let packed = look(&most);
        assert!(Material::ALL.len() <= 64);
        assert!(Finish::Grooves.number() < 8);
        assert!(packed < 1 << 24);
        assert_eq!(packed as f32 as u32, packed);
    }

    #[test]
    fn a_force_field_is_drawn_as_see_through() {
        let mut field = block(0.0, 0.0, vec![]);
        field.material = Material::ForceField;
        let plan = plan(&frame(vec![field]), &|_| true);
        assert_eq!(plan.casters, 0..0);
        assert_eq!(plan.draws.len(), 1);
        assert!(!plan.draws[0].writes_depth);
    }

    #[test]
    fn surfaces_are_grouped_by_image_and_face() {
        let blocks = vec![
            block(0.0, 0.0, vec![surface("grid", Face::Top)]),
            block(
                5.0,
                0.0,
                vec![surface("mark", Face::Front), surface("grid", Face::Top)],
            ),
        ];
        let plan = plan(&frame(blocks), &|_| true);
        let summary: Vec<_> = plan
            .draws
            .iter()
            .map(|d| (d.image.as_deref(), d.vertices.clone(), d.instances.clone()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (None, 0..36, 0..2),
                (Some("grid"), 6..12, 2..4),
                (Some("mark"), 30..36, 4..5),
            ]
        );
    }

    #[test]
    fn a_block_hidden_from_this_player_alone_is_in_the_shadow_maps_and_nowhere_else() {
        let hidden = |faded_here| Block {
            faded_here,
            ..block(-1.0, 1.0, Vec::new())
        };
        let frame = frame(vec![
            hidden(true),
            hidden(false),
            block(-2.0, 0.0, Vec::new()),
        ]);
        let plan = plan(&frame, &|_| false);
        // The hidden one, then the solid one; the one that is clear in the game casts
        // none.
        assert_eq!(plan.casters, 0..2);
        let shadows: Vec<_> = plan.shadow_draws().map(|(_, of)| of).collect();
        assert_eq!(shadows, [0..1, 1..2]);
        let drawn: Vec<_> = plan.draws.iter().map(|d| d.instances.clone()).collect();
        assert_eq!((drawn.len(), &drawn[0]), (1, &(1..2)));
    }

    #[test]
    fn blocks_that_cast_shadows_come_first() {
        let quiet = Block {
            cast_shadow: false,
            ..block(3.0, 0.0, vec![])
        };
        let glass = block(9.0, 0.5, vec![]);
        let plan = plan(&frame(vec![quiet, block(5.0, 0.0, vec![]), glass]), &|_| {
            true
        });
        assert_eq!(plan.casters, 0..1);
        assert_eq!(plan.instances[14], 5.0);
        assert_eq!(plan.instances[INSTANCE_FLOATS + 14], 3.0);
    }

    #[test]
    fn each_shape_has_its_own_draws_and_its_own_shadow() {
        let head = |z: f32, cast_shadow: bool| Block {
            shape: Shape::Head,
            cast_shadow,
            surfaces: vec![surface("face", Face::Front)],
            ..block(z, 0.0, vec![])
        };
        let boxes = [block(1.0, 0.0, vec![]), block(2.0, 0.0, vec![])];
        let [a, b] = boxes;
        let plan = plan(
            &frame(vec![head(3.0, true), a, head(4.0, false), b]),
            &|_| true,
        );
        let meshes = meshes();
        let (cube, round) = (meshes.whole(Shape::Block), meshes.whole(Shape::Head));
        let solid: Vec<_> = plan.draws.iter().filter(|d| d.writes_depth).collect();
        let seen: Vec<_> = solid
            .iter()
            .map(|d| (d.vertices.clone(), d.instances.clone()))
            .collect();
        assert_eq!(seen, vec![(cube.clone(), 0..2), (round.clone(), 2..4)]);
        // Only the head that casts a shadow is drawn into the shadow maps.
        assert_eq!(plan.casters, 0..3);
        let shadows: Vec<_> = plan.shadow_draws().collect();
        assert_eq!(shadows, vec![(cube, 0..2), (round, 2..3)]);
        // An image on a head covers the part of it turned towards the face.
        let image = plan.draws.iter().find(|d| d.image.is_some()).unwrap();
        assert_eq!(image.vertices, meshes.face(Shape::Head, Face::Front));
        assert_eq!(image.instances, 4..6);
    }

    #[test]
    fn only_a_bevelled_block_is_rounded_and_by_no_more_than_fits() {
        let shaped = |shape: Shape, bevel: f32| Block {
            shape,
            bevel,
            ..block(0.0, 0.0, vec![])
        };
        let blocks = vec![
            shaped(Shape::Block, 0.3),
            shaped(Shape::Bevelled, 0.3),
            shaped(Shape::Bevelled, 9.0),
            shaped(Shape::Head, 0.3),
        ];
        let plan = plan(&frame(blocks), &|_| true);
        let round = |instance: usize| plan.instances[instance * INSTANCE_FLOATS + 32];
        // Sorted by shape: the block, the head, then the two bevelled. The shortest
        // side is 1 stud.
        assert_eq!(
            [round(0), round(1), round(2), round(3)],
            [0.0, 0.0, 0.3, 0.5]
        );
        let meshes = meshes();
        assert_eq!(plan.draws[2].vertices, meshes.whole(Shape::Bevelled));
        assert_eq!(plan.draws[2].instances, 2..4);
    }

    #[test]
    fn a_surface_on_a_solid_block_carries_the_colour_under_it() {
        let solid = block(0.0, 0.0, vec![surface("grid", Face::Top)]);
        let glass = block(5.0, 0.5, vec![surface("grid", Face::Top)]);
        let plan = plan(&frame(vec![solid, glass]), &|_| true);
        let under = |instance: usize| {
            let start = instance * INSTANCE_FLOATS + 28;
            plan.instances[start..start + 4].to_vec()
        };
        // The solid block, its surface, the glass block, its surface.
        assert_eq!(under(0), [0.0; 4]);
        assert_eq!(under(1)[0], 1.0);
        assert!((under(1)[1] - 0.214).abs() < 1e-3);
        assert_eq!(under(1)[3], 1.0);
        assert_eq!(under(3), [0.0; 4]);
    }

    #[test]
    fn a_surface_with_no_image_or_no_visibility_is_left_out() {
        let hidden = Surface {
            transparency: 1.0,
            ..surface("grid", Face::Top)
        };
        let blocks = vec![block(0.0, 0.0, vec![surface("missing", Face::Top), hidden])];
        let plan = plan(&frame(blocks), &|name| name == "grid");
        assert_eq!(plan.draws.len(), 1);
    }

    #[test]
    fn see_through_blocks_are_drawn_last_and_farthest_first() {
        let blocks = vec![
            block(-10.0, 0.5, vec![]),
            block(-30.0, 0.5, vec![surface("grid", Face::Top)]),
            block(-20.0, 0.0, vec![]),
        ];
        let plan = plan(&frame(blocks), &|_| true);
        let z = |draw: &Draw| plan.instances[draw.instances.start as usize * INSTANCE_FLOATS + 14];
        let order: Vec<_> = plan
            .draws
            .iter()
            .map(|d| (z(d), d.image.is_some()))
            .collect();
        assert_eq!(
            order,
            vec![
                (-20.0, false),
                (-30.0, false),
                (-30.0, true),
                (-10.0, false)
            ]
        );
        assert!(plan.draws[1..].iter().all(|draw| !draw.writes_depth));
        // The water goes after the solid block, before the see-through ones.
        assert_eq!(plan.clear_from, 1);
    }

    #[test]
    fn an_invisible_block_still_shows_its_surfaces() {
        let blocks = vec![block(0.0, 1.0, vec![surface("grid", Face::Top)])];
        let plan = plan(&frame(blocks), &|_| true);
        assert_eq!(plan.draws.len(), 1);
        assert_eq!(plan.draws[0].image.as_deref(), Some("grid"));
    }

    #[test]
    fn srgb_ends_and_middle() {
        assert_eq!(srgb_to_linear(0.0), 0.0);
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
        assert!((srgb_to_linear(0.5) - 0.214).abs() < 1e-3);
    }

    #[test]
    fn a_custom_mesh_seen_through_is_drawn_among_the_other_blocks_by_distance() {
        let blocks = vec![
            block(3.0, 0.5, vec![]),
            block(6.0, 0.5, vec![]),
            block(9.0, 0.5, vec![]),
            block(4.0, 0.0, vec![]),
        ];
        let frame = frame(blocks);
        let as_model = |z: f32| {
            move |block: &Block| match block.transform.position[2] == z {
                true => Stand::Model,
                false => Stand::Block,
            }
        };
        let plan = super::plan(&frame, &|_| true, &as_model(6.0));
        let models: Vec<_> = plan.draws.iter().map(|draw| draw.model).collect();
        assert_eq!(models, [None, None, Some(1), None]);
        // A solid one, and one whose mesh has not come, are not planned here at all.
        assert_eq!(
            super::plan(&frame, &|_| true, &as_model(4.0)).draws.len(),
            3
        );
        assert_eq!(
            super::plan(&frame, &|_| true, &|_| Stand::Waits),
            Plan::default()
        );
    }
}
