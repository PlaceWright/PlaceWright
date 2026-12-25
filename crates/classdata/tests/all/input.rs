//! The class data the input and camera API stands on.

use placewright_classdata::class_db;
use placewright_core::input::{Key, MouseBehavior, MouseButton};
use placewright_core::{Value, ValueType};

#[test]
fn every_key_and_button_names_an_enum_item() {
    let db = class_db();
    for key in Key::ALL {
        let item = db.enum_item("KeyCode", key.name());
        assert!(item.is_some(), "KeyCode has no item {}", key.name());
    }
    for button in MouseButton::ALL {
        let item = db.enum_item("UserInputType", button.name());
        assert!(
            item.is_some(),
            "UserInputType has no item {}",
            button.name()
        );
    }
    for behavior in ["Default", "LockCenter", "LockCurrentPosition"] {
        assert!(MouseBehavior::from_name(behavior).is_some());
        assert!(db.enum_item("MouseBehavior", behavior).is_some());
    }
    assert_eq!(db.enum_item("KeyCode", "W").unwrap().value, 119);
    assert_eq!(db.enum_item("KeyCode", "Space").unwrap().value, 32);
    assert_eq!(db.enum_item("KeyCode", "LeftShift").unwrap().value, 304);
}

#[test]
fn the_input_enums_have_the_items_the_runtime_names() {
    let db = class_db();
    for kind in ["Keyboard", "MouseMovement", "MouseWheel"] {
        assert!(db.enum_item("UserInputType", kind).is_some(), "{kind}");
    }
    for state in ["Begin", "Change", "End"] {
        assert!(db.enum_item("UserInputState", state).is_some(), "{state}");
    }
    assert_eq!(db.enum_item("RenderPriority", "Camera").unwrap().value, 200);
}

#[test]
fn an_older_item_name_finds_the_item_and_reads_back_as_the_current_one() {
    let db = class_db();
    assert_eq!(db.enum_item("KeyCode", "Unknown").unwrap().value, 0);
    assert_eq!(&*db.enum_item("KeyCode", 0).unwrap().name, "None");
}

#[test]
fn the_input_classes_have_their_properties() {
    let db = class_db();
    let kind = |class: &str, name: &str| db.property(class, name).map(|p| p.value_type.clone());
    assert!(db.class("UserInputService").unwrap().tags().service);
    assert!(db.class("InputObject").unwrap().tags().not_creatable);
    assert_eq!(
        kind("InputObject", "KeyCode"),
        Some(ValueType::Enum("KeyCode".into()))
    );
    assert_eq!(
        kind("InputObject", "UserInputType"),
        Some(ValueType::Enum("UserInputType".into()))
    );
    assert_eq!(
        kind("InputObject", "UserInputState"),
        Some(ValueType::Enum("UserInputState".into()))
    );
    assert_eq!(kind("InputObject", "Position"), Some(ValueType::Vector3));
    assert_eq!(kind("InputObject", "Delta"), Some(ValueType::Vector3));
    assert_eq!(
        kind("Workspace", "CurrentCamera"),
        Some(ValueType::Instance)
    );
    assert_eq!(kind("Camera", "Focus"), Some(ValueType::CFrame));
    assert_eq!(kind("Camera", "CameraSubject"), Some(ValueType::Instance));
    assert!(
        db.property("Camera", "ViewportSize")
            .unwrap()
            .tags
            .read_only
    );
}

#[test]
fn properties_files_do_not_store_have_the_defaults_studio_shows() {
    let db = class_db();
    let service = "UserInputService";
    assert_eq!(
        db.default(service, "MouseBehavior"),
        Some(&Value::enum_item("MouseBehavior", 0))
    );
    assert_eq!(
        db.default(service, "MouseIconEnabled"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        db.default(service, "MouseEnabled"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        db.default(service, "KeyboardEnabled"),
        Some(&Value::Bool(true))
    );
    assert_eq!(
        db.default(service, "MouseDeltaSensitivity"),
        Some(&Value::Number(1.0))
    );
    assert_eq!(
        db.default("Camera", "ViewportSize"),
        Some(&Value::Vector2([1.0, 1.0]))
    );
    assert_eq!(
        db.default("Camera", "FieldOfView"),
        Some(&Value::Number(70.0))
    );
}
