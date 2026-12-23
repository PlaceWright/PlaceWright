//! The `Lighting` service, its `Sky` and its `Atmosphere`, read into frame data.

pub(crate) mod post;

use placewright_core::lighting::{moon_direction, sun_direction};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Atmosphere, Color, Lighting, Sky};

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
        exposure_compensation: of.number("ExposureCompensation", 0.0),
        environment_diffuse_scale: of.number("EnvironmentDiffuseScale", 0.0),
        environment_specular_scale: of.number("EnvironmentSpecularScale", 0.0),
        atmosphere: child(model, service, "Atmosphere").map(|id| atmosphere(model, id)),
        sky: child(model, service, "Sky").map(|id| sky(model, id)),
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
    }
}

fn sky(model: &DataModel, id: InstanceId) -> Sky {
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
    }
}

pub(crate) fn child(model: &DataModel, parent: InstanceId, class: &str) -> Option<InstanceId> {
    model.find_first_child_of_class(parent, class).ok()?
}
