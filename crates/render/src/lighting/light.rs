//! What a frame's lighting does to the picture.
//!
//! A [`Lighting`] states what the place asks for. This turns it into the numbers the
//! shaders use. The strengths below are fitted to how the Baseplate looks in Studio at
//! several times of day; public documentation gives no formulas. Nothing here touches
//! the device.

use crate::frame::plan::srgb_to_linear;
use crate::{Color, Lighting};

/// The sun's light on a face square to it, for each unit of `Brightness`.
const SUN_PER_BRIGHTNESS: f32 = 0.859;
/// The moon's light, as a share of what the sun would give.
const MOON_SHARE: f32 = 0.196;
/// The share of the moon's light a shadow takes away. The sun's shadows take it all.
const MOON_SHADOW: f32 = 0.3;
/// How high the sun or moon must be, as the sine of its height, to give its full
/// light. Below that the light fades, and is gone at the horizon.
const FULL_LIGHT_HEIGHT: f32 = 0.05;
/// The sky's own light on the scene, for each unit of `EnvironmentDiffuseScale`, as a
/// multiple of what the sky's images hold.
const SKY_LIGHT: f32 = 1.73;
/// How much of the larger of `Ambient` and `OutdoorAmbient` reaches every face.
const AMBIENT_SHARE: f32 = 1.62;
/// The sky at night, where by day its images show: all but black, a little blue.
const NIGHT_SKY: [f32; 3] = [0.0005, 0.0018, 0.0030];
/// The haze's colour, as a multiple of the atmosphere's `Color` times the sky's light
/// from the way one looks.
const HAZE_GAIN: f32 = 5.1;
/// How thick the haze is in one stud, for each unit of `Density`: one over how many
/// studs of it leave 1/e of the light. The shaders' `through_haze` is the rule.
const HAZE_PER_STUD: f32 = 0.002;
/// How rough a face is, 0 to 1: every part is drawn as plastic.
const ROUGHNESS: f32 = 0.28;
/// How much of the sky's light a face mirrors seen square on, and how much more seen
/// at a glance, for each unit of `EnvironmentSpecularScale`.
const MIRROR: f32 = 0.12;
const MIRROR_AT_A_GLANCE: f32 = 0.3;

/// The numbers the shaders light a frame with. Colours are linear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lit {
    /// Towards whichever of the sun and the moon lights the scene.
    pub towards_light: [f32; 3],
    /// That light on a face square to it.
    pub light: [f32; 3],
    /// How rough a face is, which spreads the light's glint.
    pub roughness: f32,
    /// The share of its light a shadow takes away, or 0 if it casts none.
    pub shadow: f32,
    /// The light every face gets.
    pub ambient: [f32; 3],
    /// What the sky's light is multiplied by to light a face turned to it.
    pub sky_light: f32,
    /// How much of the sky's light a face mirrors seen square on, and how much more
    /// seen at a glance.
    pub mirror: f32,
    pub mirror_at_a_glance: f32,
    /// How much of the day is in the sky: 1 by day, 0 at night.
    pub day: f32,
    /// The sky's colour at night.
    pub night_sky: [f32; 3],
    /// How visible the stars are, 0 to 1.
    pub stars: f32,
    /// How bright the moon's image is, 0 to 1.
    pub moon: f32,
    /// What the whole picture is multiplied by.
    pub exposure: f32,
    /// What the sky's light is multiplied by to give the haze's colour, and the share
    /// of light the haze takes in one stud.
    pub haze: [f32; 3],
    pub haze_per_stud: f32,
}

fn linear(color: Color) -> [f32; 3] {
    [
        srgb_to_linear(color.r),
        srgb_to_linear(color.g),
        srgb_to_linear(color.b),
    ]
}

fn smoothstep(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A direction at unit length, or straight up if it has none.
pub(crate) fn unit(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length.is_finite() && length > 0.0 {
        [v[0] / length, v[1] / length, v[2] / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// How much of the day is in the sky for a sun this high, as the sine of its height:
/// 1 by day, 0 at night.
pub(crate) fn daylight(sun_height: f32) -> f32 {
    smoothstep(-0.14, 0.06, sun_height)
}

impl Lit {
    pub fn new(lighting: &Lighting) -> Lit {
        let sun = unit(lighting.sun_direction);
        let moon = unit(lighting.moon_direction);
        let day = daylight(sun[1]);
        let brightness = lighting.brightness.max(0.0);

        // The sun lights the scene while it is up; then the moon does. Either fades to
        // nothing at the horizon, so the change from one to the other is not seen.
        let (towards_light, strength, shadow) = if sun[1] >= 0.0 {
            (sun, 1.0, 1.0)
        } else {
            (moon, MOON_SHARE, MOON_SHADOW)
        };
        let risen = smoothstep(0.0, FULL_LIGHT_HEIGHT, towards_light[1]);
        let shift = linear(lighting.color_shift_top);
        let power = brightness * SUN_PER_BRIGHTNESS * strength * risen;
        let light = shift.map(|shift| power * (1.0 + shift));

        let (indoor, outdoor) = (linear(lighting.ambient), linear(lighting.outdoor_ambient));
        let ambient = [0, 1, 2].map(|i| AMBIENT_SHARE * indoor[i].max(outdoor[i]));

        let (haze, haze_per_stud) = match &lighting.atmosphere {
            Some(air) => (
                linear(air.color).map(|channel| channel * HAZE_GAIN),
                air.density.clamp(0.0, 1.0) * HAZE_PER_STUD,
            ),
            None => ([0.0; 3], 0.0),
        };

        Lit {
            towards_light,
            light,
            roughness: ROUGHNESS,
            shadow: if lighting.global_shadows { shadow } else { 0.0 },
            ambient,
            sky_light: SKY_LIGHT * lighting.environment_diffuse_scale.clamp(0.0, 1.0),
            mirror: MIRROR * lighting.environment_specular_scale.clamp(0.0, 1.0),
            mirror_at_a_glance: MIRROR_AT_A_GLANCE
                * lighting.environment_specular_scale.clamp(0.0, 1.0),
            day,
            night_sky: NIGHT_SKY,
            stars: 1.0 - smoothstep(-0.1, 0.25, sun[1]),
            moon: 1.0 - 0.9 * day,
            exposure: 2f32.powf(lighting.exposure_compensation.clamp(-10.0, 10.0)),
            haze,
            haze_per_stud,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Atmosphere;

    fn at(sun: [f32; 3]) -> Lighting {
        Lighting {
            sun_direction: sun,
            moon_direction: [-sun[0], -sun[1], sun[2]],
            brightness: 3.0,
            ..Lighting::default()
        }
    }

    fn sum(v: [f32; 3]) -> f32 {
        v[0] + v[1] + v[2]
    }

    #[test]
    fn by_day_the_sun_lights_the_scene() {
        let lit = Lit::new(&at([-0.558, 0.728, -0.399]));
        assert!((lit.towards_light[1] - 0.728).abs() < 1e-3);
        assert!(lit.towards_light[0] < 0.0);
        assert_eq!(lit.light[0], lit.light[2]);
        assert_eq!(lit.day, 1.0);
        assert_eq!(lit.stars, 0.0);
        assert!(lit.moon < 0.2);
    }

    #[test]
    fn at_night_the_moon_lights_it_and_far_less() {
        let day = Lit::new(&at([-0.558, 0.728, -0.399]));
        let night = Lit::new(&at([0.0, -0.917, -0.399]));
        assert!(night.towards_light[1] > 0.9);
        assert!(sum(night.light) > 0.0);
        assert!(sum(night.light) < 0.3 * sum(day.light));
        assert_eq!(night.day, 0.0);
        assert_eq!(night.stars, 1.0);
        assert_eq!(night.moon, 1.0);
    }

    #[test]
    fn the_light_is_gone_as_its_source_meets_the_horizon() {
        let dusk = Lit::new(&at([-0.917, 0.0, -0.399]));
        assert_eq!(sum(dusk.light), 0.0);
        let low = Lit::new(&at([0.909, 0.12, -0.399]));
        let high = Lit::new(&at([0.0, 0.917, -0.399]));
        assert!(sum(low.light) > 0.0 && sum(low.light) <= sum(high.light));
        let barely = Lit::new(&at([0.999, 0.02, -0.03]));
        assert!(sum(barely.light) > 0.0 && sum(barely.light) < sum(high.light));
        assert!(dusk.day < high.day && dusk.day > 0.0);
    }

    #[test]
    fn brightness_scales_the_light_and_exposure_doubles_by_the_stop() {
        let mut lighting = at([0.0, 1.0, 0.0]);
        let three = Lit::new(&lighting);
        lighting.brightness = 1.5;
        lighting.exposure_compensation = 2.0;
        let half = Lit::new(&lighting);
        assert!((sum(three.light) - 2.0 * sum(half.light)).abs() < 1e-5);
        assert_eq!(three.exposure, 1.0);
        assert_eq!(half.exposure, 4.0);
    }

    #[test]
    fn the_larger_ambient_is_used_and_a_tint_colours_the_light() {
        let mut lighting = at([0.0, 1.0, 0.0]);
        lighting.ambient = Color::new(1.0, 0.0, 0.0);
        lighting.outdoor_ambient = Color::new(0.0, 0.0, 1.0);
        lighting.color_shift_top = Color::new(1.0, 0.0, 0.0);
        let lit = Lit::new(&lighting);
        assert_eq!(lit.ambient, [AMBIENT_SHARE, 0.0, AMBIENT_SHARE]);
        assert!(lit.light[0] > lit.light[1] && lit.light[1] == lit.light[2]);
    }

    #[test]
    fn haze_comes_from_the_atmosphere_and_shadows_from_the_switch() {
        let mut lighting = at([0.0, 1.0, 0.0]);
        let clear = Lit::new(&lighting);
        assert_eq!(clear.haze_per_stud, 0.0);
        assert_eq!(clear.shadow, 0.0);
        lighting.global_shadows = true;
        lighting.atmosphere = Some(Atmosphere {
            density: 0.3,
            offset: 0.25,
            color: Color::WHITE,
            decay: Color::WHITE,
            glare: 0.0,
            haze: 0.0,
        });
        let hazy = Lit::new(&lighting);
        assert_eq!(hazy.shadow, 1.0);
        lighting.sun_direction = [0.0, -1.0, 0.0];
        lighting.moon_direction = [0.0, 1.0, 0.0];
        assert_eq!(Lit::new(&lighting).shadow, MOON_SHADOW);
        assert!((hazy.haze_per_stud - 0.3 * HAZE_PER_STUD).abs() < 1e-9);
        assert_eq!(hazy.haze, [HAZE_GAIN; 3]);
    }

    #[test]
    fn a_direction_with_no_length_is_straight_up() {
        assert_eq!(unit([0.0; 3]), [0.0, 1.0, 0.0]);
        assert_eq!(unit([f32::NAN, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
