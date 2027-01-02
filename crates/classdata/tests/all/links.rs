//! The linked properties of the bundled class data: views of a stored property, and
//! the order their change signals fire in, as measured in Studio.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_classdata::class_db;
use placewright_core::value::CFrame;
use placewright_core::{ClassDb, DataModel, InstanceId, Signal, Value};

thread_local! {
    static CLASSES: Rc<ClassDb> = Rc::new(class_db());
}

fn model() -> DataModel {
    DataModel::new(CLASSES.with(Rc::clone))
}

type Log = Rc<RefCell<Vec<String>>>;

/// Records `Changed` and the `PropertyChanged` of each named property.
fn record(model: &mut DataModel, id: InstanceId, properties: &[&str]) -> Log {
    let log: Log = Rc::default();
    let changed = log.clone();
    let listener = Rc::new(move |args: &[Value]| match args {
        [Value::String(name)] => changed.borrow_mut().push(format!("Changed({name})")),
        other => panic!("unexpected arguments {other:?}"),
    });
    model.connect(id, Signal::Changed, listener).unwrap();
    for property in properties {
        let (log, text) = (log.clone(), format!("PropSignal({property})"));
        let listener = Rc::new(move |_: &[Value]| log.borrow_mut().push(text.clone()));
        let signal = Signal::property_changed(*property);
        model.connect(id, signal, listener).unwrap();
    }
    log
}

/// Runs the queued calls and returns what was recorded since the last time.
fn fired(model: &mut DataModel, log: &Log) -> Vec<String> {
    for call in model.take_pending() {
        call.invoke();
    }
    std::mem::take(&mut *log.borrow_mut())
}

/// `Changed` then the property's own signal, for each name in order.
fn each(names: &[&str]) -> Vec<String> {
    names
        .iter()
        .flat_map(|name| [format!("Changed({name})"), format!("PropSignal({name})")])
        .collect()
}

fn vector(model: &DataModel, id: InstanceId, property: &str) -> [f32; 3] {
    match model.get(id, property).unwrap() {
        Value::Vector3(vector) => vector,
        other => panic!("{property} is {other:?}"),
    }
}

fn assert_near(actual: [f32; 3], expected: [f32; 3]) {
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() < 1e-3, "{actual:?} is not {expected:?}");
    }
}

const PLACEMENT: [&str; 4] = ["CFrame", "Position", "Orientation", "Rotation"];

#[test]
fn a_new_part_reads_its_placement() {
    let mut model = model();
    for class in ["Part", "SpawnLocation", "MeshPart"] {
        let part = model.create(class).unwrap();
        assert_eq!(vector(&model, part, "Position"), [0.0; 3], "{class}");
        assert_eq!(vector(&model, part, "Orientation"), [0.0; 3], "{class}");
        assert_eq!(vector(&model, part, "Rotation"), [0.0; 3], "{class}");
    }
}

#[test]
fn position_and_orientation_are_views_of_the_cframe() {
    let mut model = model();
    for class in ["Part", "SpawnLocation", "MeshPart"] {
        let part = model.create(class).unwrap();
        let log = record(&mut model, part, &PLACEMENT);

        model
            .set(part, "Position", Value::Vector3([1.0, 2.0, 3.0]))
            .unwrap();
        assert_eq!(fired(&mut model, &log), each(&PLACEMENT), "{class}");
        assert_eq!(
            model.get(part, "CFrame").unwrap(),
            Value::CFrame(CFrame::from_position([1.0, 2.0, 3.0]))
        );

        // Setting the orientation keeps the position.
        model
            .set(part, "Orientation", Value::Vector3([10.0, 20.0, 30.0]))
            .unwrap();
        assert_eq!(fired(&mut model, &log), each(&PLACEMENT), "{class}");
        assert_eq!(vector(&model, part, "Position"), [1.0, 2.0, 3.0]);
        assert_near(vector(&model, part, "Orientation"), [10.0, 20.0, 30.0]);
        assert_near(vector(&model, part, "Rotation"), [10.628, 19.683, 26.384]);

        // Setting the position keeps the rotation.
        model
            .set(part, "Position", Value::Vector3([-4.0, 0.5, 9.0]))
            .unwrap();
        assert_eq!(fired(&mut model, &log), each(&PLACEMENT), "{class}");
        assert_near(vector(&model, part, "Orientation"), [10.0, 20.0, 30.0]);

        // Setting the stored property fires the same four.
        let frame = CFrame::from_position([7.0, 8.0, 9.0]);
        model.set(part, "CFrame", Value::CFrame(frame)).unwrap();
        assert_eq!(fired(&mut model, &log), each(&PLACEMENT), "{class}");
        assert_eq!(vector(&model, part, "Position"), [7.0, 8.0, 9.0]);
        assert_eq!(vector(&model, part, "Orientation"), [0.0; 3]);

        model
            .set(part, "Rotation", Value::Vector3([10.628, 19.683, 26.384]))
            .unwrap();
        assert_eq!(fired(&mut model, &log), each(&PLACEMENT), "{class}");
        assert_near(vector(&model, part, "Orientation"), [10.0, 20.0, 30.0]);
        assert_eq!(vector(&model, part, "Position"), [7.0, 8.0, 9.0]);
    }
}

#[test]
fn the_same_placement_fires_nothing() {
    let mut model = model();
    let part = model.create("Part").unwrap();
    model
        .set(part, "Position", Value::Vector3([1.0, 2.0, 3.0]))
        .unwrap();
    model
        .set(part, "Orientation", Value::Vector3([10.0, 20.0, 30.0]))
        .unwrap();
    let frame = model.get(part, "CFrame").unwrap();
    let log = record(&mut model, part, &PLACEMENT);

    model
        .set(part, "Position", Value::Vector3([1.0, 2.0, 3.0]))
        .unwrap();
    model
        .set(part, "Orientation", Value::Vector3([10.0, 20.0, 30.0]))
        .unwrap();
    let read_back = model.get(part, "Orientation").unwrap();
    model.set(part, "Orientation", read_back).unwrap();
    let read_back = model.get(part, "Rotation").unwrap();
    model.set(part, "Rotation", read_back).unwrap();
    model.set(part, "CFrame", frame.clone()).unwrap();
    assert_eq!(fired(&mut model, &log), Vec::<String>::new());
    assert_eq!(model.get(part, "CFrame").unwrap(), frame);

    // Size is its own property and fires alone.
    model
        .set(part, "Size", Value::Vector3([2.0, 2.0, 2.0]))
        .unwrap();
    assert_eq!(fired(&mut model, &log), ["Changed(Size)"]);
}

#[test]
fn a_view_is_not_stored() {
    let mut model = model();
    let part = model.create("Part").unwrap();
    model
        .set(part, "Position", Value::Vector3([1.0, 2.0, 3.0]))
        .unwrap();
    let stored: Vec<&str> = model.properties(part).unwrap().map(|(n, _)| n).collect();
    assert_eq!(stored, ["CFrame"]);

    // The loader's path goes through the link too.
    model
        .set_unchecked(part, "Position", Value::Vector3([4.0, 5.0, 6.0]))
        .unwrap();
    let stored: Vec<&str> = model.properties(part).unwrap().map(|(n, _)| n).collect();
    assert_eq!(stored, ["CFrame"]);
    assert_eq!(vector(&model, part, "Position"), [4.0, 5.0, 6.0]);
}

#[test]
fn a_view_still_checks_the_type() {
    let mut model = model();
    let part = model.create("Part").unwrap();
    let error = model.set(part, "Position", Value::Number(1.0)).unwrap_err();
    assert!(
        matches!(error, placewright_core::Error::WrongType { .. }),
        "{error:?}"
    );
}

const TIME: [&str; 2] = ["TimeOfDay", "ClockTime"];

fn clock(model: &DataModel, lighting: InstanceId) -> (f64, String) {
    let hours = match model.get(lighting, "ClockTime").unwrap() {
        Value::Number(hours) => hours,
        other => panic!("ClockTime is {other:?}"),
    };
    let text = match model.get(lighting, "TimeOfDay").unwrap() {
        Value::String(text) => text.to_string(),
        other => panic!("TimeOfDay is {other:?}"),
    };
    (hours, text)
}

#[test]
fn clock_time_and_time_of_day_are_one_value() {
    let mut model = model();
    let lighting = model.create_service("Lighting").unwrap();
    assert_eq!(clock(&model, lighting), (14.0, "14:00:00".to_owned()));
    let log = record(&mut model, lighting, &TIME);

    model
        .set(lighting, "ClockTime", Value::Number(6.5))
        .unwrap();
    assert_eq!(fired(&mut model, &log), each(&TIME));
    assert_eq!(clock(&model, lighting), (6.5, "06:30:00".to_owned()));

    model
        .set(lighting, "TimeOfDay", Value::string("18:15:30"))
        .unwrap();
    assert_eq!(fired(&mut model, &log), each(&TIME));
    let (hours, text) = clock(&model, lighting);
    assert_eq!(text, "18:15:30");
    // A 32-bit float.
    assert_eq!(hours, f64::from(18.258_333_f32));

    // Past the end of the day is midnight, not wrapped round.
    model
        .set(lighting, "ClockTime", Value::Number(25.5))
        .unwrap();
    assert_eq!(fired(&mut model, &log), each(&TIME));
    assert_eq!(clock(&model, lighting), (0.0, "00:00:00".to_owned()));

    // Text past the end of the day does wrap round.
    model
        .set(lighting, "TimeOfDay", Value::string("30:00:00"))
        .unwrap();
    assert_eq!(fired(&mut model, &log), each(&TIME));
    assert_eq!(clock(&model, lighting), (6.0, "06:00:00".to_owned()));

    // An integer is accepted where a number is wanted, as for any property.
    model.set(lighting, "ClockTime", Value::Int(12)).unwrap();
    assert_eq!(fired(&mut model, &log), each(&TIME));
    assert_eq!(clock(&model, lighting), (12.0, "12:00:00".to_owned()));

    let stored: Vec<&str> = model
        .properties(lighting)
        .unwrap()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(stored, ["TimeOfDay"]);
}

#[test]
fn the_same_time_fires_nothing() {
    let mut model = model();
    let lighting = model.create_service("Lighting").unwrap();
    model
        .set(lighting, "ClockTime", Value::Number(6.5))
        .unwrap();
    let log = record(&mut model, lighting, &TIME);

    model
        .set(lighting, "ClockTime", Value::Number(6.5))
        .unwrap();
    model
        .set(lighting, "TimeOfDay", Value::string("06:30:00"))
        .unwrap();
    // The same time written another way.
    model
        .set(lighting, "TimeOfDay", Value::string("6:30"))
        .unwrap();
    assert_eq!(fired(&mut model, &log), Vec::<String>::new());
    assert_eq!(clock(&model, lighting), (6.5, "06:30:00".to_owned()));
}

#[test]
fn a_content_id_is_a_view_of_its_content() {
    let mut model = model();
    let uri = "rbxassetid://1";
    let pairs = [
        ("Decal", "Texture", "TextureContent"),
        ("Texture", "Texture", "TextureContent"),
        ("Sky", "SkyboxBk", "SkyboxBackContent"),
        ("Sky", "SkyboxDn", "SkyboxDownContent"),
        ("Sky", "SkyboxFt", "SkyboxFrontContent"),
        ("Sky", "SkyboxLf", "SkyboxLeftContent"),
        ("Sky", "SkyboxRt", "SkyboxRightContent"),
        ("Sky", "SkyboxUp", "SkyboxUpContent"),
        ("Sky", "SunTextureId", "SunTextureContent"),
        ("Sky", "MoonTextureId", "MoonTextureContent"),
        ("MeshPart", "TextureID", "TextureContent"),
    ];
    for (class, id, content) in pairs {
        let what = format!("{class}.{id}");
        let instance = model.create(class).unwrap();
        let log = record(&mut model, instance, &[id, content]);
        let order = each(&[content, id]);

        model.set(instance, id, Value::string(uri)).unwrap();
        assert_eq!(fired(&mut model, &log), order, "{what}");
        assert_eq!(
            model.get(instance, content).unwrap(),
            Value::Content(Some(uri.into())),
            "{what}"
        );
        assert_eq!(model.get(instance, id).unwrap(), Value::string(uri));

        // The same value, through either name, fires nothing.
        model.set(instance, id, Value::string(uri)).unwrap();
        model
            .set(instance, content, Value::Content(Some(uri.into())))
            .unwrap();
        assert_eq!(fired(&mut model, &log), Vec::<String>::new(), "{what}");

        model.set(instance, content, Value::Content(None)).unwrap();
        assert_eq!(fired(&mut model, &log), order, "{what}");
        assert_eq!(model.get(instance, id).unwrap(), Value::string(""));

        let stored: Vec<&str> = model
            .properties(instance)
            .unwrap()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(stored, [content], "{what}");
    }
}

#[test]
fn a_content_id_reads_the_default_of_its_content() {
    let mut model = model();
    let sky = model.create("Sky").unwrap();
    assert_eq!(
        model.get(sky, "SunTextureId").unwrap(),
        Value::string("rbxasset://sky/sun.jpg")
    );
    assert_eq!(
        model.get(sky, "SkyboxBk").unwrap(),
        Value::string("rbxasset://textures/sky/sky512_bk.tex")
    );
    let decal = model.create("Decal").unwrap();
    assert_eq!(model.get(decal, "Texture").unwrap(), Value::string(""));
}

#[test]
fn only_what_the_class_data_links_is_linked() {
    let db = CLASSES.with(Rc::clone);
    // A decal's colour map is its own value, not another name for its texture.
    let texture = db.link("Decal", "Texture").unwrap();
    assert_eq!(&*texture.stored, "TextureContent");
    let fires: Vec<&str> = texture.fires.iter().map(|name| &**name).collect();
    assert_eq!(fires, ["TextureContent", "Texture"]);
    assert_eq!(
        &*db.link("Decal", "ColorMap").unwrap().stored,
        "ColorMapContent"
    );
    // A migration that cannot be run backwards is not a link.
    assert!(db.link("Part", "Size").is_none());
}

fn text_label(model: &mut DataModel) -> InstanceId {
    model.create("TextLabel").unwrap()
}

#[test]
fn font_and_font_face_change_together() {
    let mut model = model();
    let label = text_label(&mut model);
    let log = record(&mut model, label, &["FontFace", "Font"]);
    model
        .set(label, "Font", Value::enum_item("Font", 19))
        .unwrap();
    let Value::Font(face) = model.get(label, "FontFace").unwrap() else {
        panic!("no face");
    };
    assert_eq!(&*face.family, "rbxasset://fonts/families/GothamSSm.json");
    assert_eq!(face.weight, 700);
    assert_eq!(fired(&mut model, &log), each(&["FontFace", "Font"]));

    let thin = placewright_core::value::Font {
        weight: 100,
        ..face
    };
    model.set(label, "FontFace", Value::Font(thin)).unwrap();
    assert_eq!(
        model.get(label, "Font"),
        Ok(Value::enum_item(
            "Font",
            placewright_classdata::UNKNOWN_FONT
        ))
    );
}

#[test]
fn a_font_size_is_the_text_size() {
    let mut model = model();
    let label = text_label(&mut model);
    let classes = CLASSES.with(Rc::clone);
    let info = classes.enum_info("FontSize").unwrap();
    for item in info.items() {
        let value = Value::enum_item("FontSize", item.value);
        model.set(label, "FontSize", value.clone()).unwrap();
        let size: f64 = item.name.strip_prefix("Size").unwrap().parse().unwrap();
        assert_eq!(model.get(label, "TextSize"), Ok(Value::Number(size)));
        assert_eq!(model.get(label, "FontSize"), Ok(value));
    }
    // One between two is the larger, as Studio has it.
    for (size, item) in [(20.0, "Size24"), (100.0, "Size96")] {
        model.set(label, "TextSize", Value::Number(size)).unwrap();
        let item = info.items().iter().find(|known| &*known.name == item);
        let value = Value::enum_item("FontSize", item.unwrap().value);
        assert_eq!(model.get(label, "FontSize"), Ok(value));
    }
    model.set(label, "TextWrap", Value::Bool(true)).unwrap();
    assert_eq!(model.get(label, "TextWrapped"), Ok(Value::Bool(true)));
}

#[test]
fn each_font_item_reads_back_and_is_the_file_readers_face() {
    let classes = CLASSES.with(Rc::clone);
    let info = classes.enum_info("Font").unwrap();
    for item in info.items() {
        let Some(face) = placewright_classdata::font_of_item(item.value) else {
            assert_eq!(&*item.name, "Unknown", "an item without a face");
            continue;
        };
        assert_eq!(placewright_classdata::item_of_font(&face), item.value);
    }
}

#[test]
fn the_corner_radius_is_all_four() {
    use placewright_core::value::UDim;
    let mut model = model();
    let corner = model.create("UICorner").unwrap();
    let radius = Value::UDim(UDim {
        scale: 0.5,
        offset: 2,
    });
    model.set(corner, "CornerRadius", radius.clone()).unwrap();
    for name in [
        "TopLeftRadius",
        "TopRightRadius",
        "BottomRightRadius",
        "BottomLeftRadius",
        "CornerRadius",
    ] {
        assert_eq!(model.get(corner, name), Ok(radius.clone()), "{name}");
    }
}

#[test]
fn ignoring_the_inset_is_a_view_of_the_screen_insets() {
    let mut model = model();
    let gui = model.create("ScreenGui").unwrap();
    let insets = |number| Ok(Value::enum_item("ScreenInsets", number));
    assert_eq!(model.get(gui, "IgnoreGuiInset"), Ok(Value::Bool(false)));
    model.set(gui, "IgnoreGuiInset", Value::Bool(true)).unwrap();
    assert_eq!(model.get(gui, "ScreenInsets"), insets(1));
    assert_eq!(model.get(gui, "IgnoreGuiInset"), Ok(Value::Bool(true)));
    model
        .set(gui, "IgnoreGuiInset", Value::Bool(false))
        .unwrap();
    assert_eq!(model.get(gui, "ScreenInsets"), insets(2));
    // None (0) is left alone by true.
    model
        .set(gui, "ScreenInsets", Value::enum_item("ScreenInsets", 0))
        .unwrap();
    model.set(gui, "IgnoreGuiInset", Value::Bool(true)).unwrap();
    assert_eq!(model.get(gui, "ScreenInsets"), insets(0));
}

#[test]
fn a_mesh_part_tells_how_large_its_mesh_was_made() {
    let mut model = model();
    let part = model.create_unchecked("MeshPart").unwrap();
    let size = Value::Vector3([4.0, 5.0, 6.0]);
    model.set_unchecked(part, "InitialSize", size).unwrap();
    let larger = Value::Vector3([8.0, 10.0, 12.0]);
    model.set_unchecked(part, "Size", larger).unwrap();
    assert_eq!(vector(&model, part, "MeshSize"), [4.0, 5.0, 6.0]);
}

#[test]
fn the_axes_of_a_drag_detector_are_its_orientation() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let detector = model.create("DragDetector").unwrap();
    let near = |model: &DataModel, name: &str, wanted: [f32; 3]| {
        let Ok(Value::Vector3(found)) = model.get(detector, name) else {
            panic!("{name}");
        };
        let off = [0, 1, 2].map(|i| (found[i] - wanted[i]).abs());
        assert!(off.iter().all(|off| *off < 1e-3), "{name} is {found:?}");
    };
    // By default it moves along the vertical, or on the level.
    near(&model, "Axis", [0.0, 1.0, 0.0]);
    let along = Value::Vector3([0.0, 0.0, 2.0]);
    model.set(detector, "Axis", along).unwrap();
    near(&model, "Axis", [0.0, 0.0, 1.0]);
    model
        .set(detector, "Orientation", Value::Vector3([0.0; 3]))
        .unwrap();
    near(&model, "Axis", [1.0, 0.0, 0.0]);
    near(&model, "SecondaryAxis", [0.0, 1.0, 0.0]);
}

/// Every way to set `TextScaled` and `TextWrapped`, as measured in Studio: what each
/// comes to, and what fires in which order. `TextWrap` never tells of itself.
#[test]
fn scaled_text_is_wrapped() {
    const NAMES: [&str; 3] = ["TextScaled", "TextWrapped", "TextWrap"];
    let (scaled, wrapped) = ("TextScaled", "TextWrapped");
    // Before, what is set and to what, after, and what fires.
    type Row = (
        [bool; 2],
        &'static str,
        bool,
        [bool; 2],
        &'static [&'static str],
    );
    let rows: [Row; 12] = [
        (
            [false, false],
            scaled,
            true,
            [true, true],
            &["TextScaled", "TextWrapped"],
        ),
        ([false, false], scaled, false, [false, false], &[]),
        (
            [false, false],
            wrapped,
            true,
            [false, true],
            &["TextWrapped"],
        ),
        ([false, false], wrapped, false, [false, false], &[]),
        ([false, true], scaled, true, [true, true], &["TextScaled"]),
        ([false, true], scaled, false, [false, true], &[]),
        ([false, true], wrapped, true, [false, true], &[]),
        (
            [false, true],
            wrapped,
            false,
            [false, false],
            &["TextWrapped"],
        ),
        ([true, true], scaled, true, [true, true], &[]),
        ([true, true], scaled, false, [false, true], &["TextScaled"]),
        ([true, true], wrapped, true, [true, true], &[]),
        (
            [true, true],
            wrapped,
            false,
            [false, false],
            &["TextWrapped", "TextScaled"],
        ),
    ];
    let mut model = model();
    for class in ["TextLabel", "TextButton", "TextBox"] {
        for (before, name, to, after, fires) in rows {
            let older = (name == wrapped).then_some("TextWrap");
            for name in [Some(name), older].into_iter().flatten() {
                let case = format!("{class} {before:?}, {name} = {to}");
                let label = model.create(class).unwrap();
                model.set(label, wrapped, Value::Bool(before[1])).unwrap();
                model.set(label, scaled, Value::Bool(before[0])).unwrap();
                let log = record(&mut model, label, &NAMES);
                model.set(label, name, Value::Bool(to)).unwrap();
                let is = [scaled, wrapped].map(|name| model.get(label, name).unwrap());
                assert_eq!(is, after.map(Value::Bool), "{case}");
                assert_eq!(fired(&mut model, &log), each(fires), "{case}");

                let copy = model.clone_tree(label).unwrap();
                let is = [scaled, wrapped].map(|name| model.get(copy, name).unwrap());
                assert_eq!(is, after.map(Value::Bool), "a copy of {case}");
            }
        }
    }
    let label = text_label(&mut model);
    model.set(label, scaled, Value::Bool(true)).unwrap();
    model.reset(label, wrapped).unwrap();
    assert_eq!(model.get(label, scaled), Ok(Value::Bool(false)));
}
