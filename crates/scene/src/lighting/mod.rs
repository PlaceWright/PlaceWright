//! The `Lighting` service, its `Sky` and its `Atmosphere`, read into frame data.

pub(crate) mod post;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Atmosphere, Color, Lighting, Sky};

use crate::color;

/// How far the sun's path is tilted from the equator's sky, in degrees.
const TILT: f64 = 23.5;

/// The direction from the scene towards the sun, at unit length.
///
/// `clock_time` is hours after midnight and `latitude` is `GeographicLatitude`, in
/// degrees. The sun goes round the world's Z axis once a day: it is in +X at 06:00,
/// highest at noon and in -X at 18:00. The latitude leans that circle along Z; at 23.5
/// the sun passes straight overhead. These are the numbers `Lighting:GetSunDirection`
/// gives in Studio.
pub fn sun_direction(clock_time: f64, latitude: f64) -> [f32; 3] {
    let turn = clock_time / 24.0 * std::f64::consts::TAU;
    let lean = (latitude - TILT).to_radians();
    [
        (lean.cos() * turn.sin()) as f32,
        (-lean.cos() * turn.cos()) as f32,
        lean.sin() as f32,
    ]
}

/// The direction from the scene towards the moon: across the day's circle from the
/// sun, as `Lighting:GetMoonDirection` gives it.
pub fn moon_direction(clock_time: f64, latitude: f64) -> [f32; 3] {
    let [x, y, z] = sun_direction(clock_time, latitude);
    [-x, -y, z]
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-4)
    }

    /// Each row is a latitude, a clock time and what `Lighting:GetSunDirection` gave
    /// for them in Studio.
    #[test]
    fn the_sun_is_where_studio_has_it() {
        let measured = [
            (0.0, 14.5, [-0.55828, 0.72756, -0.39873]),
            (41.73, 9.0, [0.67161, 0.67161, 0.31284]),
            (90.0, 0.0, [0.0, -0.39875, 0.91706]),
            (-30.0, 18.0, [-0.59485, 0.0, -0.80384]),
        ];
        for (latitude, clock_time, direction) in measured {
            let ours = sun_direction(clock_time, latitude);
            assert!(close(ours, direction), "{latitude} {clock_time}: {ours:?}");
        }
    }

    #[test]
    fn the_sun_is_overhead_at_noon_on_the_tilt() {
        assert!(close(sun_direction(12.0, 23.5), [0.0, 1.0, 0.0]));
        assert!(close(sun_direction(6.0, 23.5), [1.0, 0.0, 0.0]));
    }

    #[test]
    fn the_moon_is_across_the_circle_from_the_sun() {
        let [x, y, z] = sun_direction(14.5, 0.0);
        assert_eq!(moon_direction(14.5, 0.0), [-x, -y, z]);
        assert!(moon_direction(0.0, 0.0)[1] > 0.9);
    }
}
