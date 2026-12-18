//! The class data built from the bundled database.

use std::fmt::Write;

use placewright_classdata::{
    class_db, convert, mirrored, mirrors, other_variant, script_name, variant_type,
};
use placewright_core::{ClassDb, Value, ValueType};
use rbx_types::{Color3uint8, Content, Enum, Ref, Variant, VariantType};

fn number(value: f32) -> Value {
    Value::Number(f64::from(value))
}

#[test]
fn the_database_loads() {
    let db = class_db();
    assert!(db.classes().count() > 900);
    assert!(db.enums().count() > 600);
    for class in ["Instance", "Part", "Workspace", "Lighting", "DataModel"] {
        assert!(db.class(class).is_some(), "{class} is missing");
    }
}

#[test]
fn superclass_chains() {
    let db = class_db();
    let superclass = |class: &str| db.class(class).and_then(|c| c.superclass()).cloned();
    assert_eq!(superclass("Part").as_deref(), Some("FormFactorPart"));
    assert_eq!(superclass("FormFactorPart").as_deref(), Some("BasePart"));
    assert_eq!(superclass("BasePart").as_deref(), Some("PVInstance"));
    assert_eq!(superclass("PVInstance").as_deref(), Some("Instance"));
    for ancestor in ["Part", "BasePart", "PVInstance", "Instance"] {
        assert!(db.is_a("Part", ancestor), "Part is not a {ancestor}");
        assert!(db.is_a("SpawnLocation", ancestor));
    }
    assert!(db.is_a("Workspace", "Model"));
    assert!(db.is_a("Texture", "Decal"));
    assert!(!db.is_a("Part", "Model"));
    assert!(!db.is_a("BasePart", "Part"));
}

#[test]
fn class_tags() {
    let db = class_db();
    let tags = |class: &str| db.class(class).unwrap().tags();
    for service in ["Workspace", "Lighting", "Players", "ReplicatedStorage"] {
        assert!(tags(service).service, "{service} is not a service");
        assert!(tags(service).not_creatable);
    }
    assert!(!tags("Part").service);
    assert!(!tags("Part").not_creatable);
    assert!(tags("BasePart").not_creatable);
    assert!(!tags("PluginToolbar").service);
    assert!(tags("Hint").deprecated);
    assert!(!tags("Part").deprecated);
}

#[test]
fn property_types() {
    let db = class_db();
    let ty = |class: &str, name: &str| db.property(class, name).unwrap().value_type.clone();
    assert_eq!(ty("Part", "Anchored"), ValueType::Bool);
    assert_eq!(ty("Part", "Size"), ValueType::Vector3);
    assert_eq!(ty("Part", "CFrame"), ValueType::CFrame);
    assert_eq!(ty("Part", "Color"), ValueType::Color3);
    assert_eq!(ty("Part", "Material"), ValueType::Enum("Material".into()));
    assert_eq!(ty("Part", "Shape"), ValueType::Enum("PartType".into()));
    assert_eq!(ty("Part", "Transparency"), ValueType::Number);
    assert_eq!(ty("Part", "Name"), ValueType::String);
    assert_eq!(ty("Workspace", "Gravity"), ValueType::Number);
    assert_eq!(ty("Workspace", "CurrentCamera"), ValueType::Instance);
    assert_eq!(ty("SpawnLocation", "Duration"), ValueType::Int);
    assert_eq!(ty("Lighting", "TimeOfDay"), ValueType::String);
    assert_eq!(ty("Lighting", "ClockTime"), ValueType::Number);
    assert_eq!(ty("Decal", "Texture"), ValueType::String);
    assert_eq!(ty("Decal", "TextureContent"), ValueType::Content);
    assert_eq!(ty("GuiObject", "Size"), ValueType::UDim2);
    assert_eq!(ty("TextLabel", "FontFace"), ValueType::Font);
    assert_eq!(
        ty("SpawnLocation", "TeamColor"),
        ValueType::Other("BrickColor".into())
    );
}

#[test]
fn property_tags() {
    let db = class_db();
    let tags = |class: &str, name: &str| db.property(class, name).unwrap().tags;
    let anchored = tags("Part", "Anchored");
    assert!(!anchored.read_only && !anchored.not_scriptable && !anchored.hidden);
    assert!(!anchored.deprecated && !anchored.does_not_serialize);
    assert!(tags("Players", "MaxPlayers").read_only);
    assert!(tags("Instance", "ClassName").read_only);
    assert!(tags("Workspace", "CollisionGroupData").not_scriptable);
    assert!(tags("Workspace", "CollisionGroupData").hidden);
    assert!(tags("Part", "Position").does_not_serialize);
    assert!(tags("Decal", "Texture").does_not_serialize);
    assert!(!tags("Decal", "TextureContent").does_not_serialize);
    assert!(tags("Part", "brickColor").deprecated);
}

#[test]
fn aliases_are_not_properties() {
    let db = class_db();
    assert!(db.property("Part", "size").is_none());
    assert!(db.property("Part", "Color3uint8").is_none());
    assert!(db.property("Players", "MaxPlayersInternal").is_none());
    assert!(db.property("Part", "NoSuchProperty").is_none());
}

#[test]
fn stored_names_map_to_script_names() {
    assert_eq!(script_name("Part", "size"), Some("Size"));
    assert_eq!(script_name("Part", "Size"), Some("Size"));
    assert_eq!(script_name("Part", "Color3uint8"), Some("Color"));
    assert_eq!(script_name("SpawnLocation", "shape"), Some("Shape"));
    assert_eq!(
        script_name("Players", "MaxPlayersInternal"),
        Some("MaxPlayers")
    );
    assert_eq!(
        script_name("Part", "AttributesSerialize"),
        Some("Attributes")
    );
    assert_eq!(
        script_name("Texture", "TextureContent"),
        Some("TextureContent")
    );
    assert_eq!(script_name("Part", "NoSuchProperty"), None);
    assert_eq!(script_name("NoSuchClass", "Size"), None);
}

#[test]
fn content_properties_mirror_to_the_older_names() {
    assert_eq!(mirrors("Texture", "TextureContent"), ["Texture"]);
    assert_eq!(mirrors("Sky", "SkyboxBackContent"), ["SkyboxBk"]);
    assert_eq!(mirrors("Sky", "SunTextureContent"), ["SunTextureId"]);
    assert_eq!(mirrors("Sky", "MoonTextureContent"), ["MoonTextureId"]);
    // A migration that cannot be run backwards is not mirrored.
    assert!(mirrors("Part", "Color").is_empty());
    assert!(mirrors("Part", "Size").is_empty());

    let uri = "rbxassetid://1";
    let older = mirrored("Decal", "TextureContent", &Content::from_uri(uri).into());
    assert_eq!(older.len(), 1);
    assert_eq!(older[0].0, "Texture");
    assert_eq!(
        convert(&older[0].1, None, &|_| None),
        Value::String(uri.into())
    );
    let none = mirrored("Decal", "TextureContent", &Content::none().into());
    assert_eq!(
        convert(&none[0].1, None, &|_| None),
        Value::String("".into())
    );
    assert!(mirrored("Decal", "TextureContent", &Variant::Bool(true)).is_empty());
}

#[test]
fn defaults() {
    let db = class_db();
    let default = |class: &str, name: &str| db.default(class, name).cloned();
    assert_eq!(default("Part", "Anchored"), Some(Value::Bool(false)));
    assert_eq!(default("Workspace", "Gravity"), Some(number(196.2)));
    assert_eq!(
        default("Workspace", "FallenPartsDestroyHeight"),
        Some(number(-500.0))
    );
    assert_eq!(
        default("Part", "Size"),
        Some(Value::Vector3([4.0, 1.2, 2.0]))
    );
    assert_eq!(
        default("Part", "Color"),
        Some(Value::Color3([163.0 / 255.0, 162.0 / 255.0, 165.0 / 255.0]))
    );
    assert_eq!(
        default("Part", "Material"),
        Some(Value::enum_item("Material", 256))
    );
    assert_eq!(
        default("Part", "Shape"),
        Some(Value::enum_item("PartType", 1))
    );
    assert_eq!(default("SpawnLocation", "Duration"), Some(Value::Int(10)));
    assert_eq!(default("Players", "RespawnTime"), Some(number(5.0)));
    assert_eq!(default("Players", "MaxPlayers"), Some(Value::Int(12)));
    assert_eq!(
        default("StarterPlayer", "CameraMaxZoomDistance"),
        Some(number(400.0))
    );
    assert_eq!(default("Camera", "FieldOfView"), Some(number(70.0)));
    assert_eq!(
        default("Lighting", "TimeOfDay"),
        Some(Value::String("14:00:00".into()))
    );
    // The database gives ClockTime no default.
    assert_eq!(default("Lighting", "ClockTime"), None);
    // Older content-id names take the default of the property stored in their place.
    assert_eq!(
        default("Decal", "TextureContent"),
        Some(Value::Content(None))
    );
    assert_eq!(default("Decal", "Texture"), Some(Value::String("".into())));
    assert_eq!(
        default("Sky", "SunTextureId"),
        Some(Value::String("rbxasset://sky/sun.jpg".into()))
    );
    assert_eq!(
        default("Sky", "SkyboxBk"),
        Some(Value::String(
            "rbxasset://textures/sky/sky512_bk.tex".into()
        ))
    );
}

#[test]
fn every_default_has_the_type_of_its_property() {
    let db = class_db();
    let mut wrong = Vec::new();
    for class in db.classes() {
        for property in class.own_properties() {
            if let Some(default) = &property.default {
                if !property.value_type.matches(default) {
                    wrong.push(format!(
                        "{}.{}: {:?} holds {default:?}",
                        class.name(),
                        property.name,
                        property.value_type
                    ));
                }
            }
        }
    }
    wrong.sort();
    assert!(
        wrong.is_empty(),
        "{} mismatches:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn enums() {
    let db = class_db();
    let item = |name: &str, key: &str| db.enum_item(name, key).map(|item| item.value);
    assert_eq!(item("Material", "Plastic"), Some(256));
    assert_eq!(item("NormalId", "Top"), Some(1));
    assert_eq!(item("PartType", "Block"), Some(1));
    assert_eq!(item("CameraType", "Fixed"), Some(0));
    assert_eq!(item("SignalBehavior", "Deferred"), Some(2));
    assert_eq!(item("Material", "NoSuchItem"), None);
    assert_eq!(&*db.enum_item("Material", 256).unwrap().name, "Plastic");
    let numbers: Vec<u32> = db
        .enum_info("NormalId")
        .unwrap()
        .items()
        .iter()
        .map(|item| item.value)
        .collect();
    assert_eq!(numbers, [0, 1, 2, 3, 4, 5]);
}

#[test]
fn values_convert() {
    let none = |_| None;
    assert_eq!(
        convert(&Color3uint8::new(255, 0, 51).into(), None, &none),
        Value::Color3([1.0, 0.0, 0.2])
    );
    assert_eq!(convert(&Variant::Float32(0.8), None, &none), number(0.8));
    assert_eq!(convert(&Variant::Int32(7), None, &none), Value::Int(7));
    // An integer stored where the property is a number.
    assert_eq!(
        convert(&Variant::Int32(7), Some(&ValueType::Number), &none),
        Value::Number(7.0)
    );
    // An enum is a bare number in a file: it needs the property's type for its name.
    let token = Variant::Enum(Enum::from_u32(256));
    assert_eq!(
        convert(&token, Some(&ValueType::Enum("Material".into())), &none),
        Value::enum_item("Material", 256)
    );
    let Value::Other(kept) = convert(&token, None, &none) else {
        panic!("an enum with no name should stay opaque");
    };
    assert_eq!(&*kept.type_name, "Enum");
    assert_eq!(other_variant(&kept), Some(&token));

    // References go through the resolver; the null reference never does.
    assert_eq!(
        convert(&Variant::Ref(Ref::none()), None, &|_| panic!("asked")),
        Value::Instance(None)
    );
    assert_eq!(
        convert(&Variant::Ref(Ref::new()), None, &none),
        Value::Instance(None)
    );

    assert_eq!(variant_type(VariantType::Color3uint8), ValueType::Color3);
    assert_eq!(variant_type(VariantType::Float32), ValueType::Number);
    assert_eq!(variant_type(VariantType::Ref), ValueType::Instance);
    assert_eq!(
        variant_type(VariantType::Faces),
        ValueType::Other("Faces".into())
    );
}

/// Everything in the class data, in a fixed order.
fn dump(db: &ClassDb) -> String {
    let mut out = String::new();
    let mut classes: Vec<_> = db.classes().collect();
    classes.sort_by_key(|class| class.name().clone());
    for class in classes {
        writeln!(
            out,
            "{} : {:?} {:?}",
            class.name(),
            class.superclass(),
            class.tags()
        )
        .unwrap();
        let mut properties: Vec<_> = class.own_properties().collect();
        properties.sort_by_key(|property| property.name.clone());
        for property in properties {
            writeln!(out, "  {property:?}").unwrap();
            let inherited = db.default(class.name(), &property.name);
            writeln!(out, "    {inherited:?}").unwrap();
        }
    }
    let mut enums: Vec<_> = db.enums().collect();
    enums.sort_by_key(|info| info.name().clone());
    for info in enums {
        writeln!(out, "{} {:?}", info.name(), info.items()).unwrap();
    }
    out
}

#[test]
fn building_is_deterministic() {
    let first = dump(&class_db());
    assert!(first.len() > 100_000);
    assert_eq!(first, dump(&class_db()));
}
