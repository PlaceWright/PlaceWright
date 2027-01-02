//! Loader behaviour on small places built in the test, so nothing depends on files.

use crate::common::{at, differences, get, lines, lines_by_service};
use placewright_classdata::kept::{read_kept, MORE_ATTRIBUTES};
use placewright_classdata::{attributes, other_variant};
use placewright_core::Value;
use placewright_place::{
    detect, load, load_dom, load_dom_model, load_with_report, Error, Format, SkipReason,
};
use placewright_testkit::places::classes;
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{
    Attributes, Color3, Color3uint8, Content, Enum, MaterialColors, Ref, TerrainMaterials, Variant,
    Vector3,
};

/// A small place: two services, a part that refers to its sibling, a property nobody
/// knows, and two top-level instances that are not services.
fn place() -> WeakDom {
    let second = InstanceBuilder::new("Part").with_name("Second");
    let first = InstanceBuilder::new("ObjectValue")
        .with_name("Pointer")
        .with_property("Value", Variant::Ref(second.referent()));
    let floor = InstanceBuilder::new("Part")
        .with_name("Floor")
        .with_property("Size", Vector3::new(8.0, 1.0, 8.0))
        .with_property("Anchored", true)
        .with_property("Color", Color3uint8::new(255, 0, 0))
        .with_property("Material", Enum::from_u32(512))
        .with_property("PlacewrightUnknown", "kept")
        .with_property("PlacewrightUnknownNumber", 4.5_f64)
        .with_child(
            InstanceBuilder::new("Decal")
                .with_property("TextureContent", Content::from_uri("rbxassetid://1")),
        );
    let workspace = InstanceBuilder::new("Workspace")
        .with_property("Gravity", 50.0_f32)
        .with_children([first, floor, second]);
    let lighting = InstanceBuilder::new("Lighting").with_name("Light");
    let stray = InstanceBuilder::new("Folder")
        .with_name("Stray")
        .with_child(InstanceBuilder::new("Part").with_name("Lost"));
    let toolbar = InstanceBuilder::new("PluginToolbar").with_name("Tools");
    WeakDom::new(
        InstanceBuilder::new("DataModel").with_children([workspace, stray, lighting, toolbar]),
    )
}

fn binary(dom: &WeakDom) -> Vec<u8> {
    let mut bytes = Vec::new();
    rbx_binary::Serializer::new()
        .reflection_database(rbx_reflection_database::get_bundled())
        .serialize(&mut bytes, dom, dom.root().children())
        .unwrap();
    bytes
}

fn xml(dom: &WeakDom) -> Vec<u8> {
    let mut bytes = Vec::new();
    let options = rbx_xml::EncodeOptions::new()
        .reflection_database(rbx_reflection_database::get_bundled())
        .property_behavior(rbx_xml::EncodePropertyBehavior::WriteUnknown);
    rbx_xml::to_writer(&mut bytes, dom, dom.root().children(), options).unwrap();
    bytes
}

fn both() -> [(Format, Vec<u8>); 2] {
    let dom = place();
    [(Format::Binary, binary(&dom)), (Format::Xml, xml(&dom))]
}

#[test]
fn the_format_is_detected_from_the_bytes() {
    for (format, bytes) in both() {
        assert_eq!(detect(&bytes), Some(format));
    }
    assert_eq!(detect(b"<roblox!\x89\xff"), Some(Format::Binary));
    assert_eq!(
        detect(b"\xEF\xBB\xBF \n<roblox version=\"4\">"),
        Some(Format::Xml)
    );
    assert_eq!(detect(b""), None);
    assert_eq!(detect(b"   "), None);
    assert_eq!(detect(b"PK\x03\x04"), None);
    assert_eq!(detect(b"<html>"), None);
}

#[test]
fn services_by_class_and_the_rest_skipped() {
    for (format, bytes) in both() {
        let (model, report) = load_with_report(&bytes, &classes()).unwrap();
        assert_eq!(report.format, format);
        let expected = [
            "[Workspace] Workspace",
            "  [ObjectValue] Pointer",
            "  [Part] Floor",
            "    [Decal] Decal",
            "  [Part] Second",
            "[Lighting] Light",
        ];
        assert_eq!(lines(&model, false), expected, "{format:?}");
        // Found by class whatever the name; the file's name is kept.
        let lighting = model.service("Lighting").unwrap();
        assert_eq!(&*model.name(lighting).unwrap(), "Light");
        assert_eq!(model.parent(lighting).unwrap(), Some(model.root()));

        let skipped: Vec<_> = report
            .skipped
            .iter()
            .map(|s| (s.class.as_str(), s.name.as_str(), s.reason))
            .collect();
        // The stray folder goes with what is under it, which is not listed again.
        assert_eq!(
            skipped,
            [
                ("Folder", "Stray", SkipReason::NotAService),
                ("PluginToolbar", "Tools", SkipReason::NotAService),
            ],
            "{format:?}"
        );
    }
}

#[test]
fn properties_under_script_names() {
    for (format, bytes) in both() {
        let model = load(&bytes, &classes()).unwrap();
        let floor = "Workspace.Floor";
        assert_eq!(get(&model, floor, "Size"), Value::Vector3([8.0, 1.0, 8.0]));
        assert_eq!(get(&model, floor, "Anchored"), Value::Bool(true));
        assert_eq!(get(&model, floor, "Color"), Value::Color3([1.0, 0.0, 0.0]));
        assert_eq!(
            get(&model, floor, "Material"),
            Value::enum_item("Material", 512)
        );
        assert_eq!(get(&model, "Workspace", "Gravity"), Value::Number(50.0));
        // Unset: the class default.
        assert_eq!(get(&model, floor, "Transparency"), Value::Number(0.0));
        assert_eq!(
            get(&model, "Workspace.Second", "Anchored"),
            Value::Bool(false)
        );

        let mut names: Vec<&str> = model
            .properties(at(&model, floor))
            .unwrap()
            .map(|(name, _)| name)
            .collect();
        names.sort_unstable();
        for stored in [
            "size",
            "Color3uint8",
            "UniqueId",
            "HistoryId",
            "Tags",
            "Attributes",
        ] {
            assert!(
                !names.contains(&stored),
                "{format:?} holds {stored}: {names:?}"
            );
        }
        for script in ["Anchored", "Color", "Material", "Size"] {
            assert!(
                names.contains(&script),
                "{format:?} lacks {script}: {names:?}"
            );
        }
    }
}

#[test]
fn unknown_properties_are_kept_opaque_in_both_formats() {
    for (format, bytes) in both() {
        let model = load(&bytes, &classes()).unwrap();
        let floor = at(&model, "Workspace.Floor");
        let stored: Vec<(&str, &Value)> = model.properties(floor).unwrap().collect();
        let find = |name: &str| {
            let found = stored.iter().find(|(stored, _)| *stored == name);
            let Some((_, Value::Other(other))) = found else {
                panic!("{format:?}: {name} is not kept as Other: {found:?}");
            };
            other_variant(other).unwrap().clone()
        };
        // The binary format has one string type, so there the reader cannot tell text
        // from bytes for a property it does not know. The content is the same.
        let text = match (format, find("PlacewrightUnknown")) {
            (Format::Xml, Variant::String(text)) => text.into_bytes(),
            (Format::Binary, Variant::BinaryString(bytes)) => bytes.into_vec(),
            (_, other) => panic!("{format:?}: unexpected {other:?}"),
        };
        assert_eq!(text, b"kept");
        assert_eq!(find("PlacewrightUnknownNumber"), Variant::Float64(4.5));
        // Scripts cannot reach it: the class has no such member.
        assert!(model.get(floor, "PlacewrightUnknown").is_err());
    }
}

#[test]
fn references_resolve_to_instances() {
    for (format, bytes) in both() {
        let model = load(&bytes, &classes()).unwrap();
        let second = at(&model, "Workspace.Second");
        assert_eq!(
            get(&model, "Workspace.Pointer", "Value"),
            Value::Instance(Some(second)),
            "{format:?}"
        );
    }
}

#[test]
fn a_reference_to_a_skipped_instance_is_none() {
    let lost = InstanceBuilder::new("Part").with_name("Lost");
    let pointer = InstanceBuilder::new("ObjectValue")
        .with_name("Pointer")
        .with_property("Value", Variant::Ref(lost.referent()));
    let dangling = InstanceBuilder::new("ObjectValue")
        .with_name("Dangling")
        .with_property("Value", Variant::Ref(Ref::new()));
    let dom = WeakDom::new(InstanceBuilder::new("DataModel").with_children([
        InstanceBuilder::new("Workspace").with_children([pointer, dangling]),
        InstanceBuilder::new("Folder").with_child(lost),
    ]));
    for bytes in [binary(&dom), xml(&dom)] {
        let model = load(&bytes, &classes()).unwrap();
        let none = Value::Instance(None);
        assert_eq!(get(&model, "Workspace.Pointer", "Value"), none);
        assert_eq!(get(&model, "Workspace.Dangling", "Value"), none);
    }
}

#[test]
fn an_older_content_name_reads_from_the_stored_one() {
    for (format, bytes) in both() {
        let model = load(&bytes, &classes()).unwrap();
        let decal = "Workspace.Floor.Decal";
        assert_eq!(
            get(&model, decal, "TextureContent"),
            Value::Content(Some("rbxassetid://1".into())),
            "{format:?}"
        );
        assert_eq!(
            get(&model, decal, "Texture"),
            Value::string("rbxassetid://1")
        );
    }
}

#[test]
fn two_of_one_service_become_one() {
    let dom = WeakDom::new(
        InstanceBuilder::new("DataModel").with_children([
            InstanceBuilder::new("Workspace")
                .with_property("Gravity", 10.0_f32)
                .with_child(InstanceBuilder::new("Part").with_name("A")),
            InstanceBuilder::new("Workspace")
                .with_name("Again")
                .with_property("Gravity", 20.0_f32)
                .with_child(InstanceBuilder::new("Part").with_name("B")),
        ]),
    );
    for bytes in [binary(&dom), xml(&dom)] {
        let model = load(&bytes, &classes()).unwrap();
        // The children of both, in order; the name and values of the later one.
        assert_eq!(
            lines(&model, false),
            ["[Workspace] Again", "  [Part] A", "  [Part] B"]
        );
        assert_eq!(get(&model, "Again", "Gravity"), Value::Number(20.0));
    }
}

#[test]
fn an_unknown_class_below_the_top_is_skipped() {
    let dom = WeakDom::new(
        InstanceBuilder::new("DataModel").with_child(
            InstanceBuilder::new("Workspace").with_children([
                InstanceBuilder::new("PlacewrightNoSuchClass")
                    .with_name("Odd")
                    .with_child(InstanceBuilder::new("Part")),
                InstanceBuilder::new("Part").with_name("Kept"),
            ]),
        ),
    );
    for bytes in [binary(&dom), xml(&dom)] {
        let (model, report) = load_with_report(&bytes, &classes()).unwrap();
        assert_eq!(
            lines(&model, false),
            ["[Workspace] Workspace", "  [Part] Kept"]
        );
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].class, "PlacewrightNoSuchClass");
        assert_eq!(report.skipped[0].reason, SkipReason::UnknownClass);
    }
}

#[test]
fn loading_is_deterministic() {
    for (_, bytes) in both() {
        let classes = classes();
        let first = lines(&load(&bytes, &classes).unwrap(), true);
        assert_eq!(lines(&load(&bytes, &classes).unwrap(), true), first);
    }
}

#[test]
fn loading_queues_no_events() {
    for (_, bytes) in both() {
        assert!(!load(&bytes, &classes()).unwrap().has_pending());
    }
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    let classes = classes();
    assert!(matches!(load(b"", &classes), Err(Error::UnknownFormat)));
    assert!(matches!(
        load(b"not a place", &classes),
        Err(Error::UnknownFormat)
    ));
    assert!(matches!(
        load(&[0xff; 64], &classes),
        Err(Error::UnknownFormat)
    ));

    // The right start and then rubbish.
    for start in [
        &b"<roblox!"[..],
        b"<roblox!\x89\xff\x0d\x0a\x1a\x0a\0\0",
        b"<roblox version=\"4\">",
    ] {
        let mut bytes = start.to_vec();
        bytes.extend((0..200u32).map(|i| (i * 37 % 251) as u8));
        let error = load(&bytes, &classes).unwrap_err();
        assert!(matches!(error, Error::Malformed { .. }), "{error}");
        assert!(!error.to_string().is_empty());
    }

    // Every truncation of a good file, and a good file with each byte changed in turn.
    for (format, bytes) in both() {
        for length in 0..bytes.len() {
            // An XML file cut short must fail; a binary one may only fail.
            let result = load(&bytes[..length], &classes);
            assert!(result.is_err(), "{format:?} cut to {length} bytes loaded");
        }
        for index in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[index] ^= 0x55;
            // It may load or not; it must not panic.
            let _ = load(&changed, &classes);
        }
    }
}

/// A place file that stores the older names of an interface's properties loads to the
/// ones that took their place.
#[test]
fn older_interface_properties_load_to_the_newer_ones() {
    use placewright_core::value::UDim;
    use rbx_types::UDim as FileUDim;
    let label = InstanceBuilder::new("TextLabel").with_property("Font", Enum::from_u32(19));
    let corner =
        InstanceBuilder::new("UICorner").with_property("CornerRadius", FileUDim::new(0.25, 3));
    let gui = InstanceBuilder::new("ScreenGui")
        .with_name("Gui")
        .with_property("IgnoreGuiInset", true)
        .with_children([label, corner]);
    let starter = InstanceBuilder::new("StarterGui").with_child(gui);
    let dom = WeakDom::new(InstanceBuilder::new("DataModel").with_child(starter));
    for bytes in [binary(&dom), xml(&dom)] {
        let model = load(&bytes, &classes()).unwrap();
        let read = |path: &str, name: &str| get(&model, path, name);
        let label = "StarterGui.Gui.TextLabel";
        let Value::Font(face) = read(label, "FontFace") else {
            panic!("no face");
        };
        assert_eq!(&*face.family, "rbxasset://fonts/families/GothamSSm.json");
        assert_eq!(face.weight, 700);
        assert_eq!(read(label, "Font"), Value::enum_item("Font", 19));
        let radius = Value::UDim(UDim {
            scale: 0.25,
            offset: 3,
        });
        for name in ["TopLeftRadius", "BottomRightRadius", "CornerRadius"] {
            assert_eq!(read("StarterGui.Gui.UICorner", name), radius, "{name}");
        }
        assert_eq!(
            read("StarterGui.Gui", "ScreenInsets"),
            Value::enum_item("ScreenInsets", 1)
        );
        assert_eq!(read("StarterGui.Gui", "IgnoreGuiInset"), Value::Bool(true));
    }
}

#[test]
fn tags_load_from_both_formats() {
    let mut tags = rbx_types::Tags::new();
    tags.push("Lava");
    tags.push("Hot stuff");
    let part = InstanceBuilder::new("Part")
        .with_name("Tagged")
        .with_property("Tags", tags);
    let workspace = InstanceBuilder::new("Workspace").with_child(part);
    let dom = WeakDom::new(InstanceBuilder::new("DataModel").with_child(workspace));
    for bytes in [binary(&dom), xml(&dom)] {
        let model = load(&bytes, &classes()).unwrap();
        let part = at(&model, "Workspace.Tagged");
        let of: Vec<String> = model
            .tags(part)
            .unwrap()
            .iter()
            .map(|t| t.to_string())
            .collect();
        assert_eq!(of, ["Lava", "Hot stuff"]);
        assert_eq!(model.tagged("Lava"), [part]);
    }
}

#[test]
fn attributes_the_reader_has_no_type_for_are_kept_beside_the_others() {
    // What Studio saves for `Quick`, TweenInfo.new(5), and `Plain`, true.
    let bytes = "AgAAAAUAAABRdWljayQAAKBAAAAAAAAAAAADAAAAAQAAAAAFAAAAUGxhaW4DAQ==";
    let place = format!(
        r#"<roblox version="4"><Item class="ReplicatedStorage" referent="A"><Properties>
        <string name="Name">ReplicatedStorage</string></Properties>
        <Item class="StyleSheet" referent="B"><Properties><string name="Name">Sheet</string>
        <BinaryString name="AttributesSerialize">{bytes}</BinaryString></Properties></Item>
        </Item></roblox>"#
    );
    let model = load(place.as_bytes(), &classes()).unwrap();
    let sheet = at(&model, "ReplicatedStorage.Sheet");
    let plain = attributes(&model, sheet);
    assert_eq!(plain, [("Plain".to_owned(), Value::Bool(true))]);
    let Some(Value::Bytes(more)) = model.set_value(sheet, MORE_ATTRIBUTES).unwrap() else {
        panic!("nothing is kept");
    };
    let more = read_kept(more).unwrap();
    assert_eq!(&*more[0].0, "Quick");
    assert!(matches!(more[0].1, Value::TweenInfo(info) if info.time == 5.0));
}

/// What did not come from a file's bytes loads as the same tree as if it had: a file keeps
/// some values less exactly, and those are made so.
#[test]
fn instances_from_elsewhere_load_as_if_from_a_file() {
    let mut dom = place();
    let workspace = dom.root().children()[0];
    let attributes: Attributes = [("Text".to_owned(), Variant::from("words"))]
        .into_iter()
        .collect();
    let mut colors = MaterialColors::new();
    colors.set_color(TerrainMaterials::Grass, Color3uint8::new(1, 2, 3));
    let odd = InstanceBuilder::new("Part")
        .with_name("Odd")
        .with_property("Color", Color3::new(0.1, 0.5, 3.0))
        .with_property("Attributes", attributes);
    dom.insert(workspace, odd);
    let terrain = InstanceBuilder::new("Terrain").with_property("MaterialColors", colors);
    dom.insert(workspace, terrain);

    let top = dom.root().children();
    let loaded = load_dom(&dom, top, &classes()).unwrap();
    // The binary format gives a property nobody knows to every instance of a class.
    let (model, report) = load_with_report(&xml(&dom), &classes()).unwrap();
    let of = |model| lines_by_service(model, true);
    assert_eq!(differences(&of(&model), &of(&loaded.model)), [""; 0]);
    let skipped: Vec<_> = loaded
        .skipped
        .iter()
        .map(|(_, left)| left.clone())
        .collect();
    assert_eq!(report.skipped, skipped);
    for (from, id) in &loaded.instances {
        let name = loaded.model.name(*id).unwrap();
        assert_eq!(*name, *dom.get_by_ref(*from).unwrap().name);
    }

    let model = load_dom_model(&dom, top, &classes()).unwrap();
    let held = model.model.children(model.holder.unwrap()).unwrap();
    assert_eq!(held.len(), top.len());
}

/// A file that states `TextScaled` without `TextWrapped` gets both, and one that clears
/// `TextWrapped` has neither, as Studio reads the two in the order it writes them.
#[test]
fn scaled_text_loads_wrapped() {
    for (scaled, wrapped, is) in [
        (Some(true), Some(false), [false, false]),
        (Some(true), Some(true), [true, true]),
        (Some(false), Some(true), [false, true]),
        (Some(true), None, [true, true]),
        (None, Some(true), [false, true]),
    ] {
        let mut label = InstanceBuilder::new("TextLabel");
        for (name, value) in [("TextScaled", scaled), ("TextWrapped", wrapped)] {
            if let Some(value) = value {
                label = label.with_property(name, value);
            }
        }
        let storage = InstanceBuilder::new("ReplicatedStorage").with_child(label);
        let dom = WeakDom::new(InstanceBuilder::new("DataModel").with_child(storage));
        for bytes in [binary(&dom), xml(&dom)] {
            let model = load(&bytes, &classes()).unwrap();
            let label = "ReplicatedStorage.TextLabel";
            let found = ["TextScaled", "TextWrapped"].map(|name| get(&model, label, name));
            assert_eq!(found, is.map(Value::Bool), "{scaled:?} {wrapped:?}");
        }
    }
}
