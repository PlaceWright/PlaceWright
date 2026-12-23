//! Unions as a public study of saved places says they are kept: with the parts they are
//! made of, in a model file of their own.

use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{BinaryString, CFrame, Color3uint8, Content, Matrix3, SharedString, Vector3};

/// The bytes of a binary place or model file of these.
///
/// # Panics
/// If they cannot be written.
pub fn binary(of: Vec<InstanceBuilder>) -> Vec<u8> {
    let dom = WeakDom::new(InstanceBuilder::new("DataModel").with_children(of));
    let mut bytes = Vec::new();
    rbx_binary::Serializer::new()
        .reflection_database(rbx_reflection_database::get_bundled())
        .serialize(&mut bytes, &dom, dom.root().children())
        .unwrap();
    bytes
}

/// A place with no turn.
pub fn at(x: f32, y: f32, z: f32) -> CFrame {
    CFrame::new(Vector3::new(x, y, z), Matrix3::identity())
}

/// A part of any class.
pub fn part(class: &str, size: [f32; 3], place: CFrame, color: [u8; 3]) -> InstanceBuilder {
    let [r, g, b] = color;
    InstanceBuilder::new(class)
        .with_property("Size", Vector3::new(size[0], size[1], size[2]))
        .with_property("CFrame", place)
        .with_property("Color", Color3uint8::new(r, g, b))
}

/// A union of these parts.
pub fn union(
    class: &str,
    size: [f32; 3],
    place: CFrame,
    of: Vec<InstanceBuilder>,
) -> InstanceBuilder {
    let [x, y, z] = size;
    part(class, size, place, [9, 9, 9])
        .with_property("InitialSize", Vector3::new(x, y, z))
        .with_property("ChildData2", SharedString::new(binary(of)))
}

/// The parts of a trough eight studs each way, open at the top: a block with a hole four
/// studs wide and six deep through it along Z.
pub fn trough() -> Vec<InstanceBuilder> {
    let hole = part("Part", [4.0, 6.0, 9.0], at(0.0, 1.0, 0.0), [0, 0, 255]);
    let negative = union(
        "NegateOperation",
        [4.0, 6.0, 9.0],
        at(0.0, 1.0, 0.0),
        vec![hole],
    );
    let block = part("Part", [8.0; 3], at(0.0, 0.0, 0.0), [255, 0, 0]);
    vec![block, negative]
}

/// The bytes of a place with that union in its `Workspace` as `Trough`, another as
/// `Kept` whose parts are in the asset `rbxassetid://777`, and one as `Lost` that has none.
pub fn place() -> Vec<u8> {
    let placed = |name: &str, x: f32| {
        let of = part("UnionOperation", [8.0; 3], at(x, 4.0, 0.0), [9, 9, 9]);
        of.with_name(name).with_property("Anchored", true)
    };
    let whole = union("UnionOperation", [8.0; 3], at(0.0, 4.0, 0.0), trough());
    let kept = placed("Kept", 20.0).with_property("Content", Content::from("rbxassetid://777"));
    binary(vec![InstanceBuilder::new("Workspace").with_children(vec![
        whole.with_name("Trough").with_property("Anchored", true),
        kept,
        placed("Lost", 40.0),
    ])])
}

/// The bytes of the asset `Kept` names.
pub fn asset() -> Vec<u8> {
    binary(vec![InstanceBuilder::new("PartOperationAsset")
        .with_property(
            "ChildData",
            BinaryString::from(binary(trough())),
        )])
}
