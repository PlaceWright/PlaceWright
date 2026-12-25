//! The `Lighting` service and what it holds, read into frame data.

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_scene::{lighting, post};

fn tree() -> (DataModel, InstanceId) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let service = model.create_service("Lighting").unwrap();
    (model, service)
}

fn held(model: &mut DataModel, class: &str, parent: InstanceId) -> InstanceId {
    let id = model.create(class).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn number(model: &mut DataModel, id: InstanceId, name: &str, value: f64) {
    model.set(id, name, Value::Number(value)).unwrap();
}

#[test]
fn the_older_fog_is_read_as_the_place_has_it() {
    let (mut model, service) = tree();
    number(&mut model, service, "FogStart", 10.0);
    number(&mut model, service, "FogEnd", 90.0);
    let fog = lighting(&model).fog.unwrap();
    assert_eq!((fog.start, fog.end), (10.0, 90.0));
    assert_eq!(fog.color.r, 0.75);
}

#[test]
fn every_member_of_an_atmosphere_is_read() {
    let (mut model, service) = tree();
    let air = held(&mut model, "Atmosphere", service);
    let members = [
        ("Density", 0.5),
        ("Offset", 0.75),
        ("Haze", 2.0),
        ("Glare", 3.0),
        ("StartDistance", 250.0),
    ];
    for (name, value) in members {
        number(&mut model, air, name, value);
    }
    let read = lighting(&model).atmosphere.unwrap();
    let ours = [
        read.density,
        read.offset,
        read.haze,
        read.glare,
        read.start_distance,
    ];
    assert_eq!(ours, members.map(|(_, value)| value as f32));
}

#[test]
fn a_sky_turns_by_its_orientation() {
    let (mut model, service) = tree();
    let sky = held(&mut model, "Sky", service);
    let still = lighting(&model).sky.unwrap().turn;
    assert_eq!(still, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    let quarter = Value::Vector3([0.0, 90.0, 0.0]);
    model.set(sky, "SkyboxOrientation", quarter).unwrap();
    let turn = lighting(&model).sky.unwrap().turn;
    assert!((turn[0][2] - 1.0).abs() < 1e-6 && (turn[1][1] - 1.0).abs() < 1e-6);
}

#[test]
fn shadows_are_as_soft_as_voxels_where_the_style_says_so() {
    let (mut model, service) = tree();
    let quality = |model: &mut DataModel, on: bool| {
        let on = Value::Bool(on);
        model.set(service, "PrioritizeLightingQuality", on).unwrap();
    };
    quality(&mut model, true);
    assert!(!lighting(&model).voxel_shadows);
    quality(&mut model, false);
    let style = |number: u32| Value::enum_item("LightingStyle", number);
    model.set(service, "LightingStyle", style(0)).unwrap();
    assert!(!lighting(&model).voxel_shadows);

    // A place from before there were styles has a technology alone.
    let (mut old, service) = tree();
    let technology = |number: u32| Value::enum_item("Technology", number);
    old.set_unchecked(service, "Technology", technology(3))
        .unwrap();
    assert!(!lighting(&old).voxel_shadows);
    old.set_unchecked(service, "Technology", technology(2))
        .unwrap();
    assert!(lighting(&old).voxel_shadows);
}

#[test]
fn the_grading_put_there_last_is_the_one_that_counts() {
    let (mut model, service) = tree();
    let grade = |model: &mut DataModel, preset: u32| {
        let effect = held(model, "ColorGradingEffect", service);
        let preset = Value::enum_item("TonemapperPreset", preset);
        model.set(effect, "TonemapperPreset", preset).unwrap();
        effect
    };
    let retro = grade(&mut model, 1);
    assert!(post(&model, 0.0).plain_tones);
    grade(&mut model, 0);
    assert!(!post(&model, 0.0).plain_tones);
    model.set_parent(retro, None).unwrap();
    model.set_parent(retro, Some(service)).unwrap();
    assert!(post(&model, 0.0).plain_tones);
}
