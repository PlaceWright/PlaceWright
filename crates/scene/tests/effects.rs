//! The effects of the effects place, read and run from its tree.

#![allow(clippy::disallowed_methods)] // A test reads its fixture from disk.

use std::rc::Rc;

use placewright_core::effects::EffectCommand;
use placewright_core::{DataModel, InstanceId};
use placewright_render::{Camera, Detail, EffectKind, Effects, LightShape, Transform};
use placewright_scene::effects::EffectsCache;

fn place() -> DataModel {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/places/09-effects/Effects.rbxlx"
    );
    let classes = Rc::new(placewright_classdata::class_db());
    placewright_place::load(&std::fs::read(path).unwrap(), &classes).unwrap()
}

/// The instance of `class` under the station named `station`.
fn at(model: &DataModel, station: &str, class: &str) -> InstanceId {
    let workspace = model.service("Workspace").unwrap();
    let all = model.descendants(workspace).unwrap();
    let folder = all
        .iter()
        .find(|id| model.name(**id).is_ok_and(|name| &*name == station))
        .unwrap();
    let inside = model.descendants(*folder).unwrap();
    *inside
        .iter()
        .find(|id| model.is_a(**id, class) == Ok(true))
        .unwrap()
}

/// What an eye 28 studs before a row sees after `seconds`.
fn seen(model: &DataModel, x: f32, z: f32, seconds: u32) -> Rc<Effects> {
    let camera = Camera {
        transform: Transform::at([x, 8.0, z + 28.0]),
        ..Camera::default()
    };
    let mut cache = EffectsCache::new();
    for _ in 0..seconds * 60 {
        cache.read(model, &camera, 1.0 / 60.0, &[]);
    }
    cache.read(model, &camera, 0.0, &[]).unwrap()
}

/// The batches of an image with this number, with their sprites.
fn sprites(effects: &Effects, number: u32) -> Vec<&[placewright_render::Sprite]> {
    let name = format!(
        "rbxassetid://{}",
        900_090_000_000_000_u64 + u64::from(number)
    );
    effects
        .batches
        .iter()
        .filter(|batch| batch.kind == EffectKind::Sprites && batch.image.as_deref() == Some(&name))
        .map(|batch| &effects.sprites[batch.range.start as usize..batch.range.end as usize])
        .collect()
}

#[test]
fn the_flipbook_row_shows_one_frame_of_each_sheet() {
    let model = place();
    let effects = seen(&model, -44.0, -190.0, 7);
    let sheets = sprites(&effects, 7);
    assert!(sheets.len() >= 4, "{}", sheets.len());
    for sheet in sheets {
        assert_eq!(sheet.len(), 1);
        assert_eq!(sheet[0].frame_size, [0.5, 0.5]);
    }
    // The whole sheet, for the one with no layout.
    assert!(sprites(&effects, 5)
        .iter()
        .any(|sheet| sheet[0].frame_size == [1.0, 1.0]));
}

#[test]
fn beams_and_lights_are_read_where_they_are() {
    let model = place();
    let effects = seen(&model, 20.0, -240.0, 1);
    let ribbons = effects
        .batches
        .iter()
        .filter(|batch| batch.kind == EffectKind::Ribbons && batch.middle[2] == -240.0);
    assert!(ribbons.count() >= 5);

    let effects = seen(&model, 24.0, -390.0, 1);
    let shapes = |kind: fn(&LightShape) -> bool| {
        effects
            .lights
            .iter()
            .filter(|light| kind(&light.shape))
            .count()
    };
    assert!(shapes(|shape| matches!(shape, LightShape::Point)) > 0);
    assert!(shapes(|shape| matches!(shape, LightShape::Spot { .. })) > 0);
    assert!(shapes(|shape| matches!(shape, LightShape::Surface { .. })) > 0);
}

#[test]
fn a_script_command_reaches_the_emitter_and_a_change_is_seen() {
    let mut model = place();
    let emitter = at(&model, "EmitBurst", "ParticleEmitter");
    let camera = Camera::default();
    let mut cache = EffectsCache::new();
    cache.read(&model, &camera, 0.0, &[]);
    assert_eq!(cache.particles(), 0);
    let emit = EffectCommand::Emit { emitter, count: 20 };
    cache.read(&model, &camera, 0.0, &[emit]);
    assert_eq!(cache.particles(), 20);
    cache.read(
        &model,
        &camera,
        0.0,
        &[EffectCommand::Clear { effect: emitter }],
    );
    assert_eq!(cache.particles(), 0);
    // One taken out of the tree is shown no more.
    cache.read(&model, &camera, 0.0, &[emit]);
    model.destroy(emitter).unwrap();
    cache.read(&model, &camera, 0.0, &[]);
    assert_eq!(cache.particles(), 0);
}

#[test]
fn a_budget_holds_the_particles_and_a_place_with_none_gives_nothing() {
    let model = place();
    let mut cache = EffectsCache::new();
    cache.set_detail(&Detail {
        particles: 100,
        ..Detail::FULL
    });
    for _ in 0..240 {
        cache.read(&model, &Camera::default(), 1.0 / 60.0, &[]);
        assert!(cache.particles() <= 100);
    }
    let empty = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let nothing = EffectsCache::new().read(&empty, &Camera::default(), 1.0, &[]);
    assert!(nothing.is_none());
}
