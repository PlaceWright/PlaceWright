use super::*;
use crate::{read, Bone, Frame, Mesh, Pose, Solid};

const CORNERS: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];

/// One face of four corners in the plane z = 0, facing +Z.
fn card() -> (EditMesh, Vec<Id>, Id) {
    let mut mesh = EditMesh::default();
    let corners: Vec<Id> = CORNERS.map(|at| mesh.add_vertex(at).unwrap()).to_vec();
    let face = mesh.add_face(&corners).unwrap();
    (mesh, corners, face)
}

/// The cube of the public reference, one unit across, each side with a normal of its own.
fn cube() -> EditMesh {
    let mut mesh = EditMesh::default();
    let v: Vec<Id> = (0..8)
        .map(|n| {
            let at = [n & 1, n >> 1 & 1, n >> 2].map(|n| n as f32);
            mesh.add_vertex(at).unwrap()
        })
        .collect();
    for side in [
        [4, 5, 7, 6],
        [0, 2, 3, 1],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
    ] {
        let normal = mesh.add_normal(None).unwrap();
        let face = mesh.add_face(&side.map(|n: usize| v[n])).unwrap();
        mesh.set_face_ids(face, &[normal; 4]).unwrap();
    }
    mesh
}

#[test]
fn a_cube_with_sharp_edges_is_a_closed_solid_of_its_size() {
    let mut mesh = cube();
    let gone = mesh.remove_unused().unwrap();
    // Each of the eight vertices had a normal made for it that no side kept.
    assert_eq!(gone.len(), 8);
    assert!(gone.iter().all(|id| id.kind() == Some(Kind::Normal)));
    assert_eq!(mesh.extents(), ([0.5; 3], [1.0; 3]));
    let made = mesh.to_mesh();
    assert_eq!((made.vertices.len(), made.triangles.len()), (24, 12));
    let solid = Solid::of_mesh(&made, [255; 3]);
    assert!((solid.volume() - 1.0).abs() < 1e-6 && solid.is_closed());
    // The first side faces +Z.
    let first = mesh.ids(Kind::Face)[0];
    let normal = mesh.face_ids(first, Kind::Normal).unwrap()[0];
    assert_eq!(mesh.value(normal), Ok(Given::Vector([0.0, 0.0, 1.0])));
    assert_eq!(mesh.adjacent_faces(first).unwrap().len(), 4);
    let corner = mesh.ids(Kind::Vertex)[0];
    assert_eq!(mesh.adjacent_vertices(corner).unwrap().len(), 3);
    assert_eq!(mesh.vertex_ids(corner, Kind::Normal).unwrap().len(), 3);
}

#[test]
fn a_new_face_takes_what_its_vertices_have() {
    let (mut mesh, corners, face) = card();
    let apex = mesh.add_vertex([1.0, 0.5, 1.0]).unwrap();
    let beside = mesh.add_face(&[corners[1], corners[0], apex]).unwrap();
    for kind in [Kind::Normal, Kind::Color, Kind::Uv] {
        for corner in &corners[..2] {
            let one = mesh.corner_id(*corner, face, kind);
            assert_eq!(mesh.corner_id(*corner, beside, kind), one);
        }
        assert_eq!(mesh.ids(kind).len(), 5);
    }
    // A seam: one corner of the second face on an image of its own.
    let seam = mesh.add_uv([0.5, 0.25]).unwrap();
    mesh.set_corner_id(corners[0], beside, Kind::Uv, seam)
        .unwrap();
    assert_eq!(mesh.vertex_ids(corners[0], Kind::Uv).unwrap().len(), 2);
    assert_eq!(mesh.faces_with(seam), Ok(vec![beside]));
    assert_eq!(mesh.vertices_with(seam), Ok(vec![corners[0]]));
    assert_eq!(mesh.to_mesh().vertices.len(), 6);
    assert!(mesh.corner_id(apex, face, Kind::Uv).is_err());
}

#[test]
fn an_id_stays_and_is_never_given_twice() {
    let (mut mesh, corners, face) = card();
    mesh.remove_faces(&[face, face]).unwrap();
    assert!(mesh.remove_faces(&[face]).is_err());
    assert_eq!(mesh.remove_unused().unwrap().len(), 16);
    let again = mesh.add_vertex([0.0; 3]).unwrap();
    assert!(!corners.contains(&again));
    assert_eq!((corners[1].told(), face.told()), ("v2".into(), "f1".into()));
    assert!(mesh.value(corners[0]).is_err() && mesh.value(Id(7)).is_err());
    mesh.clear().unwrap();
    assert!(mesh.value(again).is_err());
    assert_ne!(mesh.add_vertex([0.0; 3]).unwrap(), again);
}

#[test]
fn a_face_goes_from_four_corners_to_three_and_back() {
    let (mut mesh, corners, face) = card();
    mesh.set_face_ids_of(face, Kind::Vertex, &corners[..3])
        .unwrap();
    assert_eq!(mesh.to_mesh().triangles.len(), 1);
    assert!(mesh.faces_with(corners[3]).unwrap().is_empty());
    mesh.set_face_ids_of(face, Kind::Vertex, &corners).unwrap();
    assert_eq!(mesh.to_mesh().triangles.len(), 2);
    mesh.triangulate().unwrap();
    assert_eq!(mesh.ids(Kind::Face).len(), 2);
    assert!(mesh.value(face).is_err() && mesh.face_ids(face, Kind::Uv).is_err());
    for wrong in [&corners[..2], &[corners[0], corners[0], corners[1]]] {
        assert!(mesh.add_face(wrong).is_err());
    }
}

#[test]
fn points_and_rays_find_the_surface() {
    let (mesh, corners, face) = card();
    let near = mesh.closest_on_surface([0.5, 0.25, 3.0]).unwrap();
    assert_eq!((near.face, near.at), (face, [0.5, 0.25, 0.0]));
    let sum: f32 = near.shares.iter().sum();
    assert!((sum - 1.0).abs() < 1e-6);
    let at = |x: f32, y: f32| mesh.closest_on_surface([x, y, 1.0]).unwrap().at;
    assert_eq!(at(-3.0, -2.0), [0.0; 3]);
    assert_eq!(at(1.0, 9.0), [1.0, 1.0, 0.0]);
    let hit = mesh.raycast([1.5, 0.75, 5.0], [0.0, 0.0, -10.0]).unwrap();
    assert_eq!((hit.face, hit.at), (face, [1.5, 0.75, 0.0]));
    assert!(mesh.raycast([1.5, 0.75, 5.0], [0.0, 0.0, -4.0]).is_none());
    assert!(mesh.raycast([2.5, 0.75, 5.0], [0.0, 0.0, -9.0]).is_none());
    assert_eq!(mesh.closest_vertex([1.9, 1.5, 0.0]), Some(corners[2]));
    assert_eq!(
        mesh.vertices_within([0.0; 3], 1.0),
        [corners[0], corners[3]]
    );
}

#[test]
fn vertices_that_touch_become_one() {
    // Two cards end to end, each with corners of its own.
    let (mut mesh, first, _) = card();
    let second: Vec<Id> = CORNERS
        .map(|[x, y, z]| mesh.add_vertex([x + 2.0005, y, z]).unwrap())
        .to_vec();
    mesh.add_face(&second).unwrap();
    let merged = mesh.merge_vertices(0.001).unwrap();
    assert_eq!(merged, [(second[0], first[1]), (second[3], first[2])]);
    assert_eq!(mesh.ids(Kind::Vertex).len(), 6);
    // Each corner has kept what it had.
    assert_eq!(mesh.vertex_ids(first[1], Kind::Uv).unwrap().len(), 2);
    assert_eq!(
        mesh.adjacent_faces(mesh.ids(Kind::Face)[0]).unwrap().len(),
        1
    );
    // All of them in one place leaves no face.
    mesh.merge_vertices(100.0).unwrap();
    assert_eq!(mesh.ids(Kind::Vertex).len(), 1);
    assert!(mesh.ids(Kind::Face).is_empty() && mesh.to_mesh().triangles.is_empty());
}

#[test]
fn a_fixed_mesh_changes_only_what_it_has() {
    let solid = Solid::block().colored([10, 20, 30]).into_mesh();
    let mut mesh = EditMesh::of_mesh(&solid).unwrap();
    assert_eq!(mesh.ids(Kind::Vertex).len(), 8);
    assert_eq!(mesh.ids(Kind::Face).len(), 12);
    mesh.set_fixed(true);
    let vertex = mesh.ids(Kind::Vertex)[0];
    let face = mesh.ids(Kind::Face)[0];
    mesh.set_value(vertex, Given::Vector([-3.0; 3])).unwrap();
    assert!(mesh.add_vertex([0.0; 3]).is_err() && mesh.remove_faces(&[face]).is_err());
    assert!(mesh.add_uv([0.0; 2]).is_err() && mesh.clear().is_err());
    let color = mesh.vertex_ids(vertex, Kind::Color).unwrap()[0];
    mesh.set_value(color, Given::Alpha(0.5)).unwrap();
    assert_eq!(mesh.alpha(color), Ok(0.5));
    assert!(mesh.set_value(color, Given::Uv([0.0; 2])).is_err());
    assert!(mesh
        .set_value(vertex, Given::Vector([f32::NAN; 3]))
        .is_err());
    let made = mesh.to_mesh();
    assert_eq!(made.triangles.len(), 12);
    let moved = made.vertices.iter().filter(|v| v.position == [-3.0; 3]);
    assert!(moved.map(|v| v.color).all(|c| c == [10, 20, 30, 128]));
}

#[test]
fn no_more_triangles_than_a_mesh_may_have() {
    let (mut mesh, corners, _) = card();
    for _ in 1..MOST_EDITED_TRIANGLES / 2 {
        mesh.add_face(&corners).unwrap();
    }
    assert!(mesh.add_face(&corners[..3]).is_err());
}

#[test]
fn a_skeleton_is_written_and_read_back() {
    let (mut mesh, corners, _) = card();
    let bone = |name: &str, parent, y: f32| NewBone {
        name: name.to_owned(),
        parent,
        rest: Frame {
            position: [0.0, y, 0.0],
            ..Frame::IDENTITY
        },
        is_virtual: false,
    };
    // Enough of them that no one run of vertices can name them all.
    let high = mesh.add_bone(bone("high", None, 1.0)).unwrap();
    let low = mesh.add_bone(bone("low", None, 0.0)).unwrap();
    mesh.set_bone_parent(high, Some(low)).unwrap();
    assert!(mesh.set_bone_parent(low, Some(high)).is_err());
    assert!(mesh.add_bone(bone("low", None, 0.0)).is_err());
    assert_eq!(mesh.bone_named("high"), Ok(high));
    for (at, corner) in corners.iter().enumerate() {
        let share = at as f32 / 3.0;
        mesh.set_vertex_bones(*corner, &[low, high]).unwrap();
        mesh.set_vertex_weights(*corner, &[1.0 - share, share])
            .unwrap();
        assert!(mesh.set_vertex_weights(*corner, &[1.0]).is_err());
    }
    let made = mesh.to_mesh();
    let back = read(&made.write()).unwrap();
    assert_eq!(back.bones, made.bones);
    assert_eq!(
        back.bones
            .iter()
            .map(|b| (&*b.name, b.parent))
            .collect::<Vec<_>>(),
        [("low", None), ("high", Some(0))]
    );
    assert_eq!(
        (back.vertices, back.triangles),
        (made.vertices, made.triangles)
    );
    let far = |a: &[(u16, f32); 4], b: &[(u16, f32); 4], bone: u16| {
        let of = |w: &[(u16, f32); 4]| -> f32 {
            w.iter().filter(|(b, _)| *b == bone).map(|(_, s)| s).sum()
        };
        (of(a) - of(b)).abs()
    };
    for (a, b) in back.weights.iter().zip(&made.weights) {
        assert!(far(a, b, 0) < 0.01 && far(a, b, 1) < 0.01, "{a:?} {b:?}");
    }
    mesh.remove_bone(low).unwrap();
    assert_eq!(mesh.bone_parent(high), Ok(None));
    assert_eq!(mesh.vertex_bones(corners[0]), Ok(vec![high]));
}

#[test]
fn many_bones_are_named_in_runs_of_few() {
    let bones = (0..80).map(|n| Bone {
        name: format!("bone{n}"),
        parent: (n > 0).then(|| n - 1),
        rest: Frame::IDENTITY,
    });
    let mesh = Mesh {
        vertices: vec![Default::default(); 80],
        triangles: vec![[0, 1, 2]],
        bones: bones.collect(),
        weights: (0..80u16)
            .map(|n| [(n, 1.0), (0, 0.0), (0, 0.0), (0, 0.0)])
            .collect(),
        ..Mesh::default()
    };
    let back = read(&mesh.write()).unwrap();
    assert_eq!(back.bones, mesh.bones);
    let named = |mesh: &Mesh| mesh.weights.iter().map(|w| w[0]).collect::<Vec<_>>();
    assert_eq!(named(&back), named(&mesh));
}

#[test]
fn a_face_is_posed_and_goes_with_its_mesh() {
    const JAW: u8 = 25;
    const LEFT_EYE: u8 = 43;
    const RIGHT_EYE: u8 = 46;
    let (mut mesh, corners, _) = card();
    let mut bone = |name: &str, parent, is_virtual| {
        let rest = Frame {
            position: [0.0, 1.0, 0.0],
            ..Frame::IDENTITY
        };
        let name = name.to_owned();
        let bone = NewBone {
            name,
            parent,
            rest,
            is_virtual,
        };
        mesh.add_bone(bone).unwrap()
    };
    let head = bone("head", None, false);
    let jaw = bone("jaw", Some(head), true);
    for corner in &corners {
        mesh.set_vertex_bones(*corner, &[jaw]).unwrap();
        mesh.set_vertex_weights(*corner, &[1.0]).unwrap();
    }
    let down = Frame {
        position: [0.0, -2.0, 0.0],
        ..Frame::IDENTITY
    };
    mesh.set_face_pose(&[JAW], &[(jaw, down)]).unwrap();
    mesh.set_face_bone(LEFT_EYE, jaw, down).unwrap();
    // The order of the units does not matter, but which they are does.
    mesh.set_face_pose(&[LEFT_EYE, JAW], &[(jaw, Frame::IDENTITY)])
        .unwrap();
    assert_eq!(mesh.face_pose(&[JAW, LEFT_EYE]).unwrap().len(), 1);
    assert_eq!(mesh.faces_posed().count(), 3);
    for wrong in [
        &[LEFT_EYE, RIGHT_EYE][..],
        &[JAW, JAW],
        &[],
        &[1, 2, 3, 4],
        &[50],
    ] {
        assert!(mesh.set_face_pose(wrong, &[(jaw, down)]).is_err());
    }
    assert!(mesh.set_face_pose(&[JAW], &[(head, down)]).is_err());
    assert!(mesh.set_face_pose(&[JAW], &[(jaw, down); 2]).is_err());

    let bytes = mesh.to_mesh().write();
    let back = read(&bytes).unwrap();
    assert_eq!(back.face, mesh.to_mesh().face);
    for cut in 1..60 {
        assert!(read(&bytes[..bytes.len() - cut]).is_err());
    }
    let shown = |face: &[(u8, f32)], bones: Vec<(std::rc::Rc<str>, Frame)>| {
        let pose = Pose {
            bones,
            scale: [1.0; 3],
            face: face.to_vec(),
        };
        back.posed(&pose).vertices[0].position[1] - back.vertices[0].position[1]
    };
    assert_eq!(shown(&[], Vec::new()), 0.0);
    assert_eq!(shown(&[(JAW, 0.5)], Vec::new()), -1.0);
    assert_eq!(shown(&[(JAW, 1.0), (LEFT_EYE, 1.0)], Vec::new()), 0.0);
    // What holds the bone carries it, and a bone that is told where it is stays there.
    let raised = |name: &str| {
        let at = Frame {
            position: [0.0, 4.0, 0.0],
            ..Frame::IDENTITY
        };
        vec![(name.into(), at)]
    };
    assert_eq!(shown(&[(JAW, 1.0)], raised("head")), 1.0);
    assert_eq!(shown(&[(JAW, 1.0)], raised("jaw")), 3.0);

    let taken = EditMesh::of_mesh(&back).unwrap();
    assert_eq!(taken.faces_posed().count(), 3);
    let again = taken.bone_named("jaw").unwrap();
    assert_eq!(taken.bone_is_virtual(again), Ok(true));
    mesh.remove_bone(jaw).unwrap();
    assert_eq!(mesh.faces_posed().count(), 0);
}
