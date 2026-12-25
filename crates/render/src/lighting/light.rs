//! What a frame's lighting does to the picture.
//!
//! A [`Lighting`] states what the place asks for. This turns it into the numbers the
//! shaders use. The strengths below are fitted to how the Baseplate looks in Studio at
//! several times of day; public documentation gives no formulas. Nothing here touches
//! the device.

use crate::math::{self, unit_or_up};
use crate::{Atmosphere, Fog, Lighting, PlainLight, Sky, Transform};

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
/// How much thicker the haze is for each unit of `Haze`.
const HAZE_THICKENS: f32 = 0.1;
/// How bright the haze glows round the sun for each unit of `Glare`, as a share of the
/// sun's own light.
const GLARE_GAIN: f32 = 0.35;
/// The `Offset` from which the haze takes nothing from the sky behind what it hides,
/// and how much darker than the sky the haze is at an `Offset` of 1.
const OFFSET_LEVEL: f32 = 0.25;
const OFFSET_DARKENS: f32 = 0.45;
/// The farthest off an `Atmosphere`'s haze begins, in studs.
const FARTHEST_START: f32 = 100_000.0;
/// The light on a face turned from the sun, for each unit of `Brightness` where
/// `ColorShift_Bottom` is white: a quarter of the sun's on a face turned to it.
const BEHIND_PER_BRIGHTNESS: f32 = 0.25 * SUN_PER_BRIGHTNESS;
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
    /// What else there is to the haze.
    pub air: Air,
    /// The light every face under a roof gets, where that is not `ambient`.
    pub indoors: Option<[f32; 3]>,
    /// The light on a face turned square away from the sun or moon.
    pub from_behind: [f32; 3],
    /// The rows of the turn from the world to the sky's images.
    pub sky_turn: [[f32; 3]; 3],
    /// Whether the picture shows light as it is, with no tone curve.
    pub plain: bool,
}

/// The haze, but for its colour and its thickness.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Air {
    /// How far off it begins, in studs.
    pub starts: f32,
    /// The share of what is seen the older fog takes in one stud, or 0 for an
    /// atmosphere's haze.
    pub fog_per_stud: f32,
    /// How hazy the sky is.
    pub haze: f32,
    /// Whether the haze takes the sky's light at the horizon, 1, or where one looks, 0.
    pub levelled: f32,
    /// As `haze`, away from the sun, and how much of that there is.
    pub decay: [f32; 3],
    pub decays: f32,
    /// Its glow round the sun.
    pub glare: [f32; 3],
}

/// The haze of an atmosphere: its colour, its thickness, and the rest. `sunlight` is
/// the sun's light by day.
fn atmosphere(air: &Atmosphere, sunlight: f32) -> ([f32; 3], f32, Air) {
    let haze = air.haze.clamp(0.0, 10.0);
    let glare = air.glare.clamp(0.0, 10.0);
    let offset = air.offset.clamp(0.0, 1.0);
    let past = ((offset - OFFSET_LEVEL) / (1.0 - OFFSET_LEVEL)).max(0.0);
    let gain = HAZE_GAIN * (1.0 - OFFSET_DARKENS * past);
    let tinted = |color: crate::Color| color.linear().map(|channel| channel * gain);
    let glow = if haze > 0.0 {
        GLARE_GAIN * glare * haze.min(1.0) * sunlight
    } else {
        0.0
    };
    (
        tinted(air.color),
        air.density.clamp(0.0, 1.0) * HAZE_PER_STUD * (1.0 + HAZE_THICKENS * haze),
        Air {
            starts: air.start_distance.clamp(0.0, FARTHEST_START),
            fog_per_stud: 0.0,
            haze,
            levelled: (offset / OFFSET_LEVEL).min(1.0),
            decay: tinted(air.decay),
            decays: haze.min(1.0) * glare.min(1.0),
            glare: air.color.linear().map(|channel| channel * glow),
        },
    )
}

/// The older fog: none where it starts and all of it where it ends, in the very colour
/// it names once `exposure` and the tone curve have had their turn.
fn older_fog(fog: &Fog, exposure: f32) -> ([f32; 3], f32, Air) {
    let color = fog
        .color
        .linear()
        .map(|channel| untonemap(channel) / exposure);
    let air = Air {
        starts: fog.start.max(0.0),
        fog_per_stud: 1.0 / (fog.end - fog.start.max(0.0)).max(0.01),
        ..Air::default()
    };
    (color, 0.0, air)
}

/// The shaders' tone curve, and the light it brings to a shown colour, as `lit.wgsl`
/// has them.
const TONE_CONTRAST: f32 = 1.332;
const TONE_BEND: f32 = 1.293;

fn untonemap(shown: f32) -> f32 {
    let bent = shown.clamp(0.0, 0.97).powf(TONE_BEND);
    (bent / (1.0 - bent)).powf(1.0 / (TONE_BEND * TONE_CONTRAST))
}

fn smoothstep(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the day is in the sky for a sun this high, as the sine of its height:
/// 1 by day, 0 at night.
pub(crate) fn daylight(sun_height: f32) -> f32 {
    smoothstep(-0.14, 0.06, sun_height)
}

impl Lit {
    pub fn new(lighting: &Lighting) -> Lit {
        if let Some(plain) = &lighting.plain {
            return Lit::plain(plain, lighting.sky.as_ref());
        }
        let sun = unit_or_up(lighting.sun_direction);
        let moon = unit_or_up(lighting.moon_direction);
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
        let shift = lighting.color_shift_top.linear();
        let power = brightness * SUN_PER_BRIGHTNESS * strength * risen;
        let light = shift.map(|shift| power * (1.0 + shift));

        // `OutdoorAmbient` is never less than `Ambient`, and with no global shadows
        // `Ambient` is everywhere.
        let (indoor, outdoor) = (lighting.ambient.linear(), lighting.outdoor_ambient.linear());
        let indoors = indoor.map(|channel| AMBIENT_SHARE * channel);
        let (ambient, indoors) = if lighting.global_shadows {
            let outdoors = [0, 1, 2].map(|i| AMBIENT_SHARE * indoor[i].max(outdoor[i]));
            (outdoors, (outdoors != indoors).then_some(indoors))
        } else {
            (indoors, None)
        };
        let behind = brightness * BEHIND_PER_BRIGHTNESS * strength * risen;

        let exposure = 2f32.powf(lighting.exposure_compensation.clamp(-5.0, 5.0));
        let sunlight = brightness * SUN_PER_BRIGHTNESS * day;
        // An atmosphere takes the place of the older fog.
        let (haze, haze_per_stud, air) = match (&lighting.atmosphere, &lighting.fog) {
            (Some(air), _) => atmosphere(air, sunlight),
            (None, Some(fog)) => older_fog(fog, exposure),
            (None, None) => ([0.0; 3], 0.0, Air::default()),
        };
        let turn = lighting
            .sky
            .as_ref()
            .map_or(Transform::IDENTITY.rotation, |sky| sky.turn);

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
            exposure,
            haze,
            haze_per_stud,
            air,
            indoors,
            from_behind: lighting
                .color_shift_bottom
                .linear()
                .map(|channel| behind * channel),
            // Turned back: across what are the turn's columns.
            sky_turn: [0, 1, 2].map(|row| [0, 1, 2].map(|column| turn[column][row])),
            plain: false,
        }
    }

    /// A viewport's light. With a sky, things mirror it and are lit by it as they are
    /// outdoors with the whole of it.
    fn plain(plain: &PlainLight, sky: Option<&Sky>) -> Lit {
        let lights = math::length(plain.direction) > 0.0;
        let turn = sky.map_or(Transform::IDENTITY.rotation, |sky| sky.turn);
        let mirrors = if sky.is_some() { 1.0 } else { 0.0 };
        Lit {
            towards_light: unit_or_up(plain.direction.map(|along| -along)),
            light: if lights {
                plain.light.linear()
            } else {
                [0.0; 3]
            },
            roughness: ROUGHNESS,
            shadow: 0.0,
            ambient: plain.ambient.linear(),
            sky_light: SKY_LIGHT * mirrors,
            mirror: MIRROR * mirrors,
            mirror_at_a_glance: MIRROR_AT_A_GLANCE * mirrors,
            day: 1.0,
            night_sky: [0.0; 3],
            stars: 0.0,
            moon: 0.0,
            exposure: 1.0,
            haze: [0.0; 3],
            haze_per_stud: 0.0,
            air: Air::default(),
            indoors: None,
            from_behind: [0.0; 3],
            sky_turn: [0, 1, 2].map(|row| [0, 1, 2].map(|column| turn[column][row])),
            plain: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Atmosphere, Color};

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
        // With no global shadows there is no telling indoors from out.
        assert_eq!(lit.ambient, [AMBIENT_SHARE, 0.0, 0.0]);
        assert_eq!(lit.indoors, None);
        lighting.global_shadows = true;
        let lit = Lit::new(&lighting);
        assert_eq!(lit.ambient, [AMBIENT_SHARE, 0.0, AMBIENT_SHARE]);
        assert_eq!(lit.indoors, Some([AMBIENT_SHARE, 0.0, 0.0]));
        assert!(lit.light[0] > lit.light[1] && lit.light[1] == lit.light[2]);
    }

    #[test]
    fn a_face_turned_from_the_sun_is_lit_by_the_bottom_shift_alone() {
        let mut lighting = at([0.0, 1.0, 0.0]);
        assert_eq!(Lit::new(&lighting).from_behind, [0.0; 3]);
        lighting.color_shift_bottom = Color::new(0.0, 1.0, 0.0);
        let lit = Lit::new(&lighting);
        assert_eq!(lit.from_behind[0], 0.0);
        assert!(lit.from_behind[1] > 0.0 && lit.from_behind[1] < lit.light[1]);
    }

    fn air() -> Atmosphere {
        Atmosphere {
            density: 0.3,
            offset: 0.25,
            color: Color::WHITE,
            decay: Color::new(1.0, 0.0, 0.0),
            glare: 0.0,
            haze: 0.0,
            start_distance: 0.0,
        }
    }

    #[test]
    fn the_older_fog_shows_its_own_color_and_gives_way_to_an_atmosphere() {
        let mut lighting = at([0.0, 1.0, 0.0]);
        lighting.exposure_compensation = 1.0;
        lighting.fog = Some(Fog {
            color: Color::new(0.5, 0.5, 0.5),
            start: 20.0,
            end: 120.0,
        });
        let lit = Lit::new(&lighting);
        assert_eq!((lit.air.starts, lit.air.fog_per_stud), (20.0, 0.01));
        // What the shader makes of it is the colour named.
        let held = (lit.haze[0] * lit.exposure).powf(TONE_CONTRAST);
        let shown = held / (1.0 + held.powf(TONE_BEND)).powf(1.0 / TONE_BEND);
        assert!((shown - Color::new(0.5, 0.5, 0.5).linear()[0]).abs() < 1e-4);
        lighting.atmosphere = Some(air());
        assert_eq!(Lit::new(&lighting).air.fog_per_stud, 0.0);
    }

    #[test]
    fn glare_and_decay_take_haze_to_show() {
        let mut lighting = at([0.0, 1.0, 0.0]);
        let with = |lighting: &mut Lighting, glare: f32, haze: f32| {
            lighting.atmosphere = Some(Atmosphere {
                glare,
                haze,
                ..air()
            });
            Lit::new(lighting).air
        };
        let glare_alone = with(&mut lighting, 5.0, 0.0);
        assert_eq!((glare_alone.glare, glare_alone.decays), ([0.0; 3], 0.0));
        let haze_alone = with(&mut lighting, 0.0, 5.0);
        assert_eq!((haze_alone.glare, haze_alone.decays), ([0.0; 3], 0.0));
        let both = with(&mut lighting, 5.0, 5.0);
        assert!(both.glare[0] > 0.0 && both.decays == 1.0);
        assert!(both.decay[0] > 0.0 && both.decay[1] == 0.0);
    }

    #[test]
    fn haze_comes_from_the_atmosphere_and_shadows_from_the_switch() {
        let mut lighting = at([0.0, 1.0, 0.0]);
        let clear = Lit::new(&lighting);
        assert_eq!(clear.haze_per_stud, 0.0);
        assert_eq!(clear.shadow, 0.0);
        lighting.global_shadows = true;
        lighting.atmosphere = Some(air());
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
        assert_eq!(unit_or_up([0.0; 3]), [0.0, 1.0, 0.0]);
        assert_eq!(unit_or_up([f32::NAN, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
