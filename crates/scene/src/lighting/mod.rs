//! The `Lighting` service, its `Sky` and its `Atmosphere`, read into frame data.

pub(crate) mod post;

use placewright_core::lighting::{moon_direction, sun_direction};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Atmosphere, Color, Fog, Lighting, Sky};

use crate::color;

/// The light on the scene, from the `Lighting` service and its first `Sky` and
/// `Atmosphere` children. A place with no `Lighting` gets plain daylight.
pub fn lighting(model: &DataModel) -> Lighting {
    let Some(service) = model.service("Lighting") else {
        return Lighting::default();
    };
    let plain = Lighting::default();
    let of = model.read(service);
    let clock_time = f64::from(of.number("ClockTime", 14.0));
    let latitude = f64::from(of.number("GeographicLatitude", 0.0));
    Lighting {
        sun_direction: sun_direction(clock_time, latitude),
        moon_direction: moon_direction(clock_time, latitude),
        brightness: of.number("Brightness", plain.brightness),
        ambient: color(of, "Ambient", plain.ambient),
        outdoor_ambient: color(of, "OutdoorAmbient", plain.outdoor_ambient),
        color_shift_top: color(of, "ColorShift_Top", plain.color_shift_top),
        color_shift_bottom: color(of, "ColorShift_Bottom", plain.color_shift_bottom),
        global_shadows: of.flag("GlobalShadows", plain.global_shadows),
        shadow_softness: of.number("ShadowSoftness", plain.shadow_softness),
        voxel_shadows: voxel_shadows(model, service),
        exposure_compensation: of.number("ExposureCompensation", 0.0),
        environment_diffuse_scale: of.number("EnvironmentDiffuseScale", 0.0),
        environment_specular_scale: of.number("EnvironmentSpecularScale", 0.0),
        atmosphere: child(model, service, "Atmosphere").map(|id| atmosphere(model, id)),
        fog: Some(Fog {
            color: color(of, "FogColor", FOG_COLOR),
            start: of.number("FogStart", 0.0),
            end: of.number("FogEnd", 100_000.0),
        }),
        sky: child(model, service, "Sky").map(|id| sky(model, id)),
        plain: None,
    }
}

const FOG_COLOR: Color = Color::new(0.75, 0.75, 0.75);

/// Whether the place's lighting is of the kind that keeps light in voxels, whose
/// shadows have wide edges: a `LightingStyle` of `Soft` that does not ask for quality,
/// or, in a place saved before there was such a style, a `Technology` older than
/// shadow maps.
fn voxel_shadows(model: &DataModel, service: InstanceId) -> bool {
    const SOFT: u32 = 1;
    const SHADOW_MAP: u32 = 3;
    let of = model.read(service);
    let styled = ["LightingStyle", "PrioritizeLightingQuality"]
        .into_iter()
        .any(|name| model.is_modified(service, name) == Ok(true));
    if styled {
        of.item("LightingStyle", SOFT) == SOFT && !of.flag("PrioritizeLightingQuality", false)
    } else {
        of.item("Technology", SHADOW_MAP) < SHADOW_MAP
    }
}

fn atmosphere(model: &DataModel, id: InstanceId) -> Atmosphere {
    let number = |name: &str| model.read(id).number(name, 0.0);
    let color = |name: &str| color(model.read(id), name, Color::WHITE);
    Atmosphere {
        density: number("Density"),
        offset: number("Offset"),
        color: color("Color"),
        decay: color("Decay"),
        glare: number("Glare"),
        haze: number("Haze"),
        start_distance: number("StartDistance"),
    }
}

pub(crate) fn sky(model: &DataModel, id: InstanceId) -> Sky {
    let image = |name: &str| match model.get(id, name) {
        Ok(Value::Content(image)) => image,
        _ => None,
    };
    let of = model.read(id);
    let number = |name: &str| of.number(name, 0.0);
    Sky {
        back: image("SkyboxBackContent"),
        down: image("SkyboxDownContent"),
        front: image("SkyboxFrontContent"),
        left: image("SkyboxLeftContent"),
        right: image("SkyboxRightContent"),
        up: image("SkyboxUpContent"),
        sun: image("SunTextureContent"),
        moon: image("MoonTextureContent"),
        sun_angular_size: number("SunAngularSize"),
        moon_angular_size: number("MoonAngularSize"),
        star_count: number("StarCount").max(0.0) as u32,
        celestial_bodies_shown: of.flag("CelestialBodiesShown", true),
        turn: CFrame::from_orientation(of.finite_vector("SkyboxOrientation").unwrap_or_default())
            .rotation,
    }
}

pub(crate) fn child(model: &DataModel, parent: InstanceId, class: &str) -> Option<InstanceId> {
    model.find_first_child_of_class(parent, class).ok()?
}
